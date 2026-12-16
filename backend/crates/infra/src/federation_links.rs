//! Links to business partners over the federation (E05-06): the state of the handshake with every partner
//! instance. The rules of the handshake are in `fedifinance_federation::handshake`; this layer stores the result.
//! A change is only stored if the link is still as the caller read it (`revision`), so two concurrent changes of one
//! link cannot both win.

use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;

use crate::InfraError;

/// The part of a link that changes with the handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkValues {
    pub actor_url: String,
    /// `requested`, `received`, `linked`, `rejected` or `removed`.
    pub state: String,
    pub local_follow: Option<String>,
    pub remote_follow: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct StoredLink {
    pub domain: String,
    pub actor_url: String,
    pub state: String,
    pub local_follow: Option<String>,
    pub remote_follow: Option<String>,
    pub revision: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl StoredLink {
    pub fn values(&self) -> LinkValues {
        LinkValues {
            actor_url: self.actor_url.clone(),
            state: self.state.clone(),
            local_follow: self.local_follow.clone(),
            remote_follow: self.remote_follow.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FederationLinks {
    pool: PgPool,
}

impl FederationLinks {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn get(&self, domain: &str) -> Result<Option<StoredLink>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT domain, actor_url, state, local_follow, remote_follow, revision, created_at, updated_at \
             FROM federation_links WHERE domain = $1",
        )
        .bind(domain)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The links, most recently changed first; only those in one of `states` if any are given.
    pub async fn list(&self, states: &[String], limit: i64) -> Result<Vec<StoredLink>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT domain, actor_url, state, local_follow, remote_follow, revision, created_at, updated_at \
             FROM federation_links \
             WHERE cardinality($1::text[]) = 0 OR state = ANY($1) \
             ORDER BY updated_at DESC, domain LIMIT $2",
        )
        .bind(states)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Stores `values` as the new state of the link of `domain`. `current` is the link as the caller read it
    /// (`None`: there was none). Returns the stored link, or `None` if the link changed in the meantime and nothing was
    /// stored.
    pub async fn save(
        &self,
        domain: &str,
        current: Option<&StoredLink>,
        values: &LinkValues,
    ) -> Result<Option<StoredLink>, InfraError> {
        let stored = match current {
            None => {
                sqlx::query_as(
                    "INSERT INTO federation_links (domain, actor_url, state, local_follow, remote_follow) \
                     VALUES ($1, $2, $3, $4, $5) ON CONFLICT (domain) DO NOTHING \
                     RETURNING domain, actor_url, state, local_follow, remote_follow, revision, created_at, updated_at",
                )
                .bind(domain)
                .bind(&values.actor_url)
                .bind(&values.state)
                .bind(&values.local_follow)
                .bind(&values.remote_follow)
                .fetch_optional(&self.pool)
                .await?
            }
            Some(current) => {
                sqlx::query_as(
                    "UPDATE federation_links SET actor_url = $2, state = $3, local_follow = $4, remote_follow = $5, \
                     revision = revision + 1, updated_at = clock_timestamp() \
                     WHERE domain = $1 AND revision = $6 \
                     RETURNING domain, actor_url, state, local_follow, remote_follow, revision, created_at, updated_at",
                )
                .bind(domain)
                .bind(&values.actor_url)
                .bind(&values.state)
                .bind(&values.local_follow)
                .bind(&values.remote_follow)
                .bind(current.revision)
                .fetch_optional(&self.pool)
                .await?
            }
        };
        Ok(stored)
    }

    /// Removes the link if it is still as `current`; used to undo a change that could not be delivered to the partner.
    pub async fn delete(&self, current: &StoredLink) -> Result<bool, InfraError> {
        let deleted =
            sqlx::query("DELETE FROM federation_links WHERE domain = $1 AND revision = $2")
                .bind(&current.domain)
                .bind(current.revision)
                .execute(&self.pool)
                .await?
                .rows_affected();
        Ok(deleted == 1)
    }
}
