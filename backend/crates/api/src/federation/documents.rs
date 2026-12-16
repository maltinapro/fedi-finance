//! Delivery of documents to partners (E05-08): invoices (`ff:Invoice`) go to a linked partner and arrive as drafts
//! there, status reports (`ff:InvoiceStatus`) travel back. The rules for the documents are in
//! [`fedifinance_federation::document`], the way they travel is [`DocumentTransport`].
//!
//! - **Sending.** `POST /api/v1/federation/documents` takes the fields of the invoice and its attachments (PDF, XML).
//!   The attachments are stored in the bucket `data` (`documents/outgoing/<id>/<n>`), the invoice gets its `id`, the
//!   SHA-256 and size of every attachment, and is delivered to the partner in a `Create` activity. The attachments
//!   are not part of the activity: the partner fetches them with a signed `GET` from `/invoices/<id>/attachments/<n>`
//!   on this instance, which serves only the addressee of the invoice. A delivery that fails stays `pending` and is
//!   tried again by the queue ([`super::deliveries`], E05-09); once it is given up the invoice is `failed`.
//! - **Receiving.** `POST /inbox` takes a `Create` with an `ff:Invoice` from a linked partner, checks it, fetches the
//!   attachments from the origin of the sender and compares size and SHA-256. The invoice becomes a **draft**
//!   (`incoming`, state `draft`); nothing is booked or paid without a user. The partner is told `received`. If an
//!   attachment does not match its checksum, the invoice is refused (state `rejected`, no files) and the partner is told
//!   `rejected` with the reason.
//! - **Status.** The recipient reports `in_process`, `under_query`, `conditionally_accepted`, `accepted`, `rejected`
//!   and `paid` by hand (`POST …/{id}/status`), following the rules of
//!   [`InvoiceStatus::may_follow`](fedifinance_federation::document::InvoiceStatus::may_follow). The issuer stores every
//!   report once (by its id); the latest one that is newer than the current one becomes the status of the invoice,
//!   unless that is final (`rejected`, `paid`).
//!
//! The documents stay when a link ends: they are business records.

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::Response,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use fedifinance_domain::{audit::NewAuditEntry, auth::Permission, auth::Role};
use fedifinance_federation::{
    Domain,
    actor::{self, ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT},
    document::{
        self, Attachment, InvoiceStatus, InvoiceSummary, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS,
        Route, StatusSummary,
    },
};
use fedifinance_infra::{
    InfraError,
    federation_documents::{
        DocumentSummary, NewDocument, NewFile, NewStatus, StoredDocument, StoredFile, StoredStatus,
    },
    notifications::NewNotification,
};
use ring::digest;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    Federation,
    deliveries::{Delivery, Outcome},
    enabled,
    inbox::{self, Sender},
    links::parse_domain,
    transport::{ActivityPubTransport, DocumentTransport},
};
use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    pagination::PageParams,
    storage::DataStore,
};

/// Entity type of a document in the audit log and in notifications; its id is the id of the document.
pub const ENTITY_TYPE: &str = "federation_document";
/// Largest request that sends an invoice: its attachments are base64 in the JSON body, up to 10 MiB each.
const SEND_BODY_LIMIT: usize = 32 * 1024 * 1024;
/// Longest text of a reason.
const OUTGOING: &str = "outgoing";
const INCOMING: &str = "incoming";

pub(super) fn store(state: &AppState) -> Result<&DataStore, ApiError> {
    state.data_store.as_deref().ok_or_else(|| {
        ApiError::unavailable("the file storage is not configured (FEDIFINANCE_S3_ENDPOINT)")
    })
}

/// A file to attach to an invoice, with its content.
#[derive(Debug)]
pub struct OutgoingAttachment {
    pub role: String,
    pub media_type: String,
    pub name: Option<String>,
    pub content: Vec<u8>,
}

/// A status report of the recipient.
#[derive(Debug, Clone)]
pub struct Report {
    pub status: InvoiceStatus,
    pub reason: Option<String>,
    pub payment_date: Option<String>,
    pub paid_amount: Option<String>,
    pub payment_reference: Option<String>,
}

impl Report {
    fn new(status: InvoiceStatus, reason: Option<String>) -> Self {
        Self {
            status,
            reason,
            payment_date: None,
            paid_amount: None,
            payment_reference: None,
        }
    }
}

/// Whether a `Create` carries an invoice or a status report (and so needs a linked partner).
pub(super) fn carries_document(body: &[u8]) -> bool {
    serde_json::from_slice::<Value>(body).is_ok_and(|activity| {
        matches!(
            activity.pointer("/object/type").and_then(Value::as_str),
            Some("Invoice" | "InvoiceStatus")
        )
    })
}

/// What a received `Create` carries, checked but not yet processed.
pub(super) enum Incoming {
    Invoice(Value, Box<InvoiceSummary>),
    Status(Box<StatusSummary>),
    /// A `Create` of something else; it is stored with the other activities and ignored.
    Other,
}

fn invalid(error: impl std::fmt::Display) -> ApiError {
    ApiError::bad_request(format!("invalid Create: {error}"))
}

/// Reads a `Create` of a linked partner: the object must be an `ff:Invoice` or `ff:InvoiceStatus` of the sender for
/// this instance. Nothing is stored or fetched before the document is valid.
pub(super) fn parse_create(
    federation: &Federation,
    sender: &Sender,
    body: &[u8],
) -> Result<Incoming, ApiError> {
    let activity: Value = serde_json::from_slice(body).map_err(|_| invalid("not JSON"))?;
    let Some(object) = activity.get("object").filter(|object| object.is_object()) else {
        return Ok(Incoming::Other);
    };
    let own_actor = federation.actor_url();
    let origin = sender.domain.origin(federation.scheme);
    let route = Route {
        sender_actor: &sender.actor_url,
        sender_origin: &origin,
        recipient_actor: &own_actor,
    };
    match object.get("type").and_then(Value::as_str) {
        Some("Invoice") => {
            let summary = document::parse_invoice(object, &route).map_err(invalid)?;
            Ok(Incoming::Invoice(object.clone(), Box::new(summary)))
        }
        Some("InvoiceStatus") => {
            let summary = document::parse_status(object, &route).map_err(invalid)?;
            Ok(Incoming::Status(Box::new(summary)))
        }
        _ => Ok(Incoming::Other),
    }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    digest::digest(&digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Why `bytes` is not the attachment that the invoice announced; `None` if it is.
fn mismatch(attachment: &Attachment, bytes: &[u8]) -> Option<&'static str> {
    if u64::try_from(bytes.len()).ok() != Some(attachment.size) {
        Some("the size does not match")
    } else if sha256_hex(bytes) != attachment.sha256 {
        Some("the SHA-256 checksum does not match")
    } else {
        None
    }
}

fn now() -> (OffsetDateTime, String) {
    let now = OffsetDateTime::now_utc();
    let text = now.format(&Rfc3339).unwrap_or_default();
    (now, text)
}

impl Federation {
    /// Sends an invoice to the linked partner `partner`: stores the attachments, builds the `ff:Invoice` from the
    /// `fields` (everything but what this instance sets itself: `id`, `type`, `attributedTo`, `to`, `published`,
    /// `attachment`), checks it as the partner will, and delivers it with `transport`. If the partner cannot be
    /// reached the invoice is `pending` and the queue tries again.
    pub async fn send_invoice(
        &self,
        store: &DataStore,
        transport: &dyn DocumentTransport,
        partner: &Domain,
        fields: Map<String, Value>,
        attachments: Vec<OutgoingAttachment>,
        by: &str,
    ) -> Result<StoredDocument, ApiError> {
        let link = self
            .links
            .get(partner.as_str())
            .await?
            .filter(|link| link.state == fedifinance_federation::handshake::State::Linked.as_str())
            .ok_or_else(|| ApiError::conflict("the partner is not linked"))?;
        if attachments.is_empty() || attachments.len() > MAX_ATTACHMENTS {
            return Err(field_error(
                "attachments",
                &format!("needs 1 to {MAX_ATTACHMENTS} entries"),
            ));
        }
        let id = Uuid::new_v4();
        let origin = self.origin();
        let object_id = format!("{origin}/invoices/{id}");
        let mut announced = Vec::with_capacity(attachments.len());
        for (position, attachment) in attachments.iter().enumerate() {
            let size = attachment.content.len();
            if size == 0 || u64::try_from(size).is_ok_and(|size| size > MAX_ATTACHMENT_BYTES) {
                return Err(field_error(
                    "attachments",
                    &format!("each attachment must have 1 to {MAX_ATTACHMENT_BYTES} bytes"),
                ));
            }
            let mut entry = json!({
                "type": "Document",
                "mediaType": attachment.media_type,
                "url": format!("{object_id}/attachments/{position}"),
                "role": attachment.role,
                "sha256": sha256_hex(&attachment.content),
                "size": size,
            });
            if let Some(name) = &attachment.name {
                entry["name"] = json!(name);
            }
            announced.push(entry);
        }
        let (_, published) = now();
        let mut object = fields;
        object.remove("@context");
        object.insert("id".to_owned(), json!(object_id));
        object.insert("type".to_owned(), json!("Invoice"));
        object.insert("attributedTo".to_owned(), json!(self.actor_url()));
        object.insert("to".to_owned(), json!([link.actor_url]));
        object.insert("published".to_owned(), json!(published));
        object.insert("attachment".to_owned(), Value::Array(announced));
        let object = Value::Object(object);
        let own_actor = self.actor_url();
        let summary = document::parse_invoice(
            &object,
            &Route {
                sender_actor: &own_actor,
                sender_origin: &origin,
                recipient_actor: &link.actor_url,
            },
        )
        .map_err(|error| field_error("invoice", &error.to_string()))?;

        let mut files = Vec::with_capacity(attachments.len());
        for (position, (attachment, announced)) in attachments
            .into_iter()
            .zip(&summary.attachments)
            .enumerate()
        {
            let key = format!("documents/{OUTGOING}/{id}/{position}");
            store
                .put(&key, &attachment.media_type, attachment.content)
                .await
                .map_err(|error| {
                    tracing::error!(%error, "documents: an attachment could not be stored");
                    ApiError::unavailable("the attachment could not be stored")
                })?;
            files.push(NewFile {
                role: announced.role.clone(),
                media_type: announced.media_type.clone(),
                name: announced.name.clone(),
                sha256: announced.sha256.clone(),
                size: i64::try_from(announced.size).unwrap_or(i64::MAX),
                storage_key: key,
            });
        }
        // Stored before it is delivered: the partner's `received` may arrive before the delivery returns.
        let stored = self
            .documents
            .insert(&NewDocument {
                id,
                direction: OUTGOING.to_owned(),
                partner_domain: partner.to_string(),
                partner_actor: link.actor_url.clone(),
                object_id,
                invoice_number: summary.invoice_number,
                issue_date: summary.issue_date,
                currency: summary.currency,
                gross_total: summary.gross_total,
                invoice: object.clone(),
                state: "pending".to_owned(),
                files,
            })
            .await?;
        if !stored {
            return Err(ApiError::internal("a document with this id exists already"));
        }
        let delivery = self
            .deliver_reliably(
                transport,
                Delivery::Invoice {
                    partner: partner.to_string(),
                    document: id,
                    object: object.clone(),
                },
            )
            .await?;
        self.audit
            .append(
                NewAuditEntry::new(by, "federation.invoice_sent")
                    .entity(ENTITY_TYPE, id.to_string())
                    .payload(json!({
                        "partner": partner.as_str(),
                        "transport": transport.name(),
                        "delivered": delivery == Outcome::Delivered,
                    })),
            )
            .await?;
        self.documents
            .get(id)
            .await?
            .ok_or_else(|| ApiError::internal("the document is gone"))
    }

    /// Processes a received `Create` (checked by [`parse_create`]) of the linked partner `sender`.
    pub(super) async fn receive_document(
        &self,
        store: Option<&DataStore>,
        transport: &dyn DocumentTransport,
        sender: &Sender,
        incoming: Incoming,
    ) -> Result<(), ApiError> {
        match incoming {
            Incoming::Invoice(object, summary) => {
                let store = store
                    .ok_or_else(|| ApiError::unavailable("the file storage is not configured"))?;
                self.receive_invoice(store, transport, sender, object, *summary)
                    .await
            }
            Incoming::Status(summary) => self.receive_status(sender, *summary).await,
            Incoming::Other => Ok(()),
        }
    }

    async fn receive_invoice(
        &self,
        store: &DataStore,
        transport: &dyn DocumentTransport,
        sender: &Sender,
        object: Value,
        summary: InvoiceSummary,
    ) -> Result<(), ApiError> {
        if self.documents.find(INCOMING, &summary.id).await?.is_some() {
            return Ok(());
        }
        let id = Uuid::new_v4();
        let mut contents = Vec::with_capacity(summary.attachments.len());
        let mut refusal = None;
        for (position, attachment) in summary.attachments.iter().enumerate() {
            let bytes = transport
                .fetch_attachment(&sender.domain, attachment, MAX_ATTACHMENT_BYTES)
                .await?;
            if let Some(reason) = mismatch(attachment, &bytes) {
                refusal = Some(format!("attachment {}: {reason}", position + 1));
                break;
            }
            contents.push(bytes);
        }
        let mut new = NewDocument {
            id,
            direction: INCOMING.to_owned(),
            partner_domain: sender.domain.to_string(),
            partner_actor: sender.actor_url.clone(),
            object_id: summary.id.clone(),
            invoice_number: summary.invoice_number.clone(),
            issue_date: summary.issue_date.clone(),
            currency: summary.currency.clone(),
            gross_total: summary.gross_total.clone(),
            invoice: object,
            state: "draft".to_owned(),
            files: Vec::new(),
        };
        if refusal.is_some() {
            "rejected".clone_into(&mut new.state);
        } else {
            for (position, (attachment, bytes)) in
                summary.attachments.iter().zip(contents).enumerate()
            {
                let key = format!("documents/{INCOMING}/{id}/{position}");
                store
                    .put(&key, &attachment.media_type, bytes)
                    .await
                    .map_err(|error| {
                        tracing::error!(%error, "documents: an attachment could not be stored");
                        ApiError::unavailable("the attachment could not be stored")
                    })?;
                new.files.push(NewFile {
                    role: attachment.role.clone(),
                    media_type: attachment.media_type.clone(),
                    name: attachment.name.clone(),
                    sha256: attachment.sha256.clone(),
                    size: i64::try_from(attachment.size).unwrap_or(i64::MAX),
                    storage_key: key,
                });
            }
        }
        if !self.documents.insert(&new).await? {
            return Ok(());
        }
        let stored = self
            .documents
            .get(id)
            .await?
            .ok_or_else(|| ApiError::internal("the document is gone"))?;
        let (kind, title, action) = if refusal.is_some() {
            (
                "federation.invoice_refused",
                format!(
                    "Invoice {} of {} was refused on arrival",
                    summary.invoice_number, sender.domain
                ),
                "federation.invoice_refused",
            )
        } else {
            (
                "federation.invoice_received",
                format!(
                    "Invoice {} of {} arrived as a draft",
                    summary.invoice_number, sender.domain
                ),
                "federation.invoice_received",
            )
        };
        self.audit
            .append(
                NewAuditEntry::new(&sender.actor_url, action)
                    .entity(ENTITY_TYPE, id.to_string())
                    .payload(json!({
                        "partner": sender.domain.as_str(),
                        "invoice": summary.id,
                        "attachments": summary.attachments.len(),
                        "reason": refusal,
                    })),
            )
            .await?;
        self.notify_document(kind, title, id).await?;
        let report = match refusal {
            Some(reason) => Report::new(InvoiceStatus::Rejected, Some(reason)),
            None => Report::new(InvoiceStatus::Received, None),
        };
        // The invoice is stored; if the partner cannot be told now, the queue tells it later.
        if let Err(error) = self.report_status(transport, &stored, report, true).await {
            tracing::warn!(?error, document = %id, "documents: the partner could not be told about the receipt");
        }
        Ok(())
    }

    /// A status report of the recipient of an invoice that this instance sent.
    async fn receive_status(
        &self,
        sender: &Sender,
        summary: StatusSummary,
    ) -> Result<(), ApiError> {
        let document = self
            .documents
            .find(OUTGOING, &summary.invoice)
            .await?
            .ok_or_else(|| ApiError::not_found("this instance sent no such invoice"))?;
        if document.partner_domain != sender.domain.as_str() {
            return Err(ApiError::forbidden(
                "only the recipient of an invoice reports its status",
            ));
        }
        let outcome = self
            .documents
            .record_status(
                document.id,
                &NewStatus {
                    status_id: summary.id.clone(),
                    direction: "received".to_owned(),
                    status: summary.status.as_str().to_owned(),
                    reason: summary.reason.clone(),
                    payment_date: summary.payment_date.clone(),
                    paid_amount: summary.paid_amount.clone(),
                    payment_reference: summary.payment_reference.clone(),
                    published: summary.published,
                    delivered: true,
                },
            )
            .await?;
        if !outcome.stored {
            return Ok(());
        }
        self.audit
            .append(
                NewAuditEntry::new(&sender.actor_url, "federation.invoice_status_received")
                    .entity(ENTITY_TYPE, document.id.to_string())
                    .payload(json!({
                        "status": summary.status.as_str(),
                        "current": outcome.current,
                        "status_id": summary.id,
                    })),
            )
            .await?;
        self.notify_document(
            "federation.invoice_status",
            format!(
                "{} reports invoice {} as {}",
                sender.domain,
                document.invoice_number,
                summary.status.as_str()
            ),
            document.id,
        )
        .await?;
        Ok(())
    }

    /// Reports `report` for the incoming `document` to the partner that sent it. With `record_first` the report is
    /// stored before it is delivered (and kept, marked as not delivered, until the queue has delivered it);
    /// otherwise it is stored only after the partner got it, so that a failure leaves no trace and the user can try
    /// again.
    pub async fn report_status(
        &self,
        transport: &dyn DocumentTransport,
        document: &StoredDocument,
        report: Report,
        record_first: bool,
    ) -> Result<(), ApiError> {
        let partner = Domain::parse(&document.partner_domain).map_err(ApiError::internal)?;
        let (_, published) = now();
        let status_id = format!("{}/invoice-status/{}", self.origin(), Uuid::new_v4());
        let mut object = json!({
            "id": status_id,
            "type": "InvoiceStatus",
            "attributedTo": self.actor_url(),
            "to": [document.partner_actor],
            "published": published,
            "invoice": document.object_id,
            "invoiceNumber": document.invoice_number,
            "status": report.status.as_str(),
        });
        for (name, value) in [
            ("reason", &report.reason),
            ("paymentDate", &report.payment_date),
            ("paidAmount", &report.paid_amount),
            ("paymentReference", &report.payment_reference),
        ] {
            if let Some(value) = value {
                object[name] = json!(value);
            }
        }
        let origin = self.origin();
        let own_actor = self.actor_url();
        let checked = document::parse_status(
            &object,
            &Route {
                sender_actor: &own_actor,
                sender_origin: &origin,
                recipient_actor: &document.partner_actor,
            },
        )
        .map_err(|error| field_error("status", &error.to_string()))?;
        let record = NewStatus {
            status_id: status_id.clone(),
            direction: "sent".to_owned(),
            status: report.status.as_str().to_owned(),
            reason: report.reason,
            payment_date: report.payment_date,
            paid_amount: report.paid_amount,
            payment_reference: report.payment_reference,
            published: checked.published,
            delivered: !record_first,
        };
        if record_first {
            self.documents.record_status(document.id, &record).await?;
        }
        if record_first {
            self.deliver_reliably(
                transport,
                Delivery::InvoiceStatus {
                    partner: partner.to_string(),
                    document: document.id,
                    status_id: status_id.clone(),
                    object,
                },
            )
            .await?;
        } else {
            transport.send_status(&partner, &object).await?;
            self.documents.record_status(document.id, &record).await?;
        }
        self.audit
            .append(
                NewAuditEntry::new(&own_actor, "federation.invoice_status_sent")
                    .entity(ENTITY_TYPE, document.id.to_string())
                    .payload(json!({"status": record.status, "status_id": status_id})),
            )
            .await?;
        Ok(())
    }

    async fn notify_document(
        &self,
        kind: &str,
        title: String,
        document: Uuid,
    ) -> Result<(), InfraError> {
        self.notifications
            .create(
                &NewNotification::new(kind, title)
                    .entity(ENTITY_TYPE, document.to_string())
                    .for_role(Role::Owner.as_str()),
            )
            .await?;
        Ok(())
    }
}

pub(super) fn field_error(field: &str, message: &str) -> ApiError {
    ApiError::validation(vec![FieldError::new(field, message)])
}

/// What a partner may fetch of an outgoing invoice: the invoice and its attachments, only the addressee.
async fn addressee_document(
    federation: &Federation,
    headers: &HeaderMap,
    uri: &Uri,
    id: &str,
) -> Result<StoredDocument, ApiError> {
    if !headers.contains_key("signature-input") {
        return Err(ApiError::invalid_signature(
            "the request must be signed by the addressee of the invoice",
        ));
    }
    let sender = inbox::authenticate(
        federation,
        headers,
        "GET",
        uri,
        &[],
        OffsetDateTime::now_utc().unix_timestamp(),
    )
    .await
    .inspect_err(|error| tracing::warn!(?error, "documents: signed request rejected"))?;
    let not_found = || ApiError::not_found("there is no such invoice for this partner");
    let id: Uuid = id.parse().map_err(|_| not_found())?;
    let document = federation.documents.get(id).await?.ok_or_else(not_found)?;
    if document.direction != OUTGOING
        || document.partner_domain != sender.domain.as_str()
        || !federation.is_linked(&sender.domain).await?
    {
        return Err(not_found());
    }
    Ok(document)
}

/// The `ff:Invoice` with this id, for the partner it was addressed to (a request signed by that partner). Everybody
/// else gets `401` or `404`: invoices are not public.
#[utoipa::path(
    get,
    path = "/invoices/{id}",
    tag = "federation",
    params(("id" = Uuid, Path, description = "Id of the invoice")),
    responses(
        (status = 200, description = "The invoice", content_type = "application/activity+json"),
        (status = 401, description = "The request is not signed, or the signature is not valid",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such invoice for the signing instance, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn invoice_object(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let federation = enabled(&state)?;
    let document = addressee_document(federation, &headers, &uri, &id).await?;
    let mut object = document.invoice;
    object["@context"] = json!([ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT]);
    let body = serde_json::to_vec(&object).map_err(ApiError::internal)?;
    Ok(response(actor::MEDIA_TYPE, body))
}

/// An attachment of an invoice (PDF, XML), for the partner the invoice was addressed to.
#[utoipa::path(
    get,
    path = "/invoices/{id}/attachments/{position}",
    tag = "federation",
    params(
        ("id" = Uuid, Path, description = "Id of the invoice"),
        ("position" = u32, Path, description = "Position of the attachment, starting at 0"),
    ),
    responses(
        (status = 200, description = "The content of the attachment, with its media type"),
        (status = 401, description = "The request is not signed, or the signature is not valid",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such attachment for the signing instance, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage is not available",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn invoice_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((id, position)): Path<(String, i32)>,
) -> Result<Response, ApiError> {
    let federation = enabled(&state)?;
    let document = addressee_document(federation, &headers, &uri, &id).await?;
    let file = federation
        .documents
        .file(document.id, position)
        .await?
        .ok_or_else(|| ApiError::not_found("the invoice has no such attachment"))?;
    file_response(store(&state)?, &file).await
}

fn response(content_type: &'static str, body: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(body));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

pub(super) async fn file_response(
    store: &DataStore,
    file: &StoredFile,
) -> Result<Response, ApiError> {
    let object = store
        .get(&file.storage_key, MAX_ATTACHMENT_BYTES)
        .await
        .map_err(|error| {
            tracing::error!(%error, key = %file.storage_key, "documents: an attachment could not be read");
            ApiError::unavailable("the attachment could not be read")
        })?
        .ok_or_else(|| {
            tracing::error!(key = %file.storage_key, "documents: an attachment is missing in the storage");
            ApiError::internal("the attachment is missing in the storage")
        })?;
    let mut response = Response::new(Body::from(object.bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&file.media_type)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox"),
    );
    Ok(response)
}

/// Routes for the partners (outside of `/api/v1`, signed requests).
pub(super) fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/invoices/{id}", get(invoice_object))
        .route(
            "/invoices/{id}/attachments/{position}",
            get(invoice_attachment),
        )
}

/// Routes of the users.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/federation/documents",
            get(list_documents)
                .post(create_document)
                .layer(DefaultBodyLimit::max(SEND_BODY_LIMIT)),
        )
        .route("/federation/documents/{id}", get(get_document))
        .route(
            "/federation/documents/{id}/files/{position}",
            get(download_file),
        )
        .route("/federation/documents/{id}/status", post(report_document))
}

/// An attachment of an invoice to send.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewAttachment {
    /// `pdf` (exactly the legally binding invoice), `xml` (e-invoice data) or `other`; at least one `pdf`.
    #[schema(example = "pdf")]
    pub role: String,
    #[schema(example = "application/pdf")]
    pub media_type: String,
    /// File name, for the recipient.
    pub name: Option<String>,
    /// The content, base64 (standard alphabet), 1 byte to 10 MiB.
    pub content_base64: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendInvoice {
    /// Domain of the linked partner.
    #[schema(example = "f2.com")]
    pub partner_domain: String,
    /// The `ff:Invoice` without what this instance sets: `id`, `type`, `attributedTo`, `to`, `published` and
    /// `attachment` (see `docs/vocabulary.md`, `docs/ns/v1/schema/invoice.schema.json`).
    #[schema(value_type = Object)]
    pub invoice: Map<String, Value>,
    /// 1 to 10 attachments, at least one `pdf`.
    pub attachments: Vec<NewAttachment>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentItem {
    pub id: Uuid,
    /// `outgoing` (sent by this instance) or `incoming` (received).
    pub direction: String,
    pub partner_domain: String,
    /// The `id` of the `ff:Invoice` object.
    pub object_id: String,
    pub invoice_number: String,
    /// `YYYY-MM-DD`
    pub issue_date: String,
    pub currency: String,
    /// Decimal string.
    pub gross_total: String,
    /// outgoing: `pending`, `delivered`, `failed`; incoming: `draft`, `rejected`.
    pub state: String,
    /// The latest status of the recipient: `received`, `in_process`, `under_query`, `conditionally_accepted`,
    /// `accepted`, `rejected`, `paid`.
    pub status: Option<String>,
    pub status_reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

impl From<DocumentSummary> for DocumentItem {
    fn from(document: DocumentSummary) -> Self {
        Self {
            id: document.id,
            direction: document.direction,
            partner_domain: document.partner_domain,
            object_id: document.object_id,
            invoice_number: document.invoice_number,
            issue_date: document.issue_date,
            currency: document.currency,
            gross_total: document.gross_total,
            state: document.state,
            status: document.status,
            status_reason: document.status_reason,
            created_at: document.created_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentPage {
    pub items: Vec<DocumentItem>,
    pub page: u32,
    pub per_page: u32,
    pub total: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentFile {
    /// Position, starting at 0; part of the download path.
    pub position: i32,
    pub role: String,
    pub media_type: String,
    pub name: Option<String>,
    /// SHA-256 of the content, lower-case hex.
    pub sha256: String,
    pub size: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentStatus {
    /// The `id` of the `ff:InvoiceStatus` object.
    pub id: String,
    /// `sent` (by this instance) or `received`.
    pub direction: String,
    pub status: String,
    pub reason: Option<String>,
    pub payment_date: Option<String>,
    pub paid_amount: Option<String>,
    pub payment_reference: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub published: OffsetDateTime,
    /// Whether a `sent` report reached the partner.
    pub delivered: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentDetail {
    #[serde(flatten)]
    pub document: DocumentItem,
    /// Why an outgoing delivery failed.
    pub delivery_error: Option<String>,
    /// The `ff:Invoice` as sent or received.
    #[schema(value_type = Object)]
    pub invoice: Value,
    pub files: Vec<DocumentFile>,
    pub statuses: Vec<DocumentStatus>,
}

async fn detail(
    federation: &Federation,
    document: StoredDocument,
) -> Result<DocumentDetail, ApiError> {
    let files = federation.documents.files(document.id).await?;
    let statuses = federation.documents.statuses(document.id).await?;
    let item = DocumentItem {
        id: document.id,
        direction: document.direction,
        partner_domain: document.partner_domain,
        object_id: document.object_id,
        invoice_number: document.invoice_number,
        issue_date: document.issue_date,
        currency: document.currency,
        gross_total: document.gross_total,
        state: document.state,
        status: document.status,
        status_reason: document.status_reason,
        created_at: document.created_at,
    };
    Ok(DocumentDetail {
        document: item,
        delivery_error: document.delivery_error,
        invoice: document.invoice,
        files: files
            .into_iter()
            .map(|file: StoredFile| DocumentFile {
                position: file.position,
                role: file.role,
                media_type: file.media_type,
                name: file.name,
                sha256: file.sha256,
                size: file.size,
            })
            .collect(),
        statuses: statuses
            .into_iter()
            .map(|status: StoredStatus| DocumentStatus {
                id: status.status_id,
                direction: status.direction,
                status: status.status,
                reason: status.reason,
                payment_date: status.payment_date,
                paid_amount: status.paid_amount,
                payment_reference: status.payment_reference,
                published: status.published,
                delivered: status.delivered,
            })
            .collect(),
    })
}

/// Sends an invoice to a linked partner. The partner receives it as a draft and reports back with status reports.
/// If the partner cannot be reached, the invoice is stored all the same (`202`, state `pending`) and delivered later;
/// the queue tries again, and the state is `failed` only once it has given up (`federation.deliveries`).
#[utoipa::path(
    post,
    path = "/api/v1/federation/documents",
    tag = "federation",
    security(("bearer" = [])),
    request_body = SendInvoice,
    responses(
        (status = 201, description = "The invoice was delivered", body = DocumentDetail),
        (status = 202, description = "The partner could not be reached; the invoice is stored (state `pending`) and delivered later", body = DocumentDetail),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.release is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The partner is not linked",
            body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The request is larger than 32 MiB",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The invoice or an attachment is invalid",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage is not configured or not available",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn create_document(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<SendInvoice>,
) -> Result<(StatusCode, Json<DocumentDetail>), ApiError> {
    identity.require(Permission::DocumentsRelease)?;
    let federation = enabled(&state)?;
    let store = store(&state)?;
    let partner = parse_domain(&request.partner_domain)?;
    let mut attachments = Vec::with_capacity(request.attachments.len());
    for (position, attachment) in request.attachments.into_iter().enumerate() {
        let content = STANDARD
            .decode(attachment.content_base64.trim())
            .map_err(|_| {
                field_error(
                    &format!("attachments[{position}].content_base64"),
                    "is not base64",
                )
            })?;
        attachments.push(OutgoingAttachment {
            role: attachment.role,
            media_type: attachment.media_type,
            name: attachment.name,
            content,
        });
    }
    let transport = ActivityPubTransport::new(federation);
    let document = federation
        .send_invoice(
            store,
            &transport,
            &partner,
            request.invoice,
            attachments,
            &identity.actor(),
        )
        .await?;
    let status = if document.state == "delivered" {
        StatusCode::CREATED
    } else {
        StatusCode::ACCEPTED
    };
    Ok((status, Json(detail(federation, document).await?)))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Only `outgoing` or only `incoming` documents.
    pub direction: Option<String>,
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
}

/// The documents exchanged with partners, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/federation/documents",
    tag = "federation",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of documents", body = DocumentPage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_documents(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<DocumentPage>, ApiError> {
    identity.require(Permission::DocumentsRead)?;
    let federation = enabled(&state)?;
    let direction = match params.direction.as_deref() {
        None => None,
        Some(direction @ (OUTGOING | INCOMING)) => Some(direction),
        Some(_) => {
            return Err(field_error("direction", "must be `outgoing` or `incoming`"));
        }
    };
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let (items, total) = federation
        .documents
        .list(direction, page.limit(), page.offset())
        .await?;
    Ok(Json(DocumentPage {
        items: items.into_iter().map(DocumentItem::from).collect(),
        page: page.page,
        per_page: page.per_page,
        total: u64::try_from(total).unwrap_or(0),
    }))
}

async fn find(federation: &Federation, id: &str) -> Result<StoredDocument, ApiError> {
    let not_found = || ApiError::not_found("there is no such document");
    let id: Uuid = id.parse().map_err(|_| not_found())?;
    federation.documents.get(id).await?.ok_or_else(not_found)
}

/// One document with its invoice, attachments and status reports.
#[utoipa::path(
    get,
    path = "/api/v1/federation/documents/{id}",
    tag = "federation",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Id of the document")),
    responses(
        (status = 200, description = "The document", body = DocumentDetail),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such document, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_document(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<DocumentDetail>, ApiError> {
    identity.require(Permission::DocumentsRead)?;
    let federation = enabled(&state)?;
    let document = find(federation, &id).await?;
    Ok(Json(detail(federation, document).await?))
}

/// Downloads an attachment of a document.
#[utoipa::path(
    get,
    path = "/api/v1/federation/documents/{id}/files/{position}",
    tag = "federation",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Id of the document"),
        ("position" = u32, Path, description = "Position of the attachment, starting at 0"),
    ),
    responses(
        (status = 200, description = "The content of the attachment, with its media type"),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such attachment, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage is not available",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn download_file(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path((id, position)): Path<(String, i32)>,
) -> Result<Response, ApiError> {
    identity.require(Permission::DocumentsRead)?;
    let federation = enabled(&state)?;
    let document = find(federation, &id).await?;
    let file = federation
        .documents
        .file(document.id, position)
        .await?
        .ok_or_else(|| ApiError::not_found("the document has no such attachment"))?;
    file_response(store(&state)?, &file).await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReportStatus {
    /// `in_process`, `under_query`, `conditionally_accepted`, `accepted`, `rejected` or `paid`. `received` is
    /// reported automatically when an invoice arrives.
    #[schema(example = "accepted")]
    pub status: String,
    /// Required for `rejected`, `under_query` and `conditionally_accepted`.
    pub reason: Option<String>,
    /// Required for `paid`: `YYYY-MM-DD`.
    pub payment_date: Option<String>,
    /// Decimal string.
    pub paid_amount: Option<String>,
    pub payment_reference: Option<String>,
}

/// Reports the status of a received invoice to the partner that sent it. The first report is made automatically
/// (`received`); after that every status but `received` may follow until the invoice is `rejected` or `paid`. The
/// report is stored only after the partner got it (`502` otherwise, nothing changes).
#[utoipa::path(
    post,
    path = "/api/v1/federation/documents/{id}/status",
    tag = "federation",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Id of the received document")),
    request_body = ReportStatus,
    responses(
        (status = 200, description = "The report was delivered; the document with its new status", body = DocumentDetail),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such document, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The document was not received, the partner is not linked, or the status cannot follow the current one",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The status is unknown or lacks its reason or payment date",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The partner is not reachable or refused the report",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn report_document(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
    ApiJson(request): ApiJson<ReportStatus>,
) -> Result<Json<DocumentDetail>, ApiError> {
    identity.require(Permission::DocumentsWrite)?;
    let federation = enabled(&state)?;
    let document = find(federation, &id).await?;
    if document.direction != INCOMING {
        return Err(ApiError::conflict(
            "only the recipient of an invoice reports its status",
        ));
    }
    let status = InvoiceStatus::parse(&request.status)
        .filter(|status| *status != InvoiceStatus::Received)
        .ok_or_else(|| {
            field_error(
                "status",
                "must be one of in_process, under_query, conditionally_accepted, accepted, rejected, paid",
            )
        })?;
    let current = document.status.as_deref().and_then(InvoiceStatus::parse);
    if !status.may_follow(current) {
        return Err(ApiError::conflict(format!(
            "the status `{}` cannot follow `{}`",
            status.as_str(),
            current.map_or("(nothing)", InvoiceStatus::as_str),
        )));
    }
    let partner = Domain::parse(&document.partner_domain).map_err(ApiError::internal)?;
    if !federation.is_linked(&partner).await? {
        return Err(ApiError::conflict("the partner is not linked"));
    }
    let transport = ActivityPubTransport::new(federation);
    federation
        .report_status(
            &transport,
            &document,
            Report {
                status,
                reason: request.reason,
                payment_date: request.payment_date,
                paid_amount: request.paid_amount,
                payment_reference: request.payment_reference,
            },
            false,
        )
        .await?;
    let document = find(federation, &id).await?;
    Ok(Json(detail(federation, document).await?))
}
