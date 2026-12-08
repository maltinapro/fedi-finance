//! Log of VAT identification number checks (E04-07).

use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::InfraError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewVatCheck {
    pub vat_id: String,
    pub partner_id: Option<Uuid>,
    pub checked_by: String,
    pub format_valid: bool,
    pub checksum_valid: Option<bool>,
    /// `valid`, `invalid` or `unavailable`; `None` if VIES was not asked.
    pub vies_status: Option<String>,
    /// `valid`, `invalid` or `unconfirmed`.
    pub outcome: String,
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct VatCheck {
    pub id: Uuid,
    pub vat_id: String,
    pub partner_id: Option<Uuid>,
    pub checked_at: OffsetDateTime,
    pub checked_by: String,
    pub format_valid: bool,
    pub checksum_valid: Option<bool>,
    pub vies_status: Option<String>,
    pub outcome: String,
}

#[derive(Debug, Clone)]
pub struct VatChecks {
    pool: PgPool,
}

impl VatChecks {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn record(&self, check: &NewVatCheck) -> Result<VatCheck, InfraError> {
        let row = sqlx::query_as(
            "INSERT INTO vat_checks \
             (vat_id, partner_id, checked_by, format_valid, checksum_valid, vies_status, outcome) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             RETURNING id, vat_id, partner_id, checked_at, checked_by, format_valid, checksum_valid, \
                       vies_status, outcome",
        )
        .bind(&check.vat_id)
        .bind(check.partner_id)
        .bind(&check.checked_by)
        .bind(check.format_valid)
        .bind(check.checksum_valid)
        .bind(&check.vies_status)
        .bind(&check.outcome)
        .fetch_one(&self.pool)
        .await?;
        Ok(row)
    }

    /// The newest checks of a VAT id or of a partner (at least one of them), newest first.
    pub async fn list(
        &self,
        vat_id: Option<&str>,
        partner_id: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<VatCheck>, InfraError> {
        let rows = sqlx::query_as(
            "SELECT id, vat_id, partner_id, checked_at, checked_by, format_valid, checksum_valid, \
                    vies_status, outcome \
             FROM vat_checks \
             WHERE ($1::text IS NULL OR vat_id = $1) AND ($2::uuid IS NULL OR partner_id = $2) \
             ORDER BY checked_at DESC, id LIMIT $3",
        )
        .bind(vat_id)
        .bind(partner_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }
}
