//! Tamper-evident audit log (E01-07).
//!
//! Every record contains the SHA-256 hash of its predecessor (`prev_hash`) and its own `hash`, which covers all
//! content fields. Changing, removing, inserting or reordering a record breaks the chain and is detected by
//! [`verify_chain`]. Persistence (append-only table) lives in the infra layer; this module only defines the
//! records, the hashing scheme and the verification.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

/// SHA-256 digest.
pub type Hash = [u8; 32];

/// `prev_hash` of the first record.
pub const GENESIS_HASH: Hash = [0; 32];

/// Version tag mixed into every hash; bump it when the hashing scheme changes.
const HASH_DOMAIN: &[u8] = b"fedifinance.audit.v1";

const MAX_FIELD_LEN: usize = 255;

/// Hex representation of a hash (for logs and API output).
pub fn hash_to_hex(hash: &Hash) -> String {
    use std::fmt::Write;
    hash.iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AuditError {
    #[error("invalid audit entry: {0}")]
    Invalid(String),
}

/// An event to be recorded (what happened, who did it, to which entity).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAuditEntry {
    /// Acting subject (user id, `system`, ...).
    pub actor: String,
    /// What happened, e.g. `invoice.released`.
    pub action: String,
    /// Kind of the affected entity, e.g. `invoice`.
    pub entity_type: Option<String>,
    /// Identifier of the affected entity.
    pub entity_id: Option<String>,
    /// Additional details. Store only what is necessary (GDPR data minimisation).
    pub payload: Value,
}

impl NewAuditEntry {
    pub fn new(actor: impl Into<String>, action: impl Into<String>) -> Self {
        Self {
            actor: actor.into(),
            action: action.into(),
            entity_type: None,
            entity_id: None,
            payload: Value::Null,
        }
    }

    pub fn entity(mut self, entity_type: impl Into<String>, entity_id: impl Into<String>) -> Self {
        self.entity_type = Some(entity_type.into());
        self.entity_id = Some(entity_id.into());
        self
    }

    pub fn payload(mut self, payload: Value) -> Self {
        self.payload = payload;
        self
    }

    pub fn validate(&self) -> Result<(), AuditError> {
        let check = |name: &str, value: &str| {
            if value.trim().is_empty() || value.chars().count() > MAX_FIELD_LEN {
                Err(AuditError::Invalid(format!(
                    "`{name}` must be 1 to {MAX_FIELD_LEN} characters"
                )))
            } else {
                Ok(())
            }
        };
        check("actor", &self.actor)?;
        check("action", &self.action)?;
        if let Some(value) = &self.entity_type {
            check("entity_type", value)?;
        }
        if let Some(value) = &self.entity_id {
            check("entity_id", value)?;
        }
        if self.entity_type.is_some() != self.entity_id.is_some() {
            return Err(AuditError::Invalid(
                "`entity_type` and `entity_id` must be set together".into(),
            ));
        }
        Ok(())
    }
}

/// A sealed record of the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRecord {
    /// Gapless position in the log, starting at 1.
    pub seq: i64,
    pub id: Uuid,
    /// Time of the event, with microsecond precision (as stored in PostgreSQL).
    #[serde(with = "time::serde::rfc3339")]
    pub occurred_at: OffsetDateTime,
    pub actor: String,
    pub action: String,
    pub entity_type: Option<String>,
    pub entity_id: Option<String>,
    pub payload: Value,
    pub prev_hash: Hash,
    pub hash: Hash,
}

impl AuditRecord {
    /// Seals `entry` as record number `seq` following the record with hash `prev_hash`.
    pub fn seal(
        entry: NewAuditEntry,
        seq: i64,
        id: Uuid,
        occurred_at: OffsetDateTime,
        prev_hash: Hash,
    ) -> Self {
        let mut record = Self {
            seq,
            id,
            occurred_at: truncate_to_micros(occurred_at),
            actor: entry.actor,
            action: entry.action,
            entity_type: entry.entity_type,
            entity_id: entry.entity_id,
            payload: entry.payload,
            prev_hash,
            hash: GENESIS_HASH,
        };
        record.hash = record.compute_hash();
        record
    }

    /// Computes the hash over all content fields and `prev_hash`.
    pub fn compute_hash(&self) -> Hash {
        let mut hasher = Sha256::new();
        hasher.update(HASH_DOMAIN);
        hasher.update(self.seq.to_be_bytes());
        hasher.update(self.id.as_bytes());
        hasher.update(unix_micros(self.occurred_at).to_be_bytes());
        update_str(&mut hasher, &self.actor);
        update_str(&mut hasher, &self.action);
        update_opt(&mut hasher, self.entity_type.as_deref());
        update_opt(&mut hasher, self.entity_id.as_deref());
        update_str(&mut hasher, &canonical_json(&self.payload));
        hasher.update(self.prev_hash);
        hasher.finalize().into()
    }
}

/// Length-prefixed, so that field boundaries are unambiguous.
/// Truncates to microsecond precision, the resolution PostgreSQL stores.
fn truncate_to_micros(value: OffsetDateTime) -> OffsetDateTime {
    value
        .replace_nanosecond(value.nanosecond() / 1000 * 1000)
        .expect("a truncated nanosecond value is always in range")
}

fn unix_micros(value: OffsetDateTime) -> i64 {
    i64::try_from(value.unix_timestamp_nanos() / 1000).expect("timestamps fit into 64 bits")
}

fn update_str(hasher: &mut Sha256, value: &str) {
    hasher.update((value.len() as u64).to_be_bytes());
    hasher.update(value.as_bytes());
}

fn update_opt(hasher: &mut Sha256, value: Option<&str>) {
    match value {
        Some(value) => {
            hasher.update([1]);
            update_str(hasher, value);
        }
        None => hasher.update([0]),
    }
}

/// Compact JSON with object keys sorted, independent of how the value was stored or parsed.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (index, (key, value)) in entries.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_canonical(value, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// The audit log is not intact.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ChainError {
    #[error(
        "record {found} found where record {expected} was expected (record missing, inserted or reordered)"
    )]
    SequenceGap { expected: i64, found: i64 },
    #[error("record {seq} does not reference the hash of its predecessor")]
    PrevHashMismatch { seq: i64 },
    #[error("record {seq} was modified: stored hash does not match its content")]
    HashMismatch { seq: i64 },
}

/// Verifies a chain record by record, so arbitrarily long logs can be streamed.
#[derive(Debug, Clone)]
pub struct ChainVerifier {
    next_seq: i64,
    prev_hash: Hash,
}

impl Default for ChainVerifier {
    fn default() -> Self {
        Self {
            next_seq: 1,
            prev_hash: GENESIS_HASH,
        }
    }
}

impl ChainVerifier {
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks the next record in sequence order.
    pub fn push(&mut self, record: &AuditRecord) -> Result<(), ChainError> {
        if record.seq != self.next_seq {
            return Err(ChainError::SequenceGap {
                expected: self.next_seq,
                found: record.seq,
            });
        }
        if record.prev_hash != self.prev_hash {
            return Err(ChainError::PrevHashMismatch { seq: record.seq });
        }
        if record.hash != record.compute_hash() {
            return Err(ChainError::HashMismatch { seq: record.seq });
        }
        self.next_seq += 1;
        self.prev_hash = record.hash;
        Ok(())
    }

    /// Number of records verified so far.
    pub fn verified(&self) -> u64 {
        (self.next_seq - 1) as u64
    }
}

/// Verifies a complete chain (from record 1) and returns the number of records.
pub fn verify_chain<'a>(
    records: impl IntoIterator<Item = &'a AuditRecord>,
) -> Result<u64, ChainError> {
    let mut verifier = ChainVerifier::new();
    for record in records {
        verifier.push(record)?;
    }
    Ok(verifier.verified())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn chain(len: i64) -> Vec<AuditRecord> {
        let mut records: Vec<AuditRecord> = Vec::new();
        for seq in 1..=len {
            let prev = records.last().map_or(GENESIS_HASH, |r| r.hash);
            let entry = NewAuditEntry::new("user-1", "invoice.released")
                .entity("invoice", format!("inv-{seq}"))
                .payload(json!({"amount": seq * 100, "currency": "EUR"}));
            records.push(AuditRecord::seal(
                entry,
                seq,
                Uuid::new_v4(),
                OffsetDateTime::now_utc(),
                prev,
            ));
        }
        records
    }

    #[test]
    fn valid_chain_verifies() {
        assert_eq!(verify_chain(&chain(5)), Ok(5));
        assert_eq!(verify_chain(&[]), Ok(0));
    }

    #[test]
    fn modified_content_is_detected() {
        let mut records = chain(3);
        records[1].payload = json!({"amount": 1, "currency": "EUR"});
        assert_eq!(
            verify_chain(&records),
            Err(ChainError::HashMismatch { seq: 2 })
        );
    }

    #[test]
    fn recomputed_hash_of_modified_record_breaks_the_successor() {
        let mut records = chain(3);
        records[0].actor = "mallory".into();
        records[0].hash = records[0].compute_hash();
        assert_eq!(
            verify_chain(&records),
            Err(ChainError::PrevHashMismatch { seq: 2 })
        );
    }

    #[test]
    fn removed_record_is_detected() {
        let mut records = chain(4);
        records.remove(1);
        assert_eq!(
            verify_chain(&records),
            Err(ChainError::SequenceGap {
                expected: 2,
                found: 3
            })
        );
    }

    #[test]
    fn removed_head_is_detected() {
        let records = chain(3);
        assert_eq!(
            verify_chain(&records[1..]),
            Err(ChainError::SequenceGap {
                expected: 1,
                found: 2
            })
        );
    }

    #[test]
    fn reordered_records_are_detected() {
        let mut records = chain(3);
        records.swap(0, 1);
        assert!(verify_chain(&records).is_err());
    }

    #[test]
    fn hash_does_not_depend_on_payload_key_order() {
        let a = json!({"a": 1, "b": {"x": [1, 2], "y": null}});
        let b: Value = serde_json::from_str(r#"{"b": {"y": null, "x": [1, 2]}, "a": 1}"#).unwrap();
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_eq!(canonical_json(&a), r#"{"a":1,"b":{"x":[1,2],"y":null}}"#);
    }

    #[test]
    fn field_boundaries_are_unambiguous() {
        let now = OffsetDateTime::now_utc();
        let id = Uuid::new_v4();
        let seal = |actor: &str, action: &str| {
            AuditRecord::seal(NewAuditEntry::new(actor, action), 1, id, now, GENESIS_HASH).hash
        };
        assert_ne!(seal("ab", "c"), seal("a", "bc"));
    }

    #[test]
    fn timestamps_are_truncated_to_microseconds() {
        let record = AuditRecord::seal(
            NewAuditEntry::new("system", "test"),
            1,
            Uuid::new_v4(),
            OffsetDateTime::now_utc(),
            GENESIS_HASH,
        );
        assert_eq!(record.occurred_at.nanosecond() % 1000, 0);
    }

    #[test]
    fn entries_are_validated() {
        assert!(NewAuditEntry::new("system", "x").validate().is_ok());
        assert!(NewAuditEntry::new("", "x").validate().is_err());
        assert!(NewAuditEntry::new("system", " ").validate().is_err());
        let mut half = NewAuditEntry::new("system", "x");
        half.entity_type = Some("invoice".into());
        assert!(half.validate().is_err());
    }

    #[test]
    fn hex_output_is_lowercase_and_64_chars() {
        let hex = hash_to_hex(&chain(1)[0].hash);
        assert_eq!(hex.len(), 64);
        assert!(
            hex.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
    }
}
