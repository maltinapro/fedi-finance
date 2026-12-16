//! Transport of documents between businesses (E05-08): [`DocumentTransport`] is the interface through which invoices
//! and status reports travel, [`ActivityPubTransport`] its implementation for the federation.
//!
//! The document service ([`super::documents`]) works against the trait only, so that another channel (Peppol,
//! E18-02) can be added without touching it, and so that tests can replace the network. A transport delivers
//! documents to a partner and gets the attachments of a received invoice; what it does not know is what the documents
//! mean.

use fedifinance_federation::{Domain, document::Attachment, domain::is_on_origin};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{DeliveryError, Federation};
use crate::auth::jwks::BoxFuture;

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// The partner could not be found or reached.
    #[error("the partner is not reachable: {0}")]
    Unreachable(String),
    /// The partner was reached and refused the request.
    #[error("the partner refused the request: {0}")]
    Rejected(String),
    /// The request cannot be made on this channel (e.g. a URL that does not belong to the partner).
    #[error("{0}")]
    Invalid(String),
}

impl From<TransportError> for crate::error::ApiError {
    fn from(error: TransportError) -> Self {
        tracing::warn!(%error, "document transport failed");
        crate::error::ApiError::bad_gateway(match error {
            TransportError::Unreachable(_) => "the partner is not reachable",
            TransportError::Rejected(_) => "the partner refused the document",
            TransportError::Invalid(_) => "the document cannot be delivered to the partner",
        })
    }
}

/// A channel for documents to and from business partners.
pub trait DocumentTransport: Send + Sync {
    /// Name of the channel, for logs.
    fn name(&self) -> &'static str;

    /// Delivers an `ff:Invoice` (as a JSON object) to the partner. The attachments are not part of the delivery:
    /// the partner fetches them with [`fetch_attachment`](Self::fetch_attachment).
    fn send_invoice<'a>(
        &'a self,
        partner: &'a Domain,
        invoice: &'a Value,
    ) -> BoxFuture<'a, Result<(), TransportError>>;

    /// Delivers an `ff:InvoiceStatus` to the partner.
    fn send_status<'a>(
        &'a self,
        partner: &'a Domain,
        status: &'a Value,
    ) -> BoxFuture<'a, Result<(), TransportError>>;

    /// Fetches the content of an attachment announced in an invoice of the partner, at most `limit` bytes.
    fn fetch_attachment<'a>(
        &'a self,
        partner: &'a Domain,
        attachment: &'a Attachment,
        limit: u64,
    ) -> BoxFuture<'a, Result<Vec<u8>, TransportError>>;
}

/// The federation as a transport: documents go in a signed `Create` activity to the inbox of the partner, and
/// attachments are fetched with a signed `GET` from the origin of the partner, which serves them only to the
/// addressee of the invoice.
pub struct ActivityPubTransport<'a> {
    federation: &'a Federation,
}

impl<'a> ActivityPubTransport<'a> {
    pub fn new(federation: &'a Federation) -> Self {
        Self { federation }
    }

    async fn create(&self, partner: &Domain, object: &Value) -> Result<(), TransportError> {
        let instance = self
            .federation
            .discovery
            .resolve(partner.as_str())
            .await
            .map_err(|error| TransportError::Unreachable(error.to_string()))?;
        let inbox = instance
            .actor
            .inbox
            .clone()
            .ok_or_else(|| TransportError::Invalid("the partner has no inbox".to_owned()))?;
        let activity = json!({
            "@context": [
                fedifinance_federation::actor::ACTIVITYSTREAMS_CONTEXT,
                fedifinance_federation::actor::FEDIFINANCE_CONTEXT,
            ],
            "id": self.federation.new_activity_id(),
            "type": "Create",
            "actor": self.federation.actor_url(),
            "to": [instance.actor.id],
            "published": OffsetDateTime::now_utc().format(&Rfc3339).unwrap_or_default(),
            "object": object,
        });
        self.federation
            .deliver(&inbox, activity.to_string().as_bytes())
            .await
            .map_err(delivery_error)
    }
}

fn delivery_error(error: DeliveryError) -> TransportError {
    match error {
        DeliveryError::Rejected(status) => {
            TransportError::Rejected(format!("the inbox answered with status {status}"))
        }
        DeliveryError::InvalidTarget(reason) => TransportError::Invalid(reason),
        other => TransportError::Unreachable(other.to_string()),
    }
}

impl DocumentTransport for ActivityPubTransport<'_> {
    fn name(&self) -> &'static str {
        "activitypub"
    }

    fn send_invoice<'a>(
        &'a self,
        partner: &'a Domain,
        invoice: &'a Value,
    ) -> BoxFuture<'a, Result<(), TransportError>> {
        Box::pin(self.create(partner, invoice))
    }

    fn send_status<'a>(
        &'a self,
        partner: &'a Domain,
        status: &'a Value,
    ) -> BoxFuture<'a, Result<(), TransportError>> {
        Box::pin(self.create(partner, status))
    }

    fn fetch_attachment<'a>(
        &'a self,
        partner: &'a Domain,
        attachment: &'a Attachment,
        limit: u64,
    ) -> BoxFuture<'a, Result<Vec<u8>, TransportError>> {
        Box::pin(async move {
            // The URL was checked when the invoice was read; once more here, as this is what makes the request
            // go to the partner and nowhere else.
            if !is_on_origin(&attachment.url, &partner.origin(self.federation.scheme)) {
                return Err(TransportError::Invalid(format!(
                    "the attachment `{}` is not on the origin of the partner",
                    attachment.url
                )));
            }
            self.federation
                .get_signed(&attachment.url, limit)
                .await
                .map_err(delivery_error)
        })
    }
}
