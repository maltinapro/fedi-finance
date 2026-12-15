//! The signing keys of the instance (E05-04): one active key pair, rotated keys that stay published for a grace
//! period. This layer stores the private key as an opaque, already encrypted blob; sealing and opening is the
//! business of the caller, so the database never sees a private key in plain text.

use std::time::Duration;

use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;

use crate::InfraError;

/// Arbitrary constant key of the advisory lock that serialises changes of the key ring.
const KEY_RING_LOCK_KEY: i64 = 0x4645_4449_4b45_5953;

/// A key to be stored as the new active key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewKey {
    pub public_key: Vec<u8>,
    /// The private key, encrypted.
    pub sealed_private_key: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct StoredKey {
    /// Serial number of the key.
    pub id: i64,
    pub public_key: Vec<u8>,
    /// The encrypted private key; `None` for a retired key.
    pub sealed_private_key: Option<Vec<u8>>,
    pub created_at: OffsetDateTime,
    /// When the key was rotated out; `None` for the active key.
    pub retired_at: Option<OffsetDateTime>,
    /// Until when a retired key is published.
    pub publish_until: Option<OffsetDateTime>,
}

impl StoredKey {
    pub fn is_active(&self) -> bool {
        self.retired_at.is_none()
    }
}

/// The result of a rotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rotation {
    /// The key that was active before, now retired; `None` if there was none.
    pub retired: Option<StoredKey>,
    pub active: StoredKey,
}

#[derive(Debug, Clone)]
pub struct FederationKeys {
    pool: PgPool,
}

impl FederationKeys {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// The key that signs, if there is one.
    pub async fn active(&self) -> Result<Option<StoredKey>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT id, public_key, sealed_private_key, created_at, retired_at, publish_until \
             FROM federation_keys WHERE retired_at IS NULL",
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Stores `key` as the active key unless there is one already (also if another instance of the backend was
    /// faster), and returns the active key.
    pub async fn create_if_absent(&self, key: &NewKey) -> Result<StoredKey, InfraError> {
        let mut tx = self.pool.begin().await?;
        lock(&mut tx).await?;
        let active = match active_in(&mut tx).await? {
            Some(active) => active,
            None => insert(&mut tx, key).await?,
        };
        tx.commit().await?;
        Ok(active)
    }

    /// Replaces the active key by `key`. The old key is retired, loses its private key and is published for
    /// `grace` longer (`0`: it is removed from the actor at once, e.g. if it was compromised). Atomic: there is
    /// always exactly one active key.
    pub async fn rotate(&self, key: &NewKey, grace: Duration) -> Result<Rotation, InfraError> {
        let mut tx = self.pool.begin().await?;
        lock(&mut tx).await?;
        let retired = sqlx::query_as(
            "UPDATE federation_keys \
             SET retired_at = clock_timestamp(), \
                 publish_until = clock_timestamp() + make_interval(secs => $1), \
                 sealed_private_key = NULL \
             WHERE retired_at IS NULL \
             RETURNING id, public_key, sealed_private_key, created_at, retired_at, publish_until",
        )
        .bind(grace.as_secs_f64())
        .fetch_optional(&mut *tx)
        .await?;
        let active = insert(&mut tx, key).await?;
        tx.commit().await?;
        Ok(Rotation { retired, active })
    }

    /// The keys that belong into the actor document: the active key first, then the retired keys that are still
    /// published, the newest first.
    pub async fn published(&self) -> Result<Vec<StoredKey>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT id, public_key, sealed_private_key, created_at, retired_at, publish_until \
             FROM federation_keys \
             WHERE retired_at IS NULL OR publish_until > clock_timestamp() \
             ORDER BY retired_at IS NOT NULL, id DESC",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// All keys the instance ever had, the newest first.
    pub async fn history(&self) -> Result<Vec<StoredKey>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT id, public_key, sealed_private_key, created_at, retired_at, publish_until \
             FROM federation_keys ORDER BY id DESC",
        )
        .fetch_all(&self.pool)
        .await?)
    }
}

async fn lock(conn: &mut PgConnection) -> Result<(), InfraError> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(KEY_RING_LOCK_KEY)
        .execute(conn)
        .await?;
    Ok(())
}

async fn active_in(conn: &mut PgConnection) -> Result<Option<StoredKey>, InfraError> {
    Ok(sqlx::query_as(
        "SELECT id, public_key, sealed_private_key, created_at, retired_at, publish_until \
         FROM federation_keys WHERE retired_at IS NULL",
    )
    .fetch_optional(conn)
    .await?)
}

async fn insert(conn: &mut PgConnection, key: &NewKey) -> Result<StoredKey, InfraError> {
    Ok(sqlx::query_as(
        "INSERT INTO federation_keys (public_key, sealed_private_key) VALUES ($1, $2) \
         RETURNING id, public_key, sealed_private_key, created_at, retired_at, publish_until",
    )
    .bind(&key.public_key)
    .bind(&key.sealed_private_key)
    .fetch_one(conn)
    .await?)
}
