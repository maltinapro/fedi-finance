//! Discovery of the federation (E05-03): the endpoints through which other instances find this one (WebFinger,
//! NodeInfo, actor document) and the client with which this instance finds others ([`discovery`]).
//!
//! The endpoints are public and live outside of `/api/v1`, because their paths are fixed by the standards. They
//! answer 404 unless `FEDIFINANCE_FEDERATION_DOMAIN` is set. The actor document contains only the company data
//! that is released to everybody ([`Audience::Public`]), see `docs/federation.md`. The signing keys of the instance
//! (E05-04) are managed in [`keys`] and published in the actor document; [`admin`] has the endpoints to list and rotate
//! them. [`inbox`] receives signed activities of other instances (`POST /inbox`, E05-05), serves the outbox and
//! delivers signed requests to other instances; [`deliveries`] retries what could not be delivered (E05-09).

pub mod admin;
pub mod blocks;
pub mod deliveries;
pub mod discovery;
pub mod documents;
pub mod fallback;
pub mod guard;
pub mod inbox;
pub mod keys;
pub mod links;
pub mod partners;
pub mod sync;
pub mod transport;

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use fedifinance_common::config::FederationConfig;
use fedifinance_federation::{
    Actor, Domain, Scheme,
    actor::{self, PostalAddress},
    nodeinfo::{self, NodeInfo},
    webfinger::{self, Jrd},
};
use fedifinance_infra::{
    PgPool,
    audit::AuditLog,
    fallback::FallbackDeliveries,
    federation_blocks::FederationBlocks,
    federation_documents::FederationDocuments,
    federation_inbox::FederationInbox,
    federation_links::FederationLinks,
    federation_profiles::FederationProfiles,
    jobs::JobQueue,
    masterdata::{COMPANY_ID, EntityType, MasterData},
    notifications::Notifications,
};
use ring::digest;
use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;

use crate::{
    AppState,
    company::{Audience, CompanyData},
    error::{ApiError, Problem},
    extract::ApiQuery,
    mail::Mailer,
    masterdata::restore,
};

pub use deliveries::DeliveryPolicy;
pub use discovery::{Discovery, DiscoveryError, RemoteInstance};
pub use guard::{Guard, GuardError, Limits};
pub use inbox::DeliveryError;
pub use keys::{KeyError, Keys};

/// This instance in the federation: under which domain it is found, and the client for the other instances.
pub struct Federation {
    pub domain: Domain,
    scheme: Scheme,
    cache: Duration,
    pub discovery: Discovery,
    /// The blocklist and the rate limits (E05-10).
    pub guard: Arc<Guard>,
    /// The blocked domains (E05-10).
    pub blocks: FederationBlocks,
    /// The signing keys of this instance (E05-04).
    pub keys: Keys,
    /// Received activities and the nonces of their signatures (E05-05).
    pub inbox: FederationInbox,
    /// The links to partner instances (E05-06).
    pub links: FederationLinks,
    /// The company data received from linked partners (E05-07).
    pub profiles: FederationProfiles,
    /// The invoices sent to and received from linked partners and their status reports (E05-08).
    pub documents: FederationDocuments,
    /// The invoices sent by e-mail to partners without FediFinance, and the setting for the hint (E05-11).
    pub fallback: FallbackDeliveries,
    /// Sends the e-mails of the fallback; `None` if no mail server is configured (E05-11).
    mailer: Option<Arc<dyn Mailer>>,
    /// The queue of the deliveries that did not succeed at the first attempt (E05-09).
    pub jobs: JobQueue,
    delivery: DeliveryPolicy,
    masterdata: MasterData,
    notifications: Notifications,
    audit: AuditLog,
    http: crate::auth::http::HttpClient,
}

impl Federation {
    /// `http` is the client for the requests to partners. Unless insecure HTTP is allowed (development), it is
    /// replaced by a client that refuses non-public addresses (SSRF protection, E05-10).
    pub fn new(
        config: &FederationConfig,
        http: crate::auth::http::HttpClient,
        db: PgPool,
    ) -> Result<Self, KeyError> {
        Self::with_limits(config, http, db, Limits::default())
    }

    /// Like [`new`](Self::new) with other rate limits (tests).
    pub fn with_limits(
        config: &FederationConfig,
        http: crate::auth::http::HttpClient,
        db: PgPool,
        limits: Limits,
    ) -> Result<Self, KeyError> {
        let http = if config.allow_insecure_http {
            http
        } else {
            crate::auth::http::HttpClient::public_only()
        };
        let blocks = FederationBlocks::new(db.clone());
        let guard = Arc::new(Guard::new(blocks.clone(), limits));
        let scheme = if config.allow_insecure_http {
            Scheme::Http
        } else {
            Scheme::Https
        };
        let origin = config.domain.origin(scheme);
        Ok(Self {
            domain: config.domain.clone(),
            scheme,
            cache: config.cache,
            discovery: Discovery::new(
                http.clone(),
                scheme,
                config.allow_insecure_http,
                config.cache,
            )
            .with_guard(guard.clone()),
            guard,
            blocks,
            keys: Keys::new(
                db.clone(),
                &config.key_encryption_key,
                format!("{origin}/actor"),
            )?,
            inbox: FederationInbox::new(db.clone()),
            links: FederationLinks::new(db.clone()),
            profiles: FederationProfiles::new(db.clone()),
            documents: FederationDocuments::new(db.clone()),
            fallback: FallbackDeliveries::new(db.clone()),
            mailer: None,
            jobs: JobQueue::new(db.clone()),
            delivery: DeliveryPolicy::default(),
            masterdata: MasterData::new(db.clone()),
            notifications: Notifications::new(db.clone()),
            audit: AuditLog::new(db),
            http,
        })
    }

    /// Sets the mail server for the fallback e-mails (E05-11).
    #[must_use]
    pub fn with_mailer(mut self, mailer: Arc<dyn Mailer>) -> Self {
        self.mailer = Some(mailer);
        self
    }

    /// `https://f1.com`
    pub fn origin(&self) -> String {
        self.domain.origin(self.scheme)
    }

    /// The URL of the actor of this instance.
    pub fn actor_url(&self) -> String {
        format!("{}/actor", self.origin())
    }

    /// The actor of this instance as it is shown to `audience`: the public view for everybody, the partner view for
    /// linked partners (E05-07). `404` while the company is not configured.
    pub(crate) async fn own_actor(&self, audience: Audience) -> Result<Actor, ApiError> {
        let version = self
            .masterdata
            .get(EntityType::Company, COMPANY_ID, None)
            .await?
            .ok_or_else(|| ApiError::not_found("the company is not configured"))?;
        let data: CompanyData = restore(&version)?;
        let keys = self.keys.published().await.map_err(ApiError::internal)?;
        build_actor(self, &data, &version, keys, audience)
    }

    fn cache_control(&self) -> HeaderValue {
        HeaderValue::from_str(&format!("public, max-age={}", self.cache.as_secs()))
            .unwrap_or_else(|_| HeaderValue::from_static("no-cache"))
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/.well-known/webfinger", get(webfinger))
        .route("/.well-known/nodeinfo", get(nodeinfo_links))
        .route("/nodeinfo/2.1", get(nodeinfo_document))
        .route("/actor", get(actor_document))
        .merge(inbox::routes())
        .merge(documents::public_routes())
        .merge(fallback::public_routes())
}

pub(crate) fn enabled(state: &AppState) -> Result<&Federation, ApiError> {
    state.federation.as_deref().ok_or_else(|| {
        ApiError::not_found("the federation is not enabled (FEDIFINANCE_FEDERATION_DOMAIN)")
    })
}

/// A JSON document that other instances may cache: with `Cache-Control` and `ETag`; `304` if they have it already.
fn document(
    federation: &Federation,
    request: &HeaderMap,
    content_type: &'static str,
    body: &impl Serialize,
) -> Result<Response, ApiError> {
    let bytes = serde_json::to_vec(body).map_err(ApiError::internal)?;
    let etag = etag(&bytes);
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, federation.cache_control());
    if let Ok(value) = HeaderValue::from_str(&etag) {
        headers.insert(header::ETAG, value);
    }
    if matches_etag(request, &etag) {
        return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
    }
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    Ok((StatusCode::OK, headers, bytes).into_response())
}

fn etag(bytes: &[u8]) -> String {
    let hash: String = digest::digest(&digest::SHA256, bytes)
        .as_ref()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("\"{hash}\"")
}

/// Whether `If-None-Match` names the current version (weak comparison, as for GET).
fn matches_etag(request: &HeaderMap, etag: &str) -> bool {
    request
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| candidate == "*" || candidate.trim_start_matches("W/") == etag)
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WebFingerParams {
    /// The resource to look up: `acct:<domain>@<domain>` or the URL of the actor.
    #[param(example = "acct:f1.com@f1.com")]
    pub resource: String,
    /// Only links of this relation are requested; the answer always contains the actor link.
    pub rel: Option<String>,
}

/// WebFinger (RFC 7033): finds the actor of the company by its `acct:` URI. The user part of the URI is the domain
/// itself, as the instance has one actor (like an instance actor in Mastodon).
#[utoipa::path(
    get,
    path = "/.well-known/webfinger",
    tag = "federation",
    params(WebFingerParams),
    responses(
        (status = 200, description = "The JSON Resource Descriptor with the link to the actor",
            content_type = "application/jrd+json"),
        (status = 304, description = "The document did not change (`If-None-Match`)"),
        (status = 400, description = "The parameter `resource` is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The resource is not this instance, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn webfinger(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(params): ApiQuery<WebFingerParams>,
) -> Result<Response, ApiError> {
    let federation = enabled(&state)?;
    let actor_url = federation.actor_url();
    if !webfinger::names_actor(&params.resource, &federation.domain, &actor_url) {
        return Err(ApiError::not_found("this instance has no such resource"));
    }
    document(
        federation,
        &headers,
        webfinger::MEDIA_TYPE,
        &Jrd::for_actor(&federation.domain, &actor_url),
    )
}

/// The NodeInfo discovery document (`/.well-known/nodeinfo`): links to the NodeInfo document.
#[utoipa::path(
    get,
    path = "/.well-known/nodeinfo",
    tag = "federation",
    responses(
        (status = 200, description = "Links to the NodeInfo documents", content_type = "application/json"),
        (status = 304, description = "The document did not change (`If-None-Match`)"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn nodeinfo_links(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let federation = enabled(&state)?;
    let links = nodeinfo::Links::new(&format!("{}/nodeinfo/2.1", federation.origin()));
    document(federation, &headers, "application/json", &links)
}

/// The NodeInfo 2.1 document: software, protocol and the vocabulary version. Other instances use it to recognise
/// FediFinance before they look at the actor.
#[utoipa::path(
    get,
    path = "/nodeinfo/2.1",
    tag = "federation",
    responses(
        (status = 200, description = "NodeInfo 2.1", content_type = "application/json"),
        (status = 304, description = "The document did not change (`If-None-Match`)"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn nodeinfo_document(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let federation = enabled(&state)?;
    document(
        federation,
        &headers,
        nodeinfo::MEDIA_TYPE_2_1,
        &NodeInfo::new(env!("CARGO_PKG_VERSION")),
    )
}

/// The actor of the company (`ff:Company`, vocabulary `ns/v1`): name, legal form and the data the company released
/// to everybody (`visibility` of the company; private by default). A request that is signed by a linked partner
/// (like `POST /inbox`, RFC 9421, see `docs/federation.md`) gets the data released to partners as well (E05-07).
#[utoipa::path(
    get,
    path = "/actor",
    tag = "federation",
    responses(
        (status = 200, description = "The actor document", content_type = "application/activity+json"),
        (status = 304, description = "The document did not change (`If-None-Match`)"),
        (status = 401, description = "The request is signed, but the signature is malformed, expired, replayed, from an unknown key, or does not match the request",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The request is signed by an instance that is not a linked partner",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The company is not configured yet, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn actor_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    let federation = enabled(&state)?;
    let partner = if headers.contains_key("signature-input") {
        let sender = inbox::authenticate(
            federation,
            &headers,
            "GET",
            &uri,
            &[],
            time::OffsetDateTime::now_utc().unix_timestamp(),
        )
        .await
        .inspect_err(|error| tracing::warn!(?error, "actor: signed request rejected"))?;
        if !federation.is_linked(&sender.domain).await? {
            return Err(ApiError::forbidden(
                "the data for partners is only given to linked partners",
            ));
        }
        true
    } else {
        false
    };
    let audience = if partner {
        Audience::Partner
    } else {
        Audience::Public
    };
    let actor = federation.own_actor(audience).await?;
    let mut response = document(federation, &headers, actor::MEDIA_TYPE, &actor)?;
    // The same URL answers differently to a signed request; the data for a partner must not be cached by others.
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static("Signature-Input"));
    if partner {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
    }
    Ok(response)
}

/// Maps the view of the company that is released to `audience` to the actor. Only [`CompanyData::shared_with`] is
/// used, so a field that is not released cannot leak into the document.
fn build_actor(
    federation: &Federation,
    data: &CompanyData,
    version: &fedifinance_infra::masterdata::Version,
    keys: keys::PublishedKeys,
    audience: Audience,
) -> Result<Actor, ApiError> {
    let shared = data.shared_with(audience);
    let origin = federation.origin();
    let version_number = u32::try_from(version.version).map_err(ApiError::internal)?;
    let mut actor = Actor::new(
        &federation.actor_url(),
        &shared.name,
        shared.legal_form.as_str(),
        version_number,
    );
    actor.preferred_username = Some(federation.domain.to_string());
    actor.inbox = Some(format!("{origin}/inbox"));
    actor.outbox = Some(format!("{origin}/outbox"));
    actor.public_key = Some(keys.current);
    actor.retired_keys = keys.retired;
    actor.updated = Some(
        version
            .valid_from
            .format(&Rfc3339)
            .map_err(ApiError::internal)?,
    );
    actor.address = shared.address.map(|address| PostalAddress {
        street: address.street,
        postal_code: address.postal_code,
        city: address.city,
        country: address.country,
    });
    actor.email = shared.email;
    actor.phone = shared.phone;
    actor.url = shared.website;
    actor.vat_id = shared.vat_id;
    actor.tax_number = shared.tax_number;
    actor.register_court = shared.register_court;
    actor.register_number = shared.register_number;
    actor.managing_directors = shared.managing_directors;
    actor.bank_accounts = shared
        .bank_accounts
        .into_iter()
        .map(|account| actor::BankAccount {
            account_holder: account.account_holder,
            bank_name: account.bank_name,
            iban: account.iban,
            bic: account.bic,
        })
        .collect();
    Ok(actor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_none_match_is_compared_weakly_and_accepts_lists() {
        let tag = etag(b"{}");
        let request = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::IF_NONE_MATCH, HeaderValue::from_str(value).unwrap());
            headers
        };
        assert!(matches_etag(&request(&tag), &tag));
        assert!(matches_etag(&request(&format!("W/{tag}")), &tag));
        assert!(matches_etag(&request(&format!("\"other\", {tag}")), &tag));
        assert!(matches_etag(&request("*"), &tag));
        assert!(!matches_etag(&request("\"other\""), &tag));
        assert!(!matches_etag(&HeaderMap::new(), &tag));
    }

    #[test]
    fn the_etag_depends_on_the_content() {
        assert_eq!(etag(b"a"), etag(b"a"));
        assert_ne!(etag(b"a"), etag(b"b"));
    }
}
