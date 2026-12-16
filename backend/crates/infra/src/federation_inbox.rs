//! Inbox of the federation (E05-05): the nonces of accepted signatures (replay protection) and the received
//! activities. Authenticating the sender is the business of the caller; this layer only stores.

use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;

use crate::InfraError;

/// An activity to be stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewActivity {
    pub activity_id: String,
    pub actor: String,
    pub key_id: String,
    /// The body as received.
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct StoredActivity {
    pub id: i64,
    pub activity_id: String,
    pub actor: String,
    pub key_id: String,
    pub body: Vec<u8>,
    pub received_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct FederationInbox {
    pool: PgPool,
}

impl FederationInbox {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Remembers that `key_id` used `nonce` until `expires_at`. `false`: the nonce is known and not yet expired,
    /// i.e. the request is a replay. Expired nonces are removed on the way.
    pub async fn claim_nonce(
        &self,
        key_id: &str,
        nonce: &str,
        expires_at: OffsetDateTime,
    ) -> Result<bool, InfraError> {
        sqlx::query("DELETE FROM federation_nonces WHERE expires_at < clock_timestamp()")
            .execute(&self.pool)
            .await?;
        let claimed = sqlx::query(
            "INSERT INTO federation_nonces (key_id, nonce, expires_at) VALUES ($1, $2, $3) \
             ON CONFLICT (key_id, nonce) DO UPDATE SET expires_at = EXCLUDED.expires_at \
             WHERE federation_nonces.expires_at < clock_timestamp()",
        )
        .bind(key_id)
        .bind(nonce)
        .bind(expires_at)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(claimed == 1)
    }

    /// Stores the activity. `false`: an activity with this id is stored already (the sender delivered it again);
    /// the first copy is kept.
    pub async fn store(&self, activity: &NewActivity) -> Result<bool, InfraError> {
        let stored = sqlx::query(
            "INSERT INTO federation_inbox (activity_id, actor, key_id, body) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (activity_id) DO NOTHING",
        )
        .bind(&activity.activity_id)
        .bind(&activity.actor)
        .bind(&activity.key_id)
        .bind(&activity.body)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(stored == 1)
    }

    /// Forgets a stored activity, so that the sender's next delivery of it is processed again (used when processing
    /// failed after the activity was stored).
    pub async fn forget(&self, activity_id: &str) -> Result<(), InfraError> {
        sqlx::query("DELETE FROM federation_inbox WHERE activity_id = $1")
            .bind(activity_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The received activities, oldest first.
    pub async fn list(&self, limit: i64) -> Result<Vec<StoredActivity>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT id, activity_id, actor, key_id, body, received_at FROM federation_inbox \
             ORDER BY id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }
}
