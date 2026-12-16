//! Company data of linked partners (E05-07): what the partner instances released to this one. The partner is the
//! only writer of its data, so there is nothing to merge: a received version replaces the stored one if it is
//! newer, and an explicit fetch (the partner's current state) replaces it in any case. Only partners with the link
//! state `linked` have a profile.

use serde_json::Value;
use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;

use crate::InfraError;

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct StoredProfile {
    pub domain: String,
    pub actor_url: String,
    pub version: i64,
    pub data: Value,
    pub received_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct FederationProfiles {
    pool: PgPool,
}

impl FederationProfiles {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn get(&self, domain: &str) -> Result<Option<StoredProfile>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT domain, actor_url, version, data, received_at \
             FROM federation_partner_profiles WHERE domain = $1",
        )
        .bind(domain)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Stores the data of `version` for the linked partner `domain`. Without `force`, an older or equal version than
    /// the stored one is not stored (an activity that arrives twice or out of order changes nothing); with `force`
    /// the data replaces the stored one (the partner's current state was fetched). Returns the stored profile, or
    /// `None` if nothing was stored: the version is not newer, or `domain` is not a linked partner.
    pub async fn save(
        &self,
        domain: &str,
        actor_url: &str,
        version: i64,
        data: &Value,
        force: bool,
    ) -> Result<Option<StoredProfile>, InfraError> {
        Ok(sqlx::query_as(
            "INSERT INTO federation_partner_profiles (domain, actor_url, version, data) \
             SELECT $1, $2, $3, $4 WHERE EXISTS \
                 (SELECT 1 FROM federation_links WHERE domain = $1 AND state = 'linked') \
             ON CONFLICT (domain) DO UPDATE SET \
                 actor_url = EXCLUDED.actor_url, version = EXCLUDED.version, data = EXCLUDED.data, \
                 received_at = clock_timestamp() \
             WHERE $5 OR federation_partner_profiles.version < EXCLUDED.version \
             RETURNING domain, actor_url, version, data, received_at",
        )
        .bind(domain)
        .bind(actor_url)
        .bind(version)
        .bind(data)
        .bind(force)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Removes the profile (the link ended). Returns whether there was one.
    pub async fn delete(&self, domain: &str) -> Result<bool, InfraError> {
        Ok(
            sqlx::query("DELETE FROM federation_partner_profiles WHERE domain = $1")
                .bind(domain)
                .execute(&self.pool)
                .await?
                .rows_affected()
                == 1,
        )
    }
}
