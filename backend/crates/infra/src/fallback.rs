//! Fallback for partners without FediFinance (E05-11): invoices that are made available to the recipient as a
//! download link sent by e-mail, their files (metadata, the content is in S3) and the setting of the tenant for the
//! hint "receive invoices directly with FediFinance". Rows stay: they are business records.

use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::InfraError;

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct StoredFallback {
    pub id: Uuid,
    pub recipient_email: String,
    pub recipient_name: Option<String>,
    pub invoice_number: String,
    pub issue_date: String,
    pub currency: String,
    pub gross_total: String,
    pub language: String,
    pub invite_hint: bool,
    pub expires_at: OffsetDateTime,
    pub state: String,
    pub send_error: Option<String>,
    pub sent_at: Option<OffsetDateTime>,
    pub first_downloaded_at: Option<OffsetDateTime>,
    pub created_by: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct StoredFallbackFile {
    pub position: i32,
    pub role: String,
    pub media_type: String,
    pub name: Option<String>,
    pub sha256: String,
    pub size: i64,
    pub storage_key: String,
}

#[derive(FromRow)]
struct TokenRow {
    delivery_id: Uuid,
    position: i32,
    role: String,
    media_type: String,
    name: Option<String>,
    sha256: String,
    size: i64,
    storage_key: String,
}

#[derive(Debug, Clone)]
pub struct NewFallback {
    pub id: Uuid,
    pub recipient_email: String,
    pub recipient_name: Option<String>,
    pub invoice_number: String,
    pub issue_date: String,
    pub currency: String,
    pub gross_total: String,
    pub language: String,
    pub invite_hint: bool,
    /// Lower-case hex SHA-256 of the token in the download link.
    pub token_hash: String,
    pub expires_at: OffsetDateTime,
    pub created_by: String,
    pub files: Vec<NewFallbackFile>,
}

#[derive(Debug, Clone)]
pub struct NewFallbackFile {
    pub role: String,
    pub media_type: String,
    pub name: Option<String>,
    pub sha256: String,
    pub size: i64,
    pub storage_key: String,
}

/// `SELECT` of all columns of a delivery; SQLx takes literal text only.
macro_rules! select_fallback {
    ($tail:literal) => {
        concat!(
            "SELECT id, recipient_email, recipient_name, invoice_number, issue_date, currency, gross_total, language, \
             invite_hint, expires_at, state, send_error, sent_at, first_downloaded_at, created_by, created_at \
             FROM fallback_deliveries ",
            $tail
        )
    };
}

#[derive(Debug, Clone)]
pub struct FallbackDeliveries {
    pool: PgPool,
}

impl FallbackDeliveries {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Stores a delivery (state `pending`) with its files.
    pub async fn insert(&self, delivery: &NewFallback) -> Result<(), InfraError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO fallback_deliveries (id, recipient_email, recipient_name, invoice_number, issue_date, \
                 currency, gross_total, language, invite_hint, token_hash, expires_at, state, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 'pending', $12)",
        )
        .bind(delivery.id)
        .bind(&delivery.recipient_email)
        .bind(&delivery.recipient_name)
        .bind(&delivery.invoice_number)
        .bind(&delivery.issue_date)
        .bind(&delivery.currency)
        .bind(&delivery.gross_total)
        .bind(&delivery.language)
        .bind(delivery.invite_hint)
        .bind(&delivery.token_hash)
        .bind(delivery.expires_at)
        .bind(&delivery.created_by)
        .execute(&mut *tx)
        .await?;
        for (position, file) in delivery.files.iter().enumerate() {
            sqlx::query(
                "INSERT INTO fallback_delivery_files \
                     (delivery_id, position, role, media_type, name, sha256, size, storage_key) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(delivery.id)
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
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<StoredFallback>, InfraError> {
        Ok(sqlx::query_as(select_fallback!("WHERE id = $1"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Newest first. Returns one page and the total number.
    pub async fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<StoredFallback>, i64), InfraError> {
        let items = sqlx::query_as(select_fallback!(
            "ORDER BY created_at DESC, id LIMIT $1 OFFSET $2"
        ))
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total = sqlx::query_scalar("SELECT count(*) FROM fallback_deliveries")
            .fetch_one(&self.pool)
            .await?;
        Ok((items, total))
    }

    pub async fn files(&self, id: Uuid) -> Result<Vec<StoredFallbackFile>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT position, role, media_type, name, sha256, size, storage_key \
             FROM fallback_delivery_files WHERE delivery_id = $1 ORDER BY position",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn file(
        &self,
        id: Uuid,
        position: i32,
    ) -> Result<Option<StoredFallbackFile>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT position, role, media_type, name, sha256, size, storage_key \
             FROM fallback_delivery_files WHERE delivery_id = $1 AND position = $2",
        )
        .bind(id)
        .bind(position)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Records how sending the e-mail went: `sent`, or `failed` with the reason.
    pub async fn set_sent(&self, id: Uuid, error: Option<&str>) -> Result<(), InfraError> {
        sqlx::query(
            "UPDATE fallback_deliveries SET state = CASE WHEN $2::text IS NULL THEN 'sent' ELSE 'failed' END, \
                 send_error = $2, sent_at = CASE WHEN $2::text IS NULL THEN clock_timestamp() ELSE sent_at END, \
                 updated_at = clock_timestamp() WHERE id = $1",
        )
        .bind(id)
        .bind(error)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Replaces the token of the link (and with it its term): the former link stops working. State `pending`
    /// until the e-mail has been sent. Returns whether the delivery exists.
    pub async fn renew_token(
        &self,
        id: Uuid,
        token_hash: &str,
        expires_at: OffsetDateTime,
        invite_hint: bool,
    ) -> Result<bool, InfraError> {
        let result = sqlx::query(
            "UPDATE fallback_deliveries SET token_hash = $2, expires_at = $3, invite_hint = $4, state = 'pending', \
                 send_error = NULL, updated_at = clock_timestamp() WHERE id = $1",
        )
        .bind(id)
        .bind(token_hash)
        .bind(expires_at)
        .bind(invite_hint)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// The file `position` of the delivery whose link has this token, if the link works: the e-mail was sent and the
    /// link has not expired. Returns the id of the delivery with it.
    pub async fn file_for_token(
        &self,
        token_hash: &str,
        position: i32,
    ) -> Result<Option<(Uuid, StoredFallbackFile)>, InfraError> {
        let row: Option<TokenRow> = sqlx::query_as(
            "SELECT d.id AS delivery_id, f.position, f.role, f.media_type, f.name, f.sha256, f.size, f.storage_key \
             FROM fallback_deliveries d JOIN fallback_delivery_files f ON f.delivery_id = d.id \
             WHERE d.token_hash = $1 AND d.state = 'sent' AND d.expires_at > clock_timestamp() \
                 AND f.position = $2",
        )
        .bind(token_hash)
        .bind(position)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|row| {
            (
                row.delivery_id,
                StoredFallbackFile {
                    position: row.position,
                    role: row.role,
                    media_type: row.media_type,
                    name: row.name,
                    sha256: row.sha256,
                    size: row.size,
                    storage_key: row.storage_key,
                },
            )
        }))
    }

    /// Remembers when the recipient first fetched a file (only that, no address, no count).
    pub async fn mark_downloaded(&self, id: Uuid) -> Result<(), InfraError> {
        sqlx::query(
            "UPDATE fallback_deliveries SET first_downloaded_at = clock_timestamp() \
             WHERE id = $1 AND first_downloaded_at IS NULL",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Number of deliveries whose e-mail was sent, created at or after `since` (all if `None`).
    pub async fn count_sent(&self, since: Option<OffsetDateTime>) -> Result<i64, InfraError> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM fallback_deliveries WHERE state = 'sent' AND ($1::timestamptz IS NULL OR created_at >= $1)",
        )
        .bind(since)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Whether the e-mail to recipients without FediFinance carries the hint (default: yes).
    pub async fn invite_hint(&self) -> Result<bool, InfraError> {
        Ok(
            sqlx::query_scalar("SELECT invite_hint FROM fallback_settings WHERE id")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    pub async fn set_invite_hint(&self, enabled: bool) -> Result<(), InfraError> {
        sqlx::query(
            "UPDATE fallback_settings SET invite_hint = $1, updated_at = clock_timestamp() WHERE id",
        )
        .bind(enabled)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
