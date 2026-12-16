//! The blocklist of the federation (E05-10): domains the instance neither accepts requests from nor sends requests
//! to. A block covers the domain and all its subdomains; the callers pass the candidates to check
//! (`fedifinance_federation::security::block_candidates`).

use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;

use crate::InfraError;

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct StoredBlock {
    pub domain: String,
    pub reason: String,
    pub created_by: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct FederationBlocks {
    pool: PgPool,
}

impl FederationBlocks {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// All blocks, by domain.
    pub async fn list(&self) -> Result<Vec<StoredBlock>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT domain, reason, created_by, created_at FROM federation_blocks ORDER BY domain",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Blocks `domain`. Returns `None` if it already was blocked (the existing block is not changed).
    pub async fn add(
        &self,
        domain: &str,
        reason: &str,
        created_by: &str,
    ) -> Result<Option<StoredBlock>, InfraError> {
        Ok(sqlx::query_as(
            "INSERT INTO federation_blocks (domain, reason, created_by) VALUES ($1, $2, $3) \
             ON CONFLICT (domain) DO NOTHING RETURNING domain, reason, created_by, created_at",
        )
        .bind(domain)
        .bind(reason)
        .bind(created_by)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Lifts the block of `domain`; whether there was one.
    pub async fn remove(&self, domain: &str) -> Result<bool, InfraError> {
        let result = sqlx::query("DELETE FROM federation_blocks WHERE domain = $1")
            .bind(domain)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    /// The block that applies to one of `candidates`, if any.
    pub async fn find(&self, candidates: &[String]) -> Result<Option<StoredBlock>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT domain, reason, created_by, created_at FROM federation_blocks \
             WHERE domain = ANY($1) ORDER BY length(domain) DESC LIMIT 1",
        )
        .bind(candidates)
        .fetch_optional(&self.pool)
        .await?)
    }
}
