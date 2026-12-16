//! Reliable delivery to partners (E05-09): what this instance sends to a partner is not lost when the partner is
//! down. Invoices, status reports, company updates and the answers to a partner's request for a link are delivered
//! with [`Federation::deliver_reliably`]: one attempt at once, and if it fails the delivery is queued in the job
//! queue (`jobs`, kind [`DELIVER_KIND`]) and the worker tries again with exponential backoff.
//!
//! - **Retry and backoff.** The first retry follows after [`DeliveryPolicy::retry`]`.base` (30 s by default), then
//!   the delay doubles up to 6 hours; after [`DeliveryPolicy::max_attempts`] retries (14, about 27 hours in all) the
//!   delivery is given up. Every attempt signs the request anew, so the signature is always fresh.
//! - **Idempotency.** A delivery is queued once (the idempotency key of the job names the document, the status
//!   report or the activity), the activity keeps its `id` over all attempts, and the receiver stores an activity
//!   once, an invoice once per `id` and a status report once per `id`. A delivery that arrives twice (the answer got
//!   lost, or the worker died after the partner had accepted it) therefore changes nothing.
//! - **Dead letters.** A delivery that is given up stays in the queue as `dead`: an invoice becomes `failed`, the
//!   owners are notified (`federation.delivery_failed`) and the audit log records it. `POST …/{id}/retry` gives it
//!   another round, for example once the partner is back.
//! - **Monitoring.** `GET /api/v1/federation/deliveries` lists the deliveries (the newest first, optionally one
//!   state) and counts them per state; the log has a line for every failed attempt.
//!
//! Not queued: the handshake that a user makes (a request, its decision, ending a link) and the reports a user makes
//! by hand. They are answered at once (`502` if the partner cannot be reached) and take no effect then, so that the
//! user knows where things stand.

use std::{sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use fedifinance_domain::{audit::NewAuditEntry, auth::Permission, auth::Role};
use fedifinance_federation::Domain;
use fedifinance_infra::{
    InfraError,
    jobs::{Job, JobCounts, JobError, JobState, NewJob, RetryPolicy, Worker},
    notifications::NewNotification,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    Federation, documents,
    transport::{ActivityPubTransport, DocumentTransport},
};
use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, FieldError, Problem},
    extract::ApiQuery,
    pagination::PageParams,
};

/// Kind of the jobs that deliver to a partner.
pub const DELIVER_KIND: &str = "federation.deliver";
/// Entity type of a delivery in the audit log and in notifications; its id is the id of the job.
pub const ENTITY_TYPE: &str = "federation_delivery";

/// How often and how fast a failed delivery is tried again.
#[derive(Debug, Clone, Copy)]
pub struct DeliveryPolicy {
    /// Delay before the first retry and growth of the delay (it doubles every time, up to `retry.max`).
    pub retry: RetryPolicy,
    /// Retries after the first attempt; the delivery is given up when they are used.
    pub max_attempts: i32,
}

impl Default for DeliveryPolicy {
    fn default() -> Self {
        Self {
            retry: RetryPolicy {
                base: Duration::from_secs(30),
                max: Duration::from_secs(6 * 3600),
            },
            max_attempts: 14,
        }
    }
}

/// What is delivered to which partner; the payload of the job.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "purpose", rename_all = "snake_case")]
pub(super) enum Delivery {
    /// An `ff:Invoice` of the outgoing document `document`.
    Invoice {
        partner: String,
        document: Uuid,
        object: Value,
    },
    /// An `ff:InvoiceStatus` of the incoming document `document`.
    InvoiceStatus {
        partner: String,
        document: Uuid,
        status_id: String,
        object: Value,
    },
    /// An `Update` with the company of this instance.
    CompanyUpdate { partner: String, activity: Value },
    /// An `Accept` or `Reject` that answers a request of the partner.
    Handshake { partner: String, activity: Value },
}

impl Delivery {
    fn partner(&self) -> &str {
        match self {
            Self::Invoice { partner, .. }
            | Self::InvoiceStatus { partner, .. }
            | Self::CompanyUpdate { partner, .. }
            | Self::Handshake { partner, .. } => partner,
        }
    }

    fn document(&self) -> Option<Uuid> {
        match self {
            Self::Invoice { document, .. } | Self::InvoiceStatus { document, .. } => {
                Some(*document)
            }
            _ => None,
        }
    }

    fn what(&self) -> &'static str {
        match self {
            Self::Invoice { .. } => "invoice",
            Self::InvoiceStatus { .. } => "invoice status report",
            Self::CompanyUpdate { .. } => "company update",
            Self::Handshake { .. } => "answer to a link request",
        }
    }

    /// Names the delivery for the whole life of the job, so that it is queued once.
    fn key(&self) -> String {
        let name = match self {
            Self::Invoice { document, .. } => format!("invoice:{document}"),
            Self::InvoiceStatus { status_id, .. } => format!("status:{status_id}"),
            Self::CompanyUpdate { activity, .. } | Self::Handshake { activity, .. } => {
                format!("activity:{}", activity["id"].as_str().unwrap_or_default())
            }
        };
        format!("{DELIVER_KIND}:{name}")
    }
}

/// How a delivery went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Delivered,
    /// The partner could not be reached; the delivery is in the queue and tried again.
    Queued,
}

impl Federation {
    /// Replaces the policy for retries (the tests make it fast).
    #[must_use]
    pub fn with_delivery_policy(mut self, policy: DeliveryPolicy) -> Self {
        self.delivery = policy;
        self
    }

    /// Lets `worker` run the retries of failed deliveries.
    pub fn register_delivery(self: &Arc<Self>, worker: Worker) -> Worker {
        let federation = Arc::clone(self);
        worker.register(DELIVER_KIND, move |job| {
            let federation = Arc::clone(&federation);
            async move { federation.run_delivery(job).await }
        })
    }

    /// Delivers `delivery` once; if that fails, it is queued for the retries.
    pub(super) async fn deliver_reliably(
        &self,
        transport: &dyn DocumentTransport,
        delivery: Delivery,
    ) -> Result<Outcome, InfraError> {
        let error = match self.attempt(transport, &delivery).await {
            Ok(()) => {
                self.delivered(&delivery).await?;
                return Ok(Outcome::Delivered);
            }
            Err(error) => error,
        };
        tracing::warn!(partner = delivery.partner(), what = delivery.what(), %error, "federation: delivery failed, it is queued");
        let payload = serde_json::to_value(&delivery).map_err(|error| {
            InfraError::Corrupt(format!("the delivery has no JSON form: {error}"))
        })?;
        let first_retry = OffsetDateTime::now_utc()
            + time::Duration::try_from(self.delivery.retry.base).unwrap_or(time::Duration::ZERO);
        self.jobs
            .enqueue(
                NewJob::new(DELIVER_KIND, payload)
                    .idempotency_key(delivery.key())
                    .max_attempts(self.delivery.max_attempts)
                    .backoff(self.delivery.retry)
                    .run_at(first_retry),
            )
            .await?;
        self.attempt_failed(&delivery, &error).await?;
        Ok(Outcome::Queued)
    }

    /// One attempt; the error says why it failed.
    async fn attempt(
        &self,
        transport: &dyn DocumentTransport,
        delivery: &Delivery,
    ) -> Result<(), String> {
        let partner = Domain::parse(delivery.partner()).map_err(|error| error.to_string())?;
        match delivery {
            Delivery::Invoice { object, .. } => transport
                .send_invoice(&partner, object)
                .await
                .map_err(|error| error.to_string()),
            Delivery::InvoiceStatus { object, .. } => transport
                .send_status(&partner, object)
                .await
                .map_err(|error| error.to_string()),
            Delivery::CompanyUpdate { activity, .. } | Delivery::Handshake { activity, .. } => {
                let instance = self
                    .discovery
                    .resolve(partner.as_str())
                    .await
                    .map_err(|error| error.to_string())?;
                let inbox = instance
                    .actor
                    .inbox
                    .clone()
                    .ok_or_else(|| "the partner has no inbox".to_owned())?;
                self.deliver(&inbox, activity.to_string().as_bytes())
                    .await
                    .map_err(|error| error.to_string())
            }
        }
    }

    /// The partner has the delivery.
    async fn delivered(&self, delivery: &Delivery) -> Result<(), InfraError> {
        match delivery {
            Delivery::Invoice { document, .. } => {
                self.documents
                    .set_delivery(*document, "delivered", None)
                    .await
            }
            Delivery::InvoiceStatus { status_id, .. } => {
                self.documents.mark_status_delivered(status_id).await
            }
            Delivery::CompanyUpdate { .. } | Delivery::Handshake { .. } => Ok(()),
        }
    }

    /// An attempt failed and another follows.
    async fn attempt_failed(&self, delivery: &Delivery, error: &str) -> Result<(), InfraError> {
        match delivery {
            Delivery::Invoice { document, .. } => {
                self.documents
                    .set_delivery(*document, "pending", Some(error))
                    .await
            }
            _ => Ok(()),
        }
    }

    /// The job of the worker: one retry.
    async fn run_delivery(&self, job: Job) -> Result<(), JobError> {
        let delivery: Delivery = serde_json::from_value(job.payload.clone())
            .map_err(|error| JobError(format!("the delivery is not valid: {error}")))?;
        let transport = ActivityPubTransport::new(self);
        match self.attempt(&transport, &delivery).await {
            Ok(()) => Ok(self.delivered(&delivery).await?),
            Err(error) => {
                let last = job.attempts >= job.max_attempts;
                let recorded = if last {
                    self.given_up(&delivery, job.id, job.attempts, &error).await
                } else {
                    self.attempt_failed(&delivery, &error).await
                };
                if let Err(recorded) = recorded {
                    tracing::error!(%recorded, job = %job.id, "federation: the failed delivery could not be recorded");
                }
                Err(JobError(error))
            }
        }
    }

    /// The last attempt failed: the delivery is a dead letter. The invoice is `failed`, the owners are told.
    async fn given_up(
        &self,
        delivery: &Delivery,
        job: Uuid,
        attempts: i32,
        error: &str,
    ) -> Result<(), InfraError> {
        if let Delivery::Invoice { document, .. } = delivery {
            self.documents
                .set_delivery(*document, "failed", Some(error))
                .await?;
        }
        self.audit
            .append(
                NewAuditEntry::new(self.actor_url(), "federation.delivery_failed")
                    .entity(ENTITY_TYPE, job.to_string())
                    .payload(json!({
                        "partner": delivery.partner(),
                        "what": delivery.what(),
                        "attempts": attempts,
                        "error": error,
                    })),
            )
            .await?;
        let (entity_type, entity_id) = match delivery.document() {
            Some(document) => (documents::ENTITY_TYPE, document),
            None => (ENTITY_TYPE, job),
        };
        self.notifications
            .create(
                &NewNotification::new(
                    "federation.delivery_failed",
                    format!(
                        "The {} could not be delivered to {} and was given up",
                        delivery.what(),
                        delivery.partner()
                    ),
                )
                .entity(entity_type, entity_id.to_string())
                .for_role(Role::Owner.as_str()),
            )
            .await?;
        Ok(())
    }
}

/// The routes of the users.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/federation/deliveries", get(list_deliveries))
        .route("/federation/deliveries/{id}/retry", post(retry_delivery))
}

/// A delivery to a partner that did not succeed at the first attempt.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeliveryItem {
    pub id: Uuid,
    /// `invoice`, `invoice_status`, `company_update` or `handshake`.
    #[schema(example = "invoice")]
    pub purpose: String,
    /// Domain of the partner.
    pub partner_domain: String,
    /// The document an invoice or status report belongs to.
    pub document_id: Option<Uuid>,
    /// `queued` (waits for its next attempt), `running`, `delivered` (a retry succeeded) or `dead` (given up;
    /// `POST …/retry` tries again).
    #[schema(example = "queued")]
    pub state: &'static str,
    /// Retries made so far (including the running one).
    pub attempts: i32,
    /// Retries after which the delivery is given up.
    pub max_attempts: i32,
    /// When the next retry is due; only for `queued`.
    #[serde(with = "time::serde::rfc3339::option")]
    pub next_attempt_at: Option<OffsetDateTime>,
    /// Why the last attempt failed.
    pub last_error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// When the delivery succeeded or was given up.
    #[serde(with = "time::serde::rfc3339::option")]
    pub finished_at: Option<OffsetDateTime>,
}

fn state_name(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "queued",
        JobState::Running => "running",
        JobState::Succeeded => "delivered",
        JobState::Failed => "dead",
    }
}

fn parse_state(name: &str) -> Option<JobState> {
    [
        JobState::Queued,
        JobState::Running,
        JobState::Succeeded,
        JobState::Failed,
    ]
    .into_iter()
    .find(|state| state_name(*state) == name)
}

impl From<Job> for DeliveryItem {
    fn from(job: Job) -> Self {
        let text = |name: &str| {
            job.payload
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            id: job.id,
            purpose: text("purpose"),
            partner_domain: text("partner"),
            document_id: job
                .payload
                .get("document")
                .and_then(Value::as_str)
                .and_then(|document| document.parse().ok()),
            state: state_name(job.state),
            attempts: job.attempts,
            max_attempts: job.max_attempts,
            next_attempt_at: (job.state == JobState::Queued).then_some(job.run_at),
            last_error: job.last_error,
            created_at: job.created_at,
            finished_at: job.finished_at,
        }
    }
}

/// The number of deliveries per state, over all pages.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeliveryCounts {
    pub queued: i64,
    pub running: i64,
    pub delivered: i64,
    /// Given up. This is the number to watch.
    pub dead: i64,
}

impl From<JobCounts> for DeliveryCounts {
    fn from(counts: JobCounts) -> Self {
        Self {
            queued: counts.queued,
            running: counts.running,
            delivered: counts.succeeded,
            dead: counts.failed,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeliveryPage {
    pub items: Vec<DeliveryItem>,
    pub page: u32,
    pub per_page: u32,
    /// Deliveries in the requested state, over all pages.
    pub total: u64,
    /// Deliveries per state, whatever state was requested.
    pub counts: DeliveryCounts,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Only deliveries in this state: `queued`, `running`, `delivered` or `dead`.
    pub state: Option<String>,
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
}

/// The deliveries that did not succeed at the first attempt (the ones that are tried again, the ones that
/// succeeded later and the dead letters), the newest first, and how many there are per state.
#[utoipa::path(
    get,
    path = "/api/v1/federation/deliveries",
    tag = "federation",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of deliveries", body = DeliveryPage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_deliveries(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<DeliveryPage>, ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = super::enabled(&state)?;
    let filter = match params.state.as_deref() {
        None => None,
        Some(name) => Some(parse_state(name).ok_or_else(|| {
            ApiError::validation(vec![FieldError::new(
                "state",
                "must be `queued`, `running`, `delivered` or `dead`",
            )])
        })?),
    };
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let (jobs, total) = federation
        .jobs
        .list(DELIVER_KIND, filter, page.limit(), page.offset())
        .await?;
    let counts = federation.jobs.counts(DELIVER_KIND).await?;
    Ok(Json(DeliveryPage {
        items: jobs.into_iter().map(DeliveryItem::from).collect(),
        page: page.page,
        per_page: page.per_page,
        total: u64::try_from(total).unwrap_or(0),
        counts: counts.into(),
    }))
}

/// Gives a dead delivery another round: it is queued again with all its retries, due now.
#[utoipa::path(
    post,
    path = "/api/v1/federation/deliveries/{id}/retry",
    tag = "federation",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Id of the delivery")),
    responses(
        (status = 200, description = "The delivery, queued again", body = DeliveryItem),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such delivery, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The delivery is not dead",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn retry_delivery(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<DeliveryItem>, ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = super::enabled(&state)?;
    let not_found = || ApiError::not_found("there is no such delivery");
    let id: Uuid = id.parse().map_err(|_| not_found())?;
    let job = federation
        .jobs
        .get(id)
        .await?
        .filter(|job| job.kind == DELIVER_KIND)
        .ok_or_else(not_found)?;
    if !federation.jobs.requeue(id).await? {
        return Err(ApiError::conflict(
            "only a dead delivery can be tried again",
        ));
    }
    let item = DeliveryItem::from(job);
    if let Some(document) = item.document_id
        && item.purpose == "invoice"
    {
        federation
            .documents
            .set_delivery(document, "pending", item.last_error.as_deref())
            .await?;
    }
    federation
        .audit
        .append(
            NewAuditEntry::new(identity.actor(), "federation.delivery_retried")
                .entity(ENTITY_TYPE, id.to_string())
                .payload(json!({"partner": item.partner_domain, "purpose": item.purpose})),
        )
        .await?;
    let job = federation.jobs.get(id).await?.ok_or_else(not_found)?;
    Ok(Json(job.into()))
}
