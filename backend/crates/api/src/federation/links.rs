//! The partner handshake (E05-06): linking up with the instance of a business partner.
//!
//! The rules (which state follows from which request, decision or received activity) are in
//! [`fedifinance_federation::handshake`]; this module stores the links, delivers the activities and tells the users:
//!
//! - **Users** of this instance (permission `federation.manage`) ask a partner by its domain, accept or reject a request
//!   and remove a link through `/api/v1/federation/links`. The partner is found with discovery, the change is stored,
//!   and the activity (`Follow`, `Accept`, `Reject` or `Undo`) is delivered to its inbox; if that fails, the change is
//!   taken back and the request answers `502`.
//! - **Partners** deliver the same activities to `POST /inbox`. A signed activity authenticates the instance; the link
//!   of *its* domain decides what the activity does. A request of a stranger waits for a decision of a user, it never
//!   links on its own. Users are told by a notification (E04-14) and every change is written to the audit log.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use fedifinance_domain::{audit::NewAuditEntry, auth::Permission, auth::Role};
use fedifinance_federation::{
    Domain,
    actor::{ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT},
    handshake::{self, Command, Incoming, Link, Message, Notice, Refused, State as LinkState},
};
use fedifinance_infra::{
    InfraError,
    federation_links::{LinkValues, StoredLink},
    notifications::NewNotification,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    DeliveryError, DiscoveryError, Federation, deliveries::Delivery, enabled,
    transport::ActivityPubTransport,
};
use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
};

/// Longest `id` of an activity that is referred to.
const MAX_URL_LEN: usize = 2048;
/// At most this many links are listed.
const MAX_LINKS: i64 = 500;
/// How often a change is tried again if another change of the same link got in between.
const ATTEMPTS: usize = 3;

/// Entity type of a link in notifications and the audit log; its id is the domain of the partner.
pub const ENTITY_TYPE: &str = "federation_link";

/// What a user of this instance does to a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Request,
    Accept,
    Reject,
    Remove,
}

#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error(transparent)]
    Refused(#[from] Refused),
    #[error("there is no link to this partner")]
    Unknown,
    #[error("this is the domain of this instance")]
    OwnDomain,
    #[error("the link was changed at the same time")]
    Conflict,
    #[error(transparent)]
    Discovery(#[from] DiscoveryError),
    #[error("the actor of the partner has no inbox")]
    NoInbox,
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    #[error("the stored link is invalid: {0}")]
    Corrupt(String),
    #[error(transparent)]
    Infra(#[from] InfraError),
}

impl From<LinkError> for ApiError {
    fn from(error: LinkError) -> Self {
        match error {
            LinkError::Refused(refused) => ApiError::conflict(refused.to_string()),
            LinkError::Unknown => ApiError::not_found(error.to_string()),
            LinkError::OwnDomain => ApiError::validation(vec![FieldError::new(
                "domain",
                "must not be the domain of this instance",
            )]),
            LinkError::Conflict => ApiError::conflict(error.to_string()),
            LinkError::Discovery(DiscoveryError::Invalid(
                fedifinance_federation::Error::InvalidDomain(message),
            )) => ApiError::validation(vec![FieldError::new("domain", message)]),
            LinkError::Discovery(DiscoveryError::Blocked(domain)) => {
                ApiError::conflict(format!("the domain `{domain}` is blocked"))
            }
            LinkError::Discovery(DiscoveryError::RateLimited(seconds)) => {
                ApiError::too_many_requests(
                    "too many lookups of partners, try again later",
                    seconds,
                )
            }
            LinkError::Discovery(cause) => {
                tracing::warn!(%cause, "federation link: the partner could not be found");
                ApiError::bad_gateway("the partner is not a reachable FediFinance instance")
            }
            LinkError::NoInbox => {
                ApiError::bad_gateway("the partner is not a reachable FediFinance instance")
            }
            LinkError::Delivery(DeliveryError::Blocked(domain)) => {
                ApiError::conflict(format!("the domain `{domain}` is blocked"))
            }
            LinkError::Delivery(DeliveryError::RateLimited(seconds)) => {
                ApiError::too_many_requests(
                    "too many requests to the partner, try again later",
                    seconds,
                )
            }
            LinkError::Delivery(cause) => {
                tracing::warn!(%cause, "federation link: the activity could not be delivered");
                ApiError::bad_gateway("the activity could not be delivered to the partner")
            }
            LinkError::Corrupt(cause) => ApiError::internal(cause),
            LinkError::Infra(cause) => ApiError::from(cause),
        }
    }
}

pub(super) fn to_link(stored: &StoredLink) -> Result<Link, LinkError> {
    let state = LinkState::parse(&stored.state).ok_or_else(|| {
        LinkError::Corrupt(format!(
            "unknown state `{}` of `{}`",
            stored.state, stored.domain
        ))
    })?;
    Ok(Link {
        state,
        local_follow: stored.local_follow.clone(),
        remote_follow: stored.remote_follow.clone(),
    })
}

fn values_of(link: &Link, actor_url: &str) -> LinkValues {
    LinkValues {
        actor_url: actor_url.to_owned(),
        state: link.state.as_str().to_owned(),
        local_follow: link.local_follow.clone(),
        remote_follow: link.remote_follow.clone(),
    }
}

impl Federation {
    /// A fresh id for an activity of this instance. Activities are delivered, not published: the id is only a name.
    pub(super) fn new_activity_id(&self) -> String {
        format!("{}/activities/{}", self.origin(), Uuid::new_v4())
    }

    /// The links to partners, most recently changed first.
    pub async fn links(&self, state: Option<LinkState>) -> Result<Vec<StoredLink>, LinkError> {
        let states: Vec<String> = state
            .iter()
            .map(|state| state.as_str().to_owned())
            .collect();
        Ok(self.links.list(&states, MAX_LINKS).await?)
    }

    /// A user of this instance asks a partner, decides about its request, or ends a link (`by` is the user, for the
    /// audit log). The activity for the partner is delivered before this returns; if that fails, nothing has changed.
    pub async fn change_link(
        &self,
        domain: &Domain,
        action: Action,
        by: &str,
    ) -> Result<StoredLink, LinkError> {
        if *domain == self.domain {
            return Err(LinkError::OwnDomain);
        }
        let current = self.links.get(domain.as_str()).await?;
        if current.is_none() && action != Action::Request {
            return Err(LinkError::Unknown);
        }
        let link = current.as_ref().map(to_link).transpose()?;
        let command = match action {
            Action::Request => Command::Request {
                follow_id: self.new_activity_id(),
            },
            Action::Accept => Command::Accept,
            Action::Reject => Command::Reject,
            Action::Remove => Command::Remove,
        };
        let outcome = handshake::command(link.as_ref(), command)?;

        let instance = self.discovery.resolve(domain.as_str()).await?;
        let inbox = instance.actor.inbox.clone().ok_or(LinkError::NoInbox)?;
        let values = values_of(&outcome.link, &instance.actor.id);
        let saved = self
            .links
            .save(domain.as_str(), current.as_ref(), &values)
            .await?
            .ok_or(LinkError::Conflict)?;
        if let Some(message) = &outcome.send {
            let activity = self.handshake_activity(message, &instance.actor.id);
            if let Err(error) = self.deliver(&inbox, activity.to_string().as_bytes()).await {
                self.revert_link(&saved, current.as_ref()).await;
                return Err(error.into());
            }
        }
        self.record(by, "local", domain, &saved).await?;
        self.after_change(domain, current.as_ref(), &saved).await?;
        Ok(saved)
    }

    /// What follows a change of a link: the data of a partner is only kept while the link is `linked`, and a new link
    /// starts with the initial fetch of the partner's company (E05-07).
    async fn after_change(
        &self,
        domain: &Domain,
        previous: Option<&StoredLink>,
        saved: &StoredLink,
    ) -> Result<(), InfraError> {
        let linked = LinkState::Linked.as_str();
        if saved.state != linked {
            self.profiles.delete(domain.as_str()).await?;
        } else if previous.is_none_or(|previous| previous.state != linked) {
            self.fetch_company_logged(domain).await;
        }
        Ok(())
    }

    /// Takes back a change that could not be delivered, if the link is still as it was stored.
    async fn revert_link(&self, saved: &StoredLink, previous: Option<&StoredLink>) {
        let reverted = match previous {
            None => self.links.delete(saved).await.map(|_| ()),
            Some(previous) => self
                .links
                .save(&saved.domain, Some(saved), &previous.values())
                .await
                .map(|_| ()),
        };
        if let Err(error) = reverted {
            tracing::error!(%error, domain = %saved.domain, "federation link: the change could not be taken back");
        }
        if previous.is_none_or(|previous| previous.state != LinkState::Linked.as_str())
            && let Err(error) = self.profiles.delete(&saved.domain).await
        {
            tracing::error!(%error, domain = %saved.domain, "federation link: the company data could not be removed");
        }
    }

    /// Processes a handshake activity of a partner whose signature was verified. `domain` and `actor_url` are the
    /// partner's as proven by the signature. An activity that does not fit the state of the link is ignored.
    pub(super) async fn receive_handshake(
        &self,
        domain: &Domain,
        actor_url: &str,
        incoming: Incoming,
    ) -> Result<(), LinkError> {
        for _ in 0..ATTEMPTS {
            let current = self.links.get(domain.as_str()).await?;
            let link = current.as_ref().map(to_link).transpose()?;
            let Some(outcome) = handshake::receive(link.as_ref(), incoming.clone()) else {
                tracing::info!(%domain, ?incoming, "inbox: handshake activity ignored, it does not fit the link");
                return Ok(());
            };
            let values = values_of(&outcome.link, actor_url);
            let saved = match &current {
                Some(current) if current.values() == values => current.clone(),
                _ => match self
                    .links
                    .save(domain.as_str(), current.as_ref(), &values)
                    .await?
                {
                    Some(saved) => saved,
                    None => continue,
                },
            };
            let changed = current
                .as_ref()
                .is_none_or(|current| current.revision != saved.revision);
            if changed {
                self.record(actor_url, "partner", domain, &saved).await?;
            }
            if let Some(notice) = outcome.notice {
                self.notify(notice, domain).await?;
            }
            if let Some(message) = outcome.send {
                self.answer(domain, actor_url, &message).await;
            }
            if changed {
                self.after_change(domain, current.as_ref(), &saved).await?;
            }
            return Ok(());
        }
        Err(LinkError::Conflict)
    }

    /// Delivers the answer to a request of the partner. The link is made already; if the partner cannot be reached,
    /// the answer is queued and delivered later ([`super::deliveries`]).
    async fn answer(&self, domain: &Domain, actor_url: &str, message: &Message) {
        let delivery = Delivery::Handshake {
            partner: domain.to_string(),
            activity: self.handshake_activity(message, actor_url),
        };
        if let Err(error) = self
            .deliver_reliably(&ActivityPubTransport::new(self), delivery)
            .await
        {
            tracing::warn!(%error, %domain, "federation link: the answer could not be queued");
        }
    }

    async fn notify(&self, notice: Notice, domain: &Domain) -> Result<(), InfraError> {
        let (kind, title) = match notice {
            Notice::Requested => (
                "federation.link_requested",
                format!("{domain} asks to link up as a partner"),
            ),
            Notice::Linked => (
                "federation.link_linked",
                format!("{domain} is linked as a partner"),
            ),
            Notice::Rejected => (
                "federation.link_rejected",
                format!("{domain} rejected the request to link up"),
            ),
            Notice::Ended => ("federation.link_ended", format!("{domain} ended the link")),
            Notice::Withdrawn => (
                "federation.link_withdrawn",
                format!("{domain} withdrew its request to link up"),
            ),
        };
        self.notifications
            .create(
                &NewNotification::new(kind, title)
                    .entity(ENTITY_TYPE, domain.as_str())
                    .for_role(Role::Owner.as_str()),
            )
            .await?;
        Ok(())
    }

    /// Writes a change of a link to the audit log. `side` says who made it: a `local` user or the `partner`.
    async fn record(
        &self,
        by: &str,
        side: &str,
        domain: &Domain,
        saved: &StoredLink,
    ) -> Result<(), InfraError> {
        self.audit
            .append(
                NewAuditEntry::new(by, format!("federation.link_{}", saved.state))
                    .entity(ENTITY_TYPE, domain.as_str())
                    .payload(json!({"state": saved.state, "changed_by": side})),
            )
            .await?;
        Ok(())
    }

    /// The activity for `message`, addressed to `partner` (its actor URL). `Accept` and `Reject` answer a `Follow` of
    /// the partner, `Undo` takes back one of this instance; the `Follow` is embedded, as ActivityPub implementations
    /// expect it.
    fn handshake_activity(&self, message: &Message, partner: &str) -> Value {
        let me = self.actor_url();
        let follow = |id: &str, actor: &str, object: &str| json!({"id": id, "type": "Follow", "actor": actor, "object": object});
        let (kind, id, object) = match message {
            Message::Follow { id } => ("Follow", id.clone(), Value::String(partner.to_owned())),
            Message::Accept { follow: id } => {
                ("Accept", self.new_activity_id(), follow(id, partner, &me))
            }
            Message::Reject { follow: id } => {
                ("Reject", self.new_activity_id(), follow(id, partner, &me))
            }
            Message::Undo { follow: id } => {
                ("Undo", self.new_activity_id(), follow(id, &me, partner))
            }
        };
        json!({
            "@context": [ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT],
            "id": id,
            "type": kind,
            "actor": me,
            "to": [partner],
            "published": OffsetDateTime::now_utc().format(&Rfc3339).unwrap_or_default(),
            "object": object,
        })
    }
}

/// Reads a handshake activity of a partner. `None` for activities of other types. The `Follow` has to be addressed
/// to this instance (`own_actor`); the other activities refer to a `Follow`, by its id or embedded.
pub(super) fn parse(
    kind: &str,
    body: &[u8],
    own_actor: &str,
) -> Result<Option<Incoming>, ApiError> {
    if !matches!(kind, "Follow" | "Accept" | "Reject" | "Undo") {
        return Ok(None);
    }
    let invalid = |detail: &str| ApiError::bad_request(format!("invalid {kind}: {detail}"));
    let activity: Value = serde_json::from_slice(body).map_err(|_| invalid("not JSON"))?;
    let object = activity.get("object");
    if kind == "Follow" {
        if object.and_then(Value::as_str) != Some(own_actor) {
            return Err(invalid("the object must be the actor of this instance"));
        }
        let id = activity
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("the id is missing"))?;
        return Ok(Some(Incoming::Follow { id: id.to_owned() }));
    }
    if let Some(Value::Object(embedded)) = object
        && embedded.get("type").and_then(Value::as_str) != Some("Follow")
    {
        return Err(invalid("the object must be a Follow"));
    }
    let follow = object
        .and_then(reference)
        .filter(|id| id.len() <= MAX_URL_LEN)
        .ok_or_else(|| invalid("the object must be a Follow or its id"))?;
    Ok(Some(match kind {
        "Accept" => Incoming::Accept { follow },
        "Reject" => Incoming::Reject { follow },
        _ => Incoming::Undo { follow },
    }))
}

/// The id of an object that is given as an id or embedded.
fn reference(value: &Value) -> Option<String> {
    match value {
        Value::String(id) => Some(id.clone()),
        Value::Object(object) => object.get("id")?.as_str().map(str::to_owned),
        _ => None,
    }
}

// ----- HTTP API for the users of this instance -----

/// The link to a partner instance.
#[derive(Debug, Serialize, ToSchema)]
pub struct PartnerLink {
    /// Domain of the partner instance.
    #[schema(example = "f2.com")]
    pub domain: String,
    /// Actor URL of the partner instance.
    #[schema(example = "https://f2.com/actor")]
    pub actor_url: String,
    /// `requested`: this instance asked and waits; `received`: the partner asked and a user has to decide; `linked`;
    /// `rejected`: a request was refused (by either side); `removed`: a link or a request was ended.
    #[schema(example = "linked")]
    pub state: PartnerLinkState,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PartnerLinkState {
    Requested,
    Received,
    Linked,
    Rejected,
    Removed,
}

impl From<PartnerLinkState> for LinkState {
    fn from(state: PartnerLinkState) -> Self {
        match state {
            PartnerLinkState::Requested => LinkState::Requested,
            PartnerLinkState::Received => LinkState::Received,
            PartnerLinkState::Linked => LinkState::Linked,
            PartnerLinkState::Rejected => LinkState::Rejected,
            PartnerLinkState::Removed => LinkState::Removed,
        }
    }
}

impl From<LinkState> for PartnerLinkState {
    fn from(state: LinkState) -> Self {
        match state {
            LinkState::Requested => PartnerLinkState::Requested,
            LinkState::Received => PartnerLinkState::Received,
            LinkState::Linked => PartnerLinkState::Linked,
            LinkState::Rejected => PartnerLinkState::Rejected,
            LinkState::Removed => PartnerLinkState::Removed,
        }
    }
}

impl TryFrom<StoredLink> for PartnerLink {
    type Error = LinkError;

    fn try_from(stored: StoredLink) -> Result<Self, LinkError> {
        let state = to_link(&stored)?.state.into();
        Ok(Self {
            domain: stored.domain,
            actor_url: stored.actor_url,
            state,
            created_at: stored.created_at,
            updated_at: stored.updated_at,
        })
    }
}

/// The links to partner instances, most recently changed first.
#[derive(Debug, Serialize, ToSchema)]
pub struct PartnerLinks {
    pub items: Vec<PartnerLink>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LinkParams {
    /// Only links in this state.
    pub state: Option<PartnerLinkState>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RequestLink {
    /// Domain of the partner's FediFinance instance, e.g. `f2.com` (no scheme, no path).
    #[schema(example = "f2.com")]
    pub domain: String,
}

pub(super) fn parse_domain(input: &str) -> Result<Domain, ApiError> {
    Domain::parse(input).map_err(|error| match error {
        fedifinance_federation::Error::InvalidDomain(message) => {
            ApiError::validation(vec![FieldError::new("domain", message)])
        }
        other => ApiError::internal(other),
    })
}

/// Lists the links to partner instances, optionally only those in one state (e.g. `received`: requests waiting for a
/// decision).
#[utoipa::path(
    get,
    path = "/api/v1/federation/links",
    tag = "federation",
    security(("bearer" = [])),
    params(LinkParams),
    responses(
        (status = 200, description = "The links, the most recently changed first", body = PartnerLinks),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 400, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_links(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<LinkParams>,
) -> Result<Json<PartnerLinks>, ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = enabled(&state)?;
    let items = federation
        .links(params.state.map(LinkState::from))
        .await?
        .into_iter()
        .map(PartnerLink::try_from)
        .collect::<Result<_, _>>()?;
    Ok(Json(PartnerLinks { items }))
}

/// Asks the instance behind a domain to link up as a partner (`Follow`). The partner decides; the state is
/// `requested` until it answers. If the partner has asked this instance already, this accepts its request.
#[utoipa::path(
    post,
    path = "/api/v1/federation/links",
    tag = "federation",
    security(("bearer" = [])),
    request_body = RequestLink,
    responses(
        (status = 201, description = "The request was delivered", body = PartnerLink),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The partner is linked already, or a request is pending",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The domain is invalid or the domain of this instance",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The partner is not a reachable FediFinance instance, or refused the activity",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn request_link(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<RequestLink>,
) -> Result<(StatusCode, Json<PartnerLink>), ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = enabled(&state)?;
    let domain = parse_domain(&request.domain)?;
    let stored = federation
        .change_link(&domain, Action::Request, &identity.actor())
        .await?;
    Ok((StatusCode::CREATED, Json(stored.try_into()?)))
}

async fn decide(
    state: AppState,
    identity: fedifinance_domain::auth::Identity,
    domain: String,
    action: Action,
) -> Result<Json<PartnerLink>, ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = enabled(&state)?;
    let domain = parse_domain(&domain)?;
    let stored = federation
        .change_link(&domain, action, &identity.actor())
        .await?;
    Ok(Json(stored.try_into()?))
}

/// Accepts the request of a partner (`Accept`); the link is made.
#[utoipa::path(
    post,
    path = "/api/v1/federation/links/{domain}/accept",
    tag = "federation",
    security(("bearer" = [])),
    params(("domain" = String, Path, description = "Domain of the partner")),
    responses(
        (status = 200, description = "The link is made", body = PartnerLink),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no link to this partner, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The partner has no pending request",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The partner is not reachable or refused the activity; nothing was changed",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn accept_link(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(domain): Path<String>,
) -> Result<Json<PartnerLink>, ApiError> {
    decide(state, identity, domain, Action::Accept).await
}

/// Rejects the request of a partner (`Reject`).
#[utoipa::path(
    post,
    path = "/api/v1/federation/links/{domain}/reject",
    tag = "federation",
    security(("bearer" = [])),
    params(("domain" = String, Path, description = "Domain of the partner")),
    responses(
        (status = 200, description = "The request is rejected", body = PartnerLink),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no link to this partner, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The partner has no pending request",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The partner is not reachable or refused the activity; nothing was changed",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn reject_link(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(domain): Path<String>,
) -> Result<Json<PartnerLink>, ApiError> {
    decide(state, identity, domain, Action::Reject).await
}

/// Ends the link to a partner (`Undo` of the own request, or `Reject` of the one it accepted), or withdraws a pending
/// request of this instance.
#[utoipa::path(
    post,
    path = "/api/v1/federation/links/{domain}/remove",
    tag = "federation",
    security(("bearer" = [])),
    params(("domain" = String, Path, description = "Domain of the partner")),
    responses(
        (status = 200, description = "The link is removed", body = PartnerLink),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no link to this partner, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "There is no link or own request to remove",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The partner is not reachable or refused the activity; nothing was changed",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn remove_link(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(domain): Path<String>,
) -> Result<Json<PartnerLink>, ApiError> {
    decide(state, identity, domain, Action::Remove).await
}
