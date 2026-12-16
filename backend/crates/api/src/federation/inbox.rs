//! Inbox and outbox of the federation and signed deliveries (E05-05).
//!
//! `POST /inbox` receives activities of other instances. Every request has to carry an HTTP message signature
//! (RFC 9421, profile in [`fedifinance_federation::signature`]) of the instance that sends it:
//!
//! 1. the signature is parsed and its time window is checked, before anything is fetched;
//! 2. the `keyid` names the sender (`https://f1.com/actor#key-3`); its actor is looked up with discovery and the
//!    key has to be one of the actor's keys (a rotated key only for signatures made before the rotation);
//! 3. the signature has to match method, target URI and the `Content-Digest` of the body, and the digest has to
//!    match the body;
//! 4. the nonce of the signature is stored; a second request with the same nonce is a replay;
//! 5. the activity has to be an object with `id`, `type` and an `actor` that is the signer, and its `id` has to lie
//!    on the origin of the sender.
//!
//! A valid signature authenticates the sender, it does not authorise it: only `Follow`/`Accept`/`Reject`/`Undo`
//! (E05-06), the `Update` of a linked partner (E05-07) and the `Create` of an invoice or a status report of a linked
//! partner (E05-08, [`super::documents`]) are processed. The accepted activity is stored as received. The target URI of the
//! signature is built from the configured origin of this instance, never from a header of the request.

use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, Uri, header},
    response::Response,
    routing::{get, post},
};
use fedifinance_federation::{
    Actor, Domain, Scheme, actor,
    domain::is_on_origin,
    keys::{Multikey, owner_of},
    signature::{self, ParsedSignature, ReceivedRequest, SigningParams},
};
use fedifinance_infra::federation_inbox::NewActivity;
use serde::Deserialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{
    DiscoveryError, Federation, GuardError, KeyError, document, documents, enabled, links, sync,
    transport::ActivityPubTransport,
};
use crate::{
    AppState,
    auth::http::Method,
    error::{ApiError, Problem},
};

/// An activity is a small JSON document; larger ones are refused before they are read.
const INBOX_BODY_LIMIT: usize = 1024 * 1024;
/// Longest `id`/`actor` of an activity.
const MAX_URL_LEN: usize = 2048;
/// Longest answer of an inbox that is read when delivering.
const MAX_DELIVERY_ANSWER: u64 = 64 * 1024;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/inbox",
            post(receive).layer(DefaultBodyLimit::max(INBOX_BODY_LIMIT)),
        )
        .route("/outbox", get(outbox))
}

/// The fields of an activity that the inbox needs; the rest is processed later.
#[derive(Debug, Deserialize)]
struct Envelope {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    actor: String,
}

/// Who sent a request, according to a valid signature.
#[derive(Debug)]
pub(super) struct Sender {
    pub domain: Domain,
    pub actor_url: String,
    pub key_id: String,
}

/// The inbox of the instance: receives activities of other instances. The request must be signed by the sending
/// instance (`Signature-Input`, `Signature`, `Content-Digest`, see `docs/federation.md`). An activity that was
/// delivered before is acknowledged, but stored once.
#[utoipa::path(
    post,
    path = "/inbox",
    tag = "federation",
    request_body(
        content = String,
        content_type = "application/activity+json",
        description = "The activity, a JSON object with `id`, `type` and `actor`"
    ),
    responses(
        (status = 202, description = "The activity was accepted (or had been before)"),
        (status = 400, description = "The body is not an activity, or its `id` is not on the origin of the sender",
            body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "The signature is missing, malformed, expired, replayed, from an unknown key, or does not match the request",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The activity names another actor than the signer, or an `Update`, or a `Create` of an invoice or status report, comes from an instance that is not linked",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The body is larger than 1 MiB",
            body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "The content type is not `application/activity+json`",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The instance of the sender could not be reached to fetch its key",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let federation = enabled(&state)?;
    check_content_type(&headers)?;
    let sender = authenticate(
        federation,
        &headers,
        "POST",
        &uri,
        &body,
        OffsetDateTime::now_utc().unix_timestamp(),
    )
    .await
    .inspect_err(|error| tracing::warn!(?error, "inbox: request rejected"))?;
    let activity: Envelope = serde_json::from_slice(&body).map_err(|_| {
        ApiError::bad_request(
            "the body is not an activity (a JSON object with `id`, `type`, `actor`)",
        )
    })?;
    if activity.actor != sender.actor_url {
        return Err(ApiError::forbidden(
            "the `actor` of the activity is not the instance that signed the request",
        ));
    }
    let origin = sender.domain.origin(federation.scheme);
    if activity.id.len() > MAX_URL_LEN
        || activity.kind.is_empty()
        || activity.kind.len() > 128
        || !is_on_origin(&activity.id, &origin)
    {
        return Err(ApiError::bad_request(
            "the `id` of the activity must be a URL on the origin of the sender",
        ));
    }
    // A malformed handshake activity is refused before it is stored.
    let handshake = links::parse(&activity.kind, &body, &federation.actor_url())?;
    // Company data is only taken from linked partners, and a malformed `Update` is refused before it is stored.
    let update = if activity.kind == "Update" {
        if !federation.is_linked(&sender.domain).await? {
            return Err(ApiError::forbidden(
                "an Update is only accepted from a linked partner",
            ));
        }
        Some(sync::parse_update(&body, &sender.actor_url)?)
    } else {
        None
    };
    // A document is only taken from a linked partner and is checked before it is stored; an invoice needs the file storage.
    let incoming = if activity.kind == "Create" {
        if documents::carries_document(&body) && !federation.is_linked(&sender.domain).await? {
            return Err(ApiError::forbidden(
                "an invoice or a status report is only accepted from a linked partner",
            ));
        }
        let incoming = documents::parse_create(federation, &sender, &body)?;
        if matches!(incoming, documents::Incoming::Invoice(..)) && state.data_store.is_none() {
            return Err(ApiError::unavailable(
                "the file storage is not configured (FEDIFINANCE_S3_ENDPOINT)",
            ));
        }
        Some(incoming)
    } else {
        None
    };
    let stored = federation
        .inbox
        .store(&NewActivity {
            activity_id: activity.id.clone(),
            actor: sender.actor_url.clone(),
            key_id: sender.key_id.clone(),
            body: body.to_vec(),
        })
        .await?;
    let processed = match (stored, handshake, update, incoming) {
        (true, Some(incoming), _, _) => federation
            .receive_handshake(&sender.domain, &sender.actor_url, incoming)
            .await
            .map_err(ApiError::from),
        (true, None, Some(company), _) => {
            federation
                .receive_company(&sender.domain, &sender.actor_url, company)
                .await
        }
        (true, None, None, Some(incoming)) => {
            let transport = ActivityPubTransport::new(federation);
            federation
                .receive_document(state.data_store.as_deref(), &transport, &sender, incoming)
                .await
        }
        _ => Ok(()),
    };
    if let Err(error) = processed {
        // Forget the activity, so that the sender's next delivery is processed again.
        if let Err(forget) = federation.inbox.forget(&activity.id).await {
            tracing::error!(%forget, activity = %activity.id, "inbox: the activity could not be forgotten");
        }
        return Err(error);
    }
    tracing::info!(activity = %activity.id, kind = %activity.kind, duplicate = !stored, "inbox: activity accepted");
    Ok(StatusCode::ACCEPTED)
}

fn check_content_type(headers: &HeaderMap) -> Result<(), ApiError> {
    let media_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase());
    match media_type.as_deref() {
        Some(actor::MEDIA_TYPE | "application/ld+json") => Ok(()),
        _ => Err(ApiError::from_status(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "the content type must be `application/activity+json`",
        )),
    }
}

/// Checks that `headers` carry a valid signature of an instance for this request and remembers its nonce.
pub(super) async fn authenticate(
    federation: &Federation,
    headers: &HeaderMap,
    method: &str,
    uri: &Uri,
    body: &[u8],
    now: i64,
) -> Result<Sender, ApiError> {
    let input = single(headers, "signature-input")?;
    let signature_header = single(headers, "signature")?;
    let digest = optional(headers, "content-digest")?;
    let parsed = ParsedSignature::parse(input, signature_header, now).map_err(rejected)?;

    let (domain, actor_url) =
        owner_of(&parsed.key_id, federation.scheme).map_err(|e| rejected(e.to_string()))?;
    if domain == federation.domain {
        return Err(rejected("the key belongs to this instance"));
    }
    // Before anything is fetched from the sender: a blocked domain costs nothing.
    federation
        .guard
        .check_blocked(&domain)
        .await
        .map_err(guard_failed)?;
    let key = find_key(federation, &domain, &actor_url, &parsed.key_id).await?;
    if let Some(revoked) = &key.revoked {
        // A rotated key vouches for what was signed before the rotation, not for later signatures.
        let revoked = OffsetDateTime::parse(revoked, &Rfc3339)
            .map_err(|_| rejected("the key has no valid revocation time"))?;
        if parsed.created >= revoked.unix_timestamp() {
            return Err(rejected(
                "the key was retired before the signature was made",
            ));
        }
    }
    let public_key = key.public_key().map_err(|e| rejected(e.to_string()))?;

    // The target is this instance's own origin plus the path of the request, so a signature made for another
    // instance (or another path) is of no use here, whatever the `Host` header says.
    let target_uri = format!(
        "{}{}",
        federation.origin(),
        uri.path_and_query().map_or("/", |target| target.as_str())
    );
    parsed
        .verify(
            &public_key,
            &ReceivedRequest {
                method,
                target_uri: &target_uri,
                content_digest: digest,
                body,
            },
        )
        .map_err(rejected)?;

    // Only a verified signature counts against the limit of the sender (nobody can use up the budget of a domain by
    // naming it), and only after it nobody can use up the nonces of a key without being that key.
    federation
        .guard
        .limit_inbound(&domain)
        .map_err(guard_failed)?;
    let nonce_until = OffsetDateTime::from_unix_timestamp(parsed.nonce_expires())
        .map_err(|_| rejected("the signature has no valid expiry"))?;
    if !federation
        .inbox
        .claim_nonce(&parsed.key_id, &parsed.nonce, nonce_until)
        .await?
    {
        return Err(rejected("the request was received before (replay)"));
    }
    Ok(Sender {
        domain,
        actor_url,
        key_id: parsed.key_id,
    })
}

fn rejected(reason: impl std::fmt::Display) -> ApiError {
    ApiError::invalid_signature(reason.to_string())
}

/// The value of a header that is there at most once.
fn optional<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, ApiError> {
    if headers.contains_key(name) {
        single(headers, name).map(Some)
    } else {
        Ok(None)
    }
}

/// The value of a header that must be there exactly once.
fn single<'a>(headers: &'a HeaderMap, name: &str) -> Result<&'a str, ApiError> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .ok_or_else(|| rejected(format!("the header `{name}` is missing")))?;
    if values.next().is_some() {
        return Err(rejected(format!("the header `{name}` must be sent once")));
    }
    value
        .to_str()
        .map_err(|_| rejected(format!("the header `{name}` is not text")))
}

/// The key `key_id` of the instance behind `domain`. The cached actor is used first; an unknown key makes it ask
/// the instance once again, because the key may be new (rotation).
async fn find_key(
    federation: &Federation,
    domain: &Domain,
    actor_url: &str,
    key_id: &str,
) -> Result<Multikey, ApiError> {
    let instance = federation
        .discovery
        .resolve(domain.as_str())
        .await
        .map_err(discovery_failed)?;
    if let Some(key) = published_key(&instance.actor, actor_url, key_id) {
        return Ok(key);
    }
    let instance = federation
        .discovery
        .refresh(domain.as_str())
        .await
        .map_err(discovery_failed)?;
    published_key(&instance.actor, actor_url, key_id)
        .ok_or_else(|| rejected("the key is not (or no longer) published by the instance"))
}

fn published_key(actor: &Actor, actor_url: &str, key_id: &str) -> Option<Multikey> {
    if actor.id != actor_url {
        return None;
    }
    actor
        .public_key
        .iter()
        .chain(&actor.retired_keys)
        .find(|key| key.id == key_id)
        .cloned()
}

fn discovery_failed(error: DiscoveryError) -> ApiError {
    tracing::warn!(%error, "inbox: the key of the sender could not be fetched");
    match error {
        DiscoveryError::Invalid(_) => rejected("the sender is not a FediFinance instance"),
        DiscoveryError::Unreachable(_) => ApiError::bad_gateway(
            "the instance of the sender could not be reached to fetch its key",
        ),
        DiscoveryError::Blocked(_) => blocked(),
        DiscoveryError::RateLimited(seconds) => rate_limited(seconds),
    }
}

fn blocked() -> ApiError {
    ApiError::forbidden("the domain of the sender is blocked")
}

fn rate_limited(seconds: u64) -> ApiError {
    ApiError::too_many_requests("too many requests, try again later", seconds)
}

fn guard_failed(error: GuardError) -> ApiError {
    match error {
        GuardError::Blocked { .. } => blocked(),
        GuardError::RateLimited(seconds) => rate_limited(seconds),
        GuardError::Unavailable(reason) => {
            tracing::error!(%reason, "inbox: the blocklist cannot be read");
            ApiError::unavailable("the request cannot be checked at the moment")
        }
    }
}

/// The outbox of the instance. No activity is public: documents go to their addressees only (their inbox), so the
/// collection is empty. It exists because the actor advertises it.
#[utoipa::path(
    get,
    path = "/outbox",
    tag = "federation",
    responses(
        (status = 200, description = "An empty `OrderedCollection`", content_type = "application/activity+json"),
        (status = 304, description = "The document did not change (`If-None-Match`)"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn outbox(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let federation = enabled(&state)?;
    let collection = serde_json::json!({
        "@context": actor::ACTIVITYSTREAMS_CONTEXT,
        "id": format!("{}/outbox", federation.origin()),
        "type": "OrderedCollection",
        "totalItems": 0,
        "orderedItems": [],
    });
    document(federation, &headers, actor::MEDIA_TYPE, &collection)
}

#[derive(Debug, thiserror::Error)]
pub enum DeliveryError {
    /// The URL is not an inbox of another instance (wrong scheme, or this instance itself).
    #[error("invalid inbox URL: {0}")]
    InvalidTarget(String),
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error(transparent)]
    Signature(#[from] signature::SignatureError),
    /// The inbox could not be reached.
    #[error("{0}")]
    Unreachable(String),
    /// The inbox answered with an error status.
    #[error("the inbox answered with status {0}")]
    Rejected(u16),
    /// The domain of the target is on the blocklist (E05-10).
    #[error("the domain `{0}` is blocked")]
    Blocked(String),
    /// Too many requests to the domain of the target; retry after the given number of seconds (E05-10).
    #[error("too many requests to the instance, retry in {0} seconds")]
    RateLimited(u64),
}

impl From<GuardError> for DeliveryError {
    fn from(error: GuardError) -> Self {
        match error {
            GuardError::Blocked { domain } => Self::Blocked(domain),
            GuardError::RateLimited(seconds) => Self::RateLimited(seconds),
            GuardError::Unavailable(reason) => Self::Unreachable(reason),
        }
    }
}

/// The domain of `url`, which must be an `http(s)` URL without user information.
fn target_domain(url: &str) -> Result<Domain, DeliveryError> {
    let invalid = || DeliveryError::InvalidTarget(format!("`{url}` has no valid domain"));
    let (_, rest) = url.split_once("://").ok_or_else(invalid)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    Domain::parse(authority).map_err(|_| invalid())
}

impl Federation {
    /// Delivers `activity` (a JSON document) to the inbox of another instance, signed with the active key of this
    /// instance. `inbox_url` is the `inbox` of the actor of the recipient as found by discovery.
    pub async fn deliver(&self, inbox_url: &str, activity: &[u8]) -> Result<(), DeliveryError> {
        let headers = vec![("content-type".to_owned(), actor::MEDIA_TYPE.to_owned())];
        let response = self
            .signed_exchange(
                "POST",
                inbox_url,
                Some(activity),
                headers,
                MAX_DELIVERY_ANSWER,
            )
            .await?;
        if response.is_success() {
            Ok(())
        } else {
            Err(DeliveryError::Rejected(response.status))
        }
    }

    /// Fetches a document of another instance with a request that is signed with the active key of this instance,
    /// so that the instance can tell who asks (the actor of a partner answers with the data released to partners,
    /// E05-07). Only a `200` answer is returned.
    pub async fn get_signed(&self, url: &str, limit: u64) -> Result<Vec<u8>, DeliveryError> {
        let headers = vec![("accept".to_owned(), actor::MEDIA_TYPE.to_owned())];
        let response = self
            .signed_exchange("GET", url, None, headers, limit)
            .await?;
        if response.status == 200 {
            Ok(response.body)
        } else {
            Err(DeliveryError::Rejected(response.status))
        }
    }

    async fn signed_exchange(
        &self,
        method: &'static str,
        url: &str,
        body: Option<&[u8]>,
        mut headers: Vec<(String, String)>,
        limit: u64,
    ) -> Result<crate::auth::http::HttpResponse, DeliveryError> {
        let scheme = format!("{}://", self.scheme.as_str());
        if !url.starts_with(&scheme) || is_on_origin(url, &self.origin()) {
            return Err(DeliveryError::InvalidTarget(format!(
                "`{url}` is not an {scheme} URL of another instance"
            )));
        }
        // The target must be a public name (unless insecure HTTP is allowed), not blocked, and within its limit.
        let target = target_domain(url)?;
        if self.scheme == Scheme::Https {
            target
                .check_public()
                .map_err(|error| DeliveryError::InvalidTarget(error.to_string()))?;
        }
        self.guard.check_blocked(&target).await?;
        self.guard.limit_outbound(&target)?;
        let key = self.keys.active().await?;
        let nonce = signature::new_nonce()?;
        let signed = signature::sign(
            &key.key,
            &SigningParams {
                key_id: &key.key_id,
                method,
                target_uri: url,
                body,
                created: OffsetDateTime::now_utc().unix_timestamp(),
                nonce: &nonce,
            },
        )?;
        headers.push(("signature-input".to_owned(), signed.signature_input));
        headers.push(("signature".to_owned(), signed.signature));
        if let Some(digest) = signed.content_digest {
            headers.push(("content-digest".to_owned(), digest));
        }
        self.http
            .exchange(
                if method == "GET" {
                    Method::Get
                } else {
                    Method::Post
                },
                url.to_owned(),
                headers,
                body.map(<[u8]>::to_vec).unwrap_or_default(),
                limit,
            )
            .await
            .map_err(DeliveryError::Unreachable)
    }
}
