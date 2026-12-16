//! Documents exchanged with linked partners (E05-08): invoices sent and received, their attachments (metadata, the
//! content is in S3) and the status reports. A received invoice is stored as `draft`; the recipient decides what
//! happens next. Rows stay when a link ends: they are business records.

use serde_json::Value;
use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::InfraError;

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct StoredDocument {
    pub id: Uuid,
    pub direction: String,
    pub partner_domain: String,
    pub partner_actor: String,
    pub object_id: String,
    pub invoice_number: String,
    pub issue_date: String,
    pub currency: String,
    pub gross_total: String,
    pub invoice: Value,
    pub state: String,
    pub delivery_error: Option<String>,
    pub status: Option<String>,
    pub status_reason: Option<String>,
    pub status_published: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A document without the invoice object (for lists).
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct DocumentSummary {
    pub id: Uuid,
    pub direction: String,
    pub partner_domain: String,
    pub object_id: String,
    pub invoice_number: String,
    pub issue_date: String,
    pub currency: String,
    pub gross_total: String,
    pub state: String,
    pub status: Option<String>,
    pub status_reason: Option<String>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct StoredFile {
    pub position: i32,
    pub role: String,
    pub media_type: String,
    pub name: Option<String>,
    pub sha256: String,
    pub size: i64,
    pub storage_key: String,
}

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct StoredStatus {
    pub status_id: String,
    pub direction: String,
    pub status: String,
    pub reason: Option<String>,
    pub payment_date: Option<String>,
    pub paid_amount: Option<String>,
    pub payment_reference: Option<String>,
    pub published: OffsetDateTime,
    pub delivered: bool,
    pub recorded_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct NewDocument {
    pub id: Uuid,
    pub direction: String,
    pub partner_domain: String,
    pub partner_actor: String,
    pub object_id: String,
    pub invoice_number: String,
    pub issue_date: String,
    pub currency: String,
    pub gross_total: String,
    pub invoice: Value,
    pub state: String,
    pub files: Vec<NewFile>,
}

#[derive(Debug, Clone)]
pub struct NewFile {
    pub role: String,
    pub media_type: String,
    pub name: Option<String>,
    pub sha256: String,
    pub size: i64,
    pub storage_key: String,
}

#[derive(Debug, Clone)]
pub struct NewStatus {
    pub status_id: String,
    pub direction: String,
    pub status: String,
    pub reason: Option<String>,
    pub payment_date: Option<String>,
    pub paid_amount: Option<String>,
    pub payment_reference: Option<String>,
    pub published: OffsetDateTime,
    pub delivered: bool,
}

/// What [`FederationDocuments::record_status`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusOutcome {
    /// The report was new (not stored before).
    pub stored: bool,
    /// The report is now the current status of the document: it is newer than the one before and that was not final.
    pub current: bool,
}

/// `SELECT` of all columns of a document; SQLx takes literal text only.
macro_rules! select_document {
    ($tail:literal) => {
        concat!(
            "SELECT id, direction, partner_domain, partner_actor, object_id, invoice_number, issue_date, currency, \
             gross_total, invoice, state, delivery_error, status, status_reason, status_published, created_at, \
             updated_at FROM federation_documents ",
            $tail
        )
    };
}

#[derive(Debug, Clone)]
pub struct FederationDocuments {
    pool: PgPool,
}

impl FederationDocuments {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Stores a document with its files. Returns `false` if a document with this `object_id` exists in this
    /// direction already (a delivery that arrives twice), and then stores nothing.
    pub async fn insert(&self, document: &NewDocument) -> Result<bool, InfraError> {
        let mut tx = self.pool.begin().await?;
        let inserted = sqlx::query(
            "INSERT INTO federation_documents (id, direction, partner_domain, partner_actor, object_id, \
                 invoice_number, issue_date, currency, gross_total, invoice, state) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
             ON CONFLICT (direction, object_id) DO NOTHING",
        )
        .bind(document.id)
        .bind(&document.direction)
        .bind(&document.partner_domain)
        .bind(&document.partner_actor)
        .bind(&document.object_id)
        .bind(&document.invoice_number)
        .bind(&document.issue_date)
        .bind(&document.currency)
        .bind(&document.gross_total)
        .bind(&document.invoice)
        .bind(&document.state)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if !inserted {
            return Ok(false);
        }
        for (position, file) in document.files.iter().enumerate() {
            sqlx::query(
                "INSERT INTO federation_document_files \
                     (document_id, position, role, media_type, name, sha256, size, storage_key) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(document.id)
            .bind(i32::try_from(position).unwrap_or(i32::MAX))
            .bind(&file.role)
            .bind(&file.media_type)
            .bind(&file.name)
            .bind(&file.sha256)
            .bind(file.size)
            .bind(&file.storage_key)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<StoredDocument>, InfraError> {
        Ok(sqlx::query_as(select_document!("WHERE id = $1"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// The document with this `object_id` in this direction.
    pub async fn find(
        &self,
        direction: &str,
        object_id: &str,
    ) -> Result<Option<StoredDocument>, InfraError> {
        Ok(
            sqlx::query_as(select_document!("WHERE direction = $1 AND object_id = $2"))
                .bind(direction)
                .bind(object_id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Newest first. Returns one page and the total number.
    pub async fn list(
        &self,
        direction: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<DocumentSummary>, i64), InfraError> {
        let items = sqlx::query_as(
            "SELECT id, direction, partner_domain, object_id, invoice_number, issue_date, currency, gross_total, \
                 state, status, status_reason, created_at \
             FROM federation_documents WHERE $1::text IS NULL OR direction = $1 \
             ORDER BY created_at DESC, id LIMIT $2 OFFSET $3",
        )
        .bind(direction)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total = sqlx::query_scalar(
            "SELECT count(*) FROM federation_documents WHERE $1::text IS NULL OR direction = $1",
        )
        .bind(direction)
        .fetch_one(&self.pool)
        .await?;
        Ok((items, total))
    }

    pub async fn files(&self, id: Uuid) -> Result<Vec<StoredFile>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT position, role, media_type, name, sha256, size, storage_key \
             FROM federation_document_files WHERE document_id = $1 ORDER BY position",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn file(&self, id: Uuid, position: i32) -> Result<Option<StoredFile>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT position, role, media_type, name, sha256, size, storage_key \
             FROM federation_document_files WHERE document_id = $1 AND position = $2",
        )
        .bind(id)
        .bind(position)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Records how the delivery of an outgoing invoice stands: `delivered`, `pending` (an attempt failed, another
    /// follows) or `failed` (given up), the last two with the reason. A delivered invoice stays delivered.
    pub async fn set_delivery(
        &self,
        id: Uuid,
        state: &str,
        error: Option<&str>,
    ) -> Result<(), InfraError> {
        sqlx::query(
            "UPDATE federation_documents SET state = $2, delivery_error = $3, updated_at = clock_timestamp() \
             WHERE id = $1 AND direction = 'outgoing' AND (state <> 'delivered' OR $2 = 'delivered')",
        )
        .bind(id)
        .bind(state)
        .bind(error)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Stores a status report (once per `status_id`) and makes it the current status of the document if it is newer
    /// than the current one and that is not final (`rejected`, `paid`). Older reports that arrive late are kept in
    /// the history but change nothing.
    pub async fn record_status(
        &self,
        id: Uuid,
        status: &NewStatus,
    ) -> Result<StatusOutcome, InfraError> {
        let mut tx = self.pool.begin().await?;
        let document: Option<(Option<String>, Option<OffsetDateTime>)> = sqlx::query_as(
            "SELECT status, status_published FROM federation_documents WHERE id = $1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((current, current_published)) = document else {
            return Ok(StatusOutcome {
                stored: false,
                current: false,
            });
        };
        let stored = sqlx::query(
            "INSERT INTO federation_document_statuses (status_id, document_id, direction, status, reason, \
                 payment_date, paid_amount, payment_reference, published, delivered) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) ON CONFLICT (status_id) DO NOTHING",
        )
        .bind(&status.status_id)
        .bind(id)
        .bind(&status.direction)
        .bind(&status.status)
        .bind(&status.reason)
        .bind(&status.payment_date)
        .bind(&status.paid_amount)
        .bind(&status.payment_reference)
        .bind(status.published)
        .bind(status.delivered)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        let ended = matches!(current.as_deref(), Some("rejected" | "paid"));
        let newer = current_published.is_none_or(|published| published < status.published);
        let current = stored && !ended && newer;
        if current {
            sqlx::query(
                "UPDATE federation_documents SET status = $2, status_reason = $3, status_published = $4, \
                     updated_at = clock_timestamp() WHERE id = $1",
            )
            .bind(id)
            .bind(&status.status)
            .bind(&status.reason)
            .bind(status.published)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(StatusOutcome { stored, current })
    }

    /// Number of outgoing invoices that were delivered to a partner, created at or after `since` (all if `None`).
    pub async fn count_delivered(&self, since: Option<OffsetDateTime>) -> Result<i64, InfraError> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM federation_documents WHERE direction = 'outgoing' AND state = 'delivered' \
                 AND ($1::timestamptz IS NULL OR created_at >= $1)",
        )
        .bind(since)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Marks a `sent` report as delivered.
    pub async fn mark_status_delivered(&self, status_id: &str) -> Result<(), InfraError> {
        sqlx::query(
            "UPDATE federation_document_statuses SET delivered = true WHERE status_id = $1",
        )
        .bind(status_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The reports of a document, oldest first.
    pub async fn statuses(&self, id: Uuid) -> Result<Vec<StoredStatus>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT status_id, direction, status, reason, payment_date, paid_amount, payment_reference, \
                 published, delivered, recorded_at \
             FROM federation_document_statuses WHERE document_id = $1 ORDER BY published, recorded_at",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }
}
