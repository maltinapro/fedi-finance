//! Persistence of the hash-chained audit log (E01-07). The table is append-only (enforced by triggers).

use fedifinance_domain::audit::{AuditRecord, ChainVerifier, GENESIS_HASH, Hash, NewAuditEntry};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::InfraError;

/// Arbitrary constant key of the advisory lock that serialises appends, so the chain has no forks.
const APPEND_LOCK_KEY: i64 = 0x4155_4449_545f_4c4f;

const VERIFY_BATCH: i64 = 1000;

#[derive(Debug, Clone)]
pub struct AuditLog {
    pool: PgPool,
}

impl AuditLog {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Appends an entry in its own transaction.
    pub async fn append(&self, entry: NewAuditEntry) -> Result<AuditRecord, InfraError> {
        let mut tx = self.pool.begin().await?;
        let record = Self::append_in(&mut tx, entry).await?;
        tx.commit().await?;
        Ok(record)
    }

    /// Appends an entry within the caller's transaction, so that the audited change and its log entry are
    /// committed atomically. Concurrent appends are serialised until the transaction ends.
    pub async fn append_in(
        conn: &mut PgConnection,
        entry: NewAuditEntry,
    ) -> Result<AuditRecord, InfraError> {
        entry.validate()?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(APPEND_LOCK_KEY)
            .execute(&mut *conn)
            .await?;
        let last: Option<(i64, Vec<u8>)> =
            sqlx::query_as("SELECT seq, hash FROM audit_log ORDER BY seq DESC LIMIT 1")
                .fetch_optional(&mut *conn)
                .await?;
        let (seq, prev_hash) = match last {
            Some((seq, hash)) => (seq + 1, to_hash(&hash)?),
            None => (1, GENESIS_HASH),
        };
        let record = AuditRecord::seal(
            entry,
            seq,
            Uuid::new_v4(),
            OffsetDateTime::now_utc(),
            prev_hash,
        );
        sqlx::query(
            "INSERT INTO audit_log (seq, id, occurred_at, actor, action, entity_type, entity_id, payload, prev_hash, hash) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(record.seq)
        .bind(record.id)
        .bind(record.occurred_at)
        .bind(&record.actor)
        .bind(&record.action)
        .bind(&record.entity_type)
        .bind(&record.entity_id)
        .bind(&record.payload)
        .bind(record.prev_hash.as_slice())
        .bind(record.hash.as_slice())
        .execute(&mut *conn)
        .await?;
        Ok(record)
    }

    /// Reads up to `limit` records with `seq > after_seq`, in order.
    pub async fn read_after(
        &self,
        after_seq: i64,
        limit: i64,
    ) -> Result<Vec<AuditRecord>, InfraError> {
        let rows = sqlx::query(
            "SELECT seq, id, occurred_at, actor, action, entity_type, entity_id, payload, prev_hash, hash \
             FROM audit_log WHERE seq > $1 ORDER BY seq LIMIT $2",
        )
        .bind(after_seq)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(record_from_row).collect()
    }

    /// Verifies the complete chain and returns the number of records, or
    /// [`InfraError::AuditChain`] describing the first inconsistency.
    pub async fn verify(&self) -> Result<u64, InfraError> {
        let mut verifier = ChainVerifier::new();
        let mut after = 0;
        loop {
            let batch = self.read_after(after, VERIFY_BATCH).await?;
            let Some(last) = batch.last() else { break };
            after = last.seq;
            for record in &batch {
                verifier.push(record)?;
            }
        }
        Ok(verifier.verified())
    }
}

fn to_hash(bytes: &[u8]) -> Result<Hash, InfraError> {
    bytes
        .try_into()
        .map_err(|_| InfraError::Corrupt("audit_log contains a hash that is not 32 bytes".into()))
}

fn record_from_row(row: &PgRow) -> Result<AuditRecord, InfraError> {
    Ok(AuditRecord {
        seq: row.try_get("seq")?,
        id: row.try_get("id")?,
        occurred_at: row.try_get("occurred_at")?,
        actor: row.try_get("actor")?,
        action: row.try_get("action")?,
        entity_type: row.try_get("entity_type")?,
        entity_id: row.try_get("entity_id")?,
        payload: row.try_get("payload")?,
        prev_hash: to_hash(&row.try_get::<Vec<u8>, _>("prev_hash")?)?,
        hash: to_hash(&row.try_get::<Vec<u8>, _>("hash")?)?,
    })
}
