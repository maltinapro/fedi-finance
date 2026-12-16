//! Master data synchronisation with linked partners (E05-07): this instance's company data goes to its partners and
//! theirs comes here, so that both sides work with the current master data of the other.
//!
//! - **Initial fetch.** As soon as a link is made, each side fetches the company of the other with a *signed*
//!   `GET /actor`. The actor answers a request that is signed by a linked partner with the data released to
//!   partners ([`Audience::Partner`], everybody else gets the public view), never with more.
//! - **Updates.** When the company changes, an `Update` activity with the new company data (partner view, as a
//!   complete snapshot) is delivered to every linked partner.
//! - **Conflict rules.** The owner of the data is its only writer: a received company is never edited or merged.
//!   An `Update` replaces the stored data only if its `version` is higher than the stored one, so an activity that
//!   arrives twice or out of order changes nothing. A snapshot replaces the data completely, so a field that the
//!   partner stops releasing disappears. A fetch (the partner's current state) replaces the data in any case; it
//!   repairs what a lost `Update` left behind. Data of a partner is only kept while the link is `linked`.
//!
//! Users read the received data and trigger a fetch and push by hand through
//! `/api/v1/federation/links/{domain}/company` and `/sync`.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
};
use fedifinance_domain::{audit::NewAuditEntry, auth::Permission};
use fedifinance_federation::{
    Actor, Domain,
    actor::{ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT},
    handshake::State as LinkState,
};
use fedifinance_infra::{InfraError, federation_profiles::StoredProfile};
use serde::Serialize;
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::ToSchema;

use super::{
    Federation,
    deliveries::Delivery,
    enabled,
    links::{LinkError, parse_domain},
    transport::ActivityPubTransport,
};
use crate::{
    AppState,
    auth::Authenticated,
    company::{Audience, BankAccount},
    error::{ApiError, Problem},
    masterdata::Address,
};

/// Entity type of the data of a partner in the audit log; its id is the domain of the partner.
pub const ENTITY_TYPE: &str = "federation_partner_profile";
/// Longest actor document that is read when fetching the company of a partner.
const MAX_ACTOR_BYTES: u64 = 256 * 1024;

/// Reads an `Update` of a partner: the object must be the company of the sender. Whatever is not part of the company
/// data is dropped when it is stored.
pub(super) fn parse_update(body: &[u8], sender_actor: &str) -> Result<Actor, ApiError> {
    let invalid = |detail: String| ApiError::bad_request(format!("invalid Update: {detail}"));
    let activity: Value =
        serde_json::from_slice(body).map_err(|_| invalid("not JSON".to_owned()))?;
    let object = activity
        .get("object")
        .filter(|object| object.is_object())
        .ok_or_else(|| invalid("the object must be the company of the sender".to_owned()))?;
    let company: Actor = serde_json::from_value(object.clone())
        .map_err(|error| invalid(format!("the object is not a company: {error}")))?;
    company
        .validate_embedded(sender_actor)
        .map_err(|error| invalid(error.to_string()))?;
    Ok(company)
}

impl Federation {
    /// Whether `domain` is a partner with the state `linked`.
    pub async fn is_linked(&self, domain: &Domain) -> Result<bool, InfraError> {
        Ok(self
            .links
            .get(domain.as_str())
            .await?
            .is_some_and(|link| link.state == LinkState::Linked.as_str()))
    }

    /// Stores the company of a partner that was received in an `Update` (the partner's signature is verified, and
    /// the partner is linked). Nothing changes if the version is not newer than the stored one.
    pub(super) async fn receive_company(
        &self,
        domain: &Domain,
        actor_url: &str,
        company: Actor,
    ) -> Result<(), ApiError> {
        self.store_company(domain, actor_url, company, false, "update")
            .await?;
        Ok(())
    }

    async fn store_company(
        &self,
        domain: &Domain,
        actor_url: &str,
        company: Actor,
        force: bool,
        source: &str,
    ) -> Result<Option<StoredProfile>, ApiError> {
        let company = company.company_data();
        let data = serde_json::to_value(&company).map_err(ApiError::internal)?;
        let stored = self
            .profiles
            .save(
                domain.as_str(),
                actor_url,
                i64::from(company.version),
                &data,
                force,
            )
            .await?;
        if let Some(profile) = &stored {
            self.refresh_partner(domain, actor_url, &company).await;
            self.audit
                .append(
                    NewAuditEntry::new(actor_url, "federation.partner_company_stored")
                        .entity(ENTITY_TYPE, domain.as_str())
                        .payload(json!({"version": profile.version, "source": source})),
                )
                .await?;
        } else {
            tracing::info!(%domain, version = company.version, source, "federation sync: company data ignored, it is not newer or the partner is not linked");
        }
        Ok(stored)
    }

    /// Fetches the company of the linked partner `domain` with a signed request and stores it, replacing what was
    /// stored. The partner answers with the data it releases to partners.
    pub async fn fetch_company(&self, domain: &Domain) -> Result<StoredProfile, ApiError> {
        if !self.is_linked(domain).await? {
            return Err(ApiError::conflict("the partner is not linked"));
        }
        let instance = self
            .discovery
            .resolve(domain.as_str())
            .await
            .map_err(LinkError::from)?;
        let actor_url = instance.actor.id;
        let body = self
            .get_signed(&actor_url, MAX_ACTOR_BYTES)
            .await
            .map_err(LinkError::from)?;
        let bad_answer = |reason: String| {
            tracing::warn!(%domain, reason, "federation sync: invalid company data of the partner");
            ApiError::bad_gateway("the partner answered with invalid company data")
        };
        let actor: Actor =
            serde_json::from_slice(&body).map_err(|error| bad_answer(error.to_string()))?;
        actor
            .validate(&actor_url, &domain.origin(self.scheme))
            .map_err(|error| bad_answer(error.to_string()))?;
        let company = actor.company_data();
        company
            .validate_embedded(&actor_url)
            .map_err(|error| bad_answer(error.to_string()))?;
        self.store_company(domain, &actor_url, company, true, "fetch")
            .await?
            .ok_or_else(|| ApiError::conflict("the partner is not linked"))
    }

    /// Like [`fetch_company`](Self::fetch_company) for a link that was just made; a failure is only logged: the
    /// partner's next `Update` or a manual sync brings the data.
    pub(super) async fn fetch_company_logged(&self, domain: &Domain) {
        if let Err(error) = self.fetch_company(domain).await {
            tracing::warn!(?error, %domain, "federation sync: the company of the partner could not be fetched");
        }
    }

    /// Delivers the company of this instance, as it is released to partners, to the partner `domain` in an `Update`.
    pub async fn push_company(&self, domain: &Domain) -> Result<(), ApiError> {
        let instance = self
            .discovery
            .resolve(domain.as_str())
            .await
            .map_err(LinkError::from)?;
        let inbox = instance.actor.inbox.clone().ok_or(LinkError::NoInbox)?;
        let company = self.own_actor(Audience::Partner).await?.company_data();
        let activity = json!({
            "@context": [ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT],
            "id": self.new_activity_id(),
            "type": "Update",
            "actor": self.actor_url(),
            "to": [instance.actor.id],
            "published": OffsetDateTime::now_utc().format(&Rfc3339).unwrap_or_default(),
            "object": company,
        });
        self.deliver(&inbox, activity.to_string().as_bytes())
            .await
            .map_err(LinkError::from)?;
        Ok(())
    }

    /// Delivers the company to every linked partner. A partner that cannot be reached gets it later: the delivery is
    /// queued and tried again ([`super::deliveries`]); the version rule makes a late `Update` harmless.
    pub async fn push_company_to_partners(&self) {
        let links = match self.links(Some(LinkState::Linked)).await {
            Ok(links) => links,
            Err(error) => {
                tracing::error!(%error, "federation sync: the partners could not be listed");
                return;
            }
        };
        let company = match self.own_actor(Audience::Partner).await {
            Ok(actor) => actor.company_data(),
            Err(error) => {
                tracing::warn!(?error, "federation sync: the company could not be read");
                return;
            }
        };
        let transport = ActivityPubTransport::new(self);
        for link in links {
            let activity = json!({
                "@context": [ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT],
                "id": self.new_activity_id(),
                "type": "Update",
                "actor": self.actor_url(),
                "to": [link.actor_url],
                "published": OffsetDateTime::now_utc().format(&Rfc3339).unwrap_or_default(),
                "object": company,
            });
            let delivery = Delivery::CompanyUpdate {
                partner: link.domain.clone(),
                activity,
            };
            if let Err(error) = self.deliver_reliably(&transport, delivery).await {
                tracing::error!(%error, domain = %link.domain, "federation sync: the company could not be queued for the partner");
            }
        }
    }

    /// Tells the partners about a change of the company, in the background.
    pub fn announce_company_change(self: &Arc<Self>) {
        let federation = Arc::clone(self);
        tokio::spawn(async move { federation.push_company_to_partners().await });
    }
}

/// The company data a partner released to this instance, as received with the last `Update` or fetch.
#[derive(Debug, Serialize, ToSchema)]
pub struct PartnerCompany {
    /// Domain of the partner instance.
    #[schema(example = "f2.com")]
    pub domain: String,
    /// Version number of the partner's master data.
    pub version: i64,
    /// When the partner's version became valid (RFC 3339), as stated by the partner.
    pub updated: Option<String>,
    /// When this instance stored the data.
    #[serde(with = "time::serde::rfc3339")]
    pub received_at: OffsetDateTime,
    pub name: String,
    pub legal_form: String,
    pub address: Option<Address>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    pub vat_id: Option<String>,
    pub tax_number: Option<String>,
    pub register_court: Option<String>,
    pub register_number: Option<String>,
    pub managing_directors: Vec<String>,
    pub bank_accounts: Vec<BankAccount>,
}

impl TryFrom<StoredProfile> for PartnerCompany {
    type Error = ApiError;

    fn try_from(profile: StoredProfile) -> Result<Self, ApiError> {
        let company: Actor = serde_json::from_value(profile.data).map_err(ApiError::internal)?;
        Ok(Self {
            domain: profile.domain,
            version: profile.version,
            updated: company.updated,
            received_at: profile.received_at,
            name: company.name,
            legal_form: company.legal_form,
            address: company.address.map(|address| Address {
                street: address.street,
                postal_code: address.postal_code,
                city: address.city,
                country: address.country,
            }),
            email: company.email,
            phone: company.phone,
            website: company.url,
            vat_id: company.vat_id,
            tax_number: company.tax_number,
            register_court: company.register_court,
            register_number: company.register_number,
            managing_directors: company.managing_directors,
            bank_accounts: company
                .bank_accounts
                .into_iter()
                .map(|account| BankAccount {
                    account_holder: account.account_holder,
                    bank_name: account.bank_name,
                    iban: account.iban,
                    bic: account.bic,
                })
                .collect(),
        })
    }
}

/// The company data of a linked partner, as it released it to this instance (the partner view).
#[utoipa::path(
    get,
    path = "/api/v1/federation/links/{domain}/company",
    tag = "federation",
    security(("bearer" = [])),
    params(("domain" = String, Path, description = "Domain of the partner")),
    responses(
        (status = 200, description = "The company data of the partner", body = PartnerCompany),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No company data was received from this partner (it is not linked, or nothing arrived yet), or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn partner_company(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(domain): Path<String>,
) -> Result<Json<PartnerCompany>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let federation = enabled(&state)?;
    let domain = parse_domain(&domain)?;
    let profile = federation
        .profiles
        .get(domain.as_str())
        .await?
        .ok_or_else(|| ApiError::not_found("no company data was received from this partner"))?;
    Ok(Json(profile.try_into()?))
}

/// Synchronises with a linked partner by hand: fetches its current company data (replacing the stored data) and
/// delivers the company of this instance to it. Repairs what a lost `Update` left behind.
#[utoipa::path(
    post,
    path = "/api/v1/federation/links/{domain}/sync",
    tag = "federation",
    security(("bearer" = [])),
    params(("domain" = String, Path, description = "Domain of the partner")),
    responses(
        (status = 200, description = "The company data of the partner after the fetch", body = PartnerCompany),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The company of this instance is not configured, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The partner is not linked",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The partner is not reachable, refused the request or sent invalid data",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn sync_partner(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(domain): Path<String>,
) -> Result<Json<PartnerCompany>, ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = enabled(&state)?;
    let domain = parse_domain(&domain)?;
    let profile = federation.fetch_company(&domain).await?;
    federation.push_company(&domain).await?;
    Ok(Json(profile.try_into()?))
}
