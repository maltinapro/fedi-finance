//! Rules of the classification (E06-02). Only rules a person has created or approved (`active`) classify bookings;
//! the proposals the model learns from bookings wait for that approval.

use fedifinance_domain::{
    audit::NewAuditEntry,
    classification::{Observation, Proposal, Rule, Subject, classify, propose},
};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{InfraError, audit::AuditLog};

/// Most recent bookings with common words that the model looks at.
const HISTORY_LIMIT: i64 = 2000;

/// A rule with how often postings followed or corrected it.
macro_rules! select_rules {
    () => {
        "SELECT r.id, r.pattern, r.debit_account, d.name AS debit_name, r.credit_account, c.name AS credit_name, \
         r.origin, r.status, r.support, r.total, \
         (SELECT count(*) FROM journal_entries e WHERE e.rule_id = r.id AND e.rule_followed) AS applied, \
         (SELECT count(*) FROM journal_entries e WHERE e.rule_id = r.id AND NOT e.rule_followed) AS corrected, \
         (SELECT a.id FROM posting_rules a \
          WHERE r.status = 'proposed' AND a.status = 'active' AND a.pattern = r.pattern) AS replaces, \
         r.created_by, r.created_at, r.decided_by, r.decided_at FROM posting_rules r \
         JOIN accounts d ON d.number = r.debit_account JOIN accounts c ON c.number = r.credit_account"
    };
}

#[derive(Debug, Clone, FromRow)]
pub struct StoredRule {
    pub id: Uuid,
    pub pattern: String,
    pub debit_account: String,
    pub debit_name: String,
    pub credit_account: String,
    pub credit_name: String,
    /// `manual` or `learned`.
    pub origin: String,
    /// `proposed`, `active`, `rejected` or `retired`.
    pub status: String,
    pub support: i32,
    pub total: i32,
    /// Postings the rule applied to that followed it, and those that were booked differently.
    pub applied: i64,
    pub corrected: i64,
    /// For a proposal: the active rule with the same pattern that approving it retires.
    pub replaces: Option<Uuid>,
    pub created_by: String,
    pub created_at: OffsetDateTime,
    pub decided_by: Option<String>,
    pub decided_at: Option<OffsetDateTime>,
}

/// A decision about a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Approve,
    Reject,
    Retire,
}

#[derive(Debug, Clone)]
pub enum CreateRuleOutcome {
    Created(Box<StoredRule>),
    /// An active rule with the pattern, or a proposal with the same content, exists.
    Exists,
    /// Accounts that do not exist or are inactive.
    UnusableAccounts(Vec<String>),
}

#[derive(Debug, Clone)]
pub enum DecideOutcome {
    Decided(Box<StoredRule>),
    NotFound,
    /// The rule is in a status that does not allow the decision.
    WrongStatus(String),
    UnusableAccounts(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct PostingRules {
    pool: PgPool,
}

impl PostingRules {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// One page of rules (proposals first, then active ones, then the others) and the number of matches.
    pub async fn list(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<StoredRule>, u64), InfraError> {
        let items = sqlx::query_as(concat!(
            select_rules!(),
            " WHERE ($1::text IS NULL OR r.status = $1) \
             ORDER BY CASE r.status WHEN 'proposed' THEN 0 WHEN 'active' THEN 1 ELSE 2 END, r.pattern, \
             r.created_at, r.id LIMIT $2 OFFSET $3"
        ))
        .bind(status)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM posting_rules WHERE ($1::text IS NULL OR status = $1)",
        )
        .bind(status)
        .fetch_one(&self.pool)
        .await?;
        Ok((items, u64::try_from(total).unwrap_or_default()))
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<StoredRule>, InfraError> {
        Ok(sqlx::query_as(concat!(select_rules!(), " WHERE r.id = $1"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// The active rule the engine applies to a booking.
    pub async fn matching(&self, subject: &Subject) -> Result<Option<StoredRule>, InfraError> {
        let mut conn = self.pool.acquire().await?;
        let rules = active_rules(&mut conn).await?;
        match classify(&rules, subject) {
            Some(rule) => self.get(rule.id).await,
            None => Ok(None),
        }
    }

    /// Creates a rule written by a person; it is active at once. `pattern` must be normalised.
    pub async fn create(
        &self,
        pattern: &str,
        debit: &str,
        credit: &str,
        actor: &str,
    ) -> Result<CreateRuleOutcome, InfraError> {
        let mut tx = self.pool.begin().await?;
        let unusable = unusable_accounts(&mut tx, &[debit, credit]).await?;
        if !unusable.is_empty() {
            return Ok(CreateRuleOutcome::UnusableAccounts(unusable));
        }
        let id: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO posting_rules (id, pattern, debit_account, credit_account, origin, status, created_by, \
             decided_by, decided_at) VALUES ($1, $2, $3, $4, 'manual', 'active', $5, $5, clock_timestamp()) \
             ON CONFLICT DO NOTHING RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(pattern)
        .bind(debit)
        .bind(credit)
        .bind(actor)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(id) = id else {
            return Ok(CreateRuleOutcome::Exists);
        };
        audit(
            &mut tx,
            actor,
            "posting_rule.created",
            id,
            json!({ "pattern": pattern, "debit": debit, "credit": credit }),
        )
        .await?;
        tx.commit().await?;
        let rule = self.get(id).await?.ok_or_else(missing)?;
        Ok(CreateRuleOutcome::Created(Box::new(rule)))
    }

    /// Approves or rejects a proposal, or retires an active rule. Approving retires an active rule with the same
    /// pattern.
    pub async fn decide(
        &self,
        id: Uuid,
        decision: Decision,
        actor: &str,
    ) -> Result<DecideOutcome, InfraError> {
        let mut tx = self.pool.begin().await?;
        let current: Option<(String, String, String, String)> = sqlx::query_as(
            "SELECT status, pattern, debit_account, credit_account FROM posting_rules WHERE id = $1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, pattern, debit, credit)) = current else {
            return Ok(DecideOutcome::NotFound);
        };
        let (expected, next, action) = match decision {
            Decision::Approve => ("proposed", "active", "posting_rule.approved"),
            Decision::Reject => ("proposed", "rejected", "posting_rule.rejected"),
            Decision::Retire => ("active", "retired", "posting_rule.retired"),
        };
        if status != expected {
            return Ok(DecideOutcome::WrongStatus(status));
        }
        if decision == Decision::Approve {
            let unusable = unusable_accounts(&mut tx, &[&debit, &credit]).await?;
            if !unusable.is_empty() {
                return Ok(DecideOutcome::UnusableAccounts(unusable));
            }
            let replaced: Option<Uuid> = sqlx::query_scalar(
                "UPDATE posting_rules SET status = 'retired', decided_by = $2, decided_at = clock_timestamp() \
                 WHERE pattern = $1 AND status = 'active' RETURNING id",
            )
            .bind(&pattern)
            .bind(actor)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(replaced) = replaced {
                audit(
                    &mut tx,
                    actor,
                    "posting_rule.retired",
                    replaced,
                    json!({ "pattern": pattern, "replaced_by": id }),
                )
                .await?;
            }
        }
        sqlx::query(
            "UPDATE posting_rules SET status = $2, decided_by = $3, decided_at = clock_timestamp() WHERE id = $1",
        )
        .bind(id)
        .bind(next)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
        audit(
            &mut tx,
            actor,
            action,
            id,
            json!({ "pattern": pattern, "debit": debit, "credit": credit }),
        )
        .await?;
        tx.commit().await?;
        let rule = self.get(id).await?.ok_or_else(missing)?;
        Ok(DecideOutcome::Decided(Box::new(rule)))
    }

    /// Lets the model learn from a posted entry and records new proposals. A pattern and accounts that a person has
    /// rejected or retired are not proposed again. Returns the number of new proposals.
    pub async fn learn(&self, entry_id: Uuid, actor: &str) -> Result<usize, InfraError> {
        let mut tx = self.pool.begin().await?;
        let current: Option<BookingRow> = sqlx::query_as(
            "SELECT counterparty, text, main_debit, main_credit, created_at, words FROM journal_entries \
             WHERE id = $1",
        )
        .bind(entry_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(current) = current else {
            return Ok(0);
        };
        let history: Vec<BookingRow> = sqlx::query_as(
            "SELECT counterparty, text, main_debit, main_credit, created_at, words FROM journal_entries \
             WHERE words && $1 ORDER BY created_at DESC, id LIMIT $2",
        )
        .bind(&current.words)
        .bind(HISTORY_LIMIT)
        .fetch_all(&mut *tx)
        .await?;
        let history: Vec<Observation> = history.into_iter().map(Observation::from).collect();
        let current = Observation::from(current);
        let rules = active_rules(&mut tx).await?;
        let mut added = 0;
        for proposal in propose(&current, &history, &rules) {
            if record(&mut tx, &proposal, &current, entry_id, actor).await? {
                added += 1;
            }
        }
        tx.commit().await?;
        Ok(added)
    }
}

/// Stores a proposal or updates the evidence of the open one. Returns whether it is new.
async fn record(
    conn: &mut PgConnection,
    proposal: &Proposal,
    current: &Observation,
    entry_id: Uuid,
    actor: &str,
) -> Result<bool, InfraError> {
    let support = i32::try_from(proposal.support).unwrap_or(i32::MAX);
    let total = i32::try_from(proposal.total).unwrap_or(i32::MAX);
    let existing: Vec<String> = sqlx::query_scalar(
        "SELECT status FROM posting_rules WHERE pattern = $1 AND debit_account = $2 AND credit_account = $3",
    )
    .bind(&proposal.pattern)
    .bind(&current.debit)
    .bind(&current.credit)
    .fetch_all(&mut *conn)
    .await?;
    if !existing.is_empty() {
        sqlx::query(
            "UPDATE posting_rules SET support = $4, total = $5 \
             WHERE pattern = $1 AND debit_account = $2 AND credit_account = $3 AND status = 'proposed'",
        )
        .bind(&proposal.pattern)
        .bind(&current.debit)
        .bind(&current.credit)
        .bind(support)
        .bind(total)
        .execute(&mut *conn)
        .await?;
        return Ok(false);
    }
    let id: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO posting_rules (id, pattern, debit_account, credit_account, origin, status, support, total, \
         created_by) VALUES ($1, $2, $3, $4, 'learned', 'proposed', $5, $6, $7) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(&proposal.pattern)
    .bind(&current.debit)
    .bind(&current.credit)
    .bind(support)
    .bind(total)
    .bind(actor)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(id) = id else {
        return Ok(false);
    };
    audit(
        conn,
        actor,
        "posting_rule.proposed",
        id,
        json!({
            "pattern": proposal.pattern,
            "debit": current.debit,
            "credit": current.credit,
            "support": support,
            "total": total,
            "posting": entry_id,
        }),
    )
    .await?;
    Ok(true)
}

#[derive(FromRow)]
struct BookingRow {
    counterparty: Option<String>,
    text: String,
    main_debit: String,
    main_credit: String,
    created_at: OffsetDateTime,
    words: Vec<String>,
}

impl From<BookingRow> for Observation {
    fn from(row: BookingRow) -> Self {
        Self {
            subject: Subject::new(row.counterparty.as_deref(), &row.text),
            debit: row.main_debit,
            credit: row.main_credit,
            recorded_at: row.created_at,
        }
    }
}

/// The rules the engine runs: active ones whose accounts can still be posted to.
pub(crate) async fn active_rules(conn: &mut PgConnection) -> Result<Vec<Rule>, InfraError> {
    let rows: Vec<(Uuid, String, String, String, String, OffsetDateTime)> = sqlx::query_as(
        "SELECT r.id, r.pattern, r.debit_account, r.credit_account, r.origin, r.decided_at \
         FROM posting_rules r \
         JOIN accounts d ON d.number = r.debit_account AND d.active \
         JOIN accounts c ON c.number = r.credit_account AND c.active \
         WHERE r.status = 'active'",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, pattern, debit, credit, origin, approved_at)| Rule {
            id,
            pattern,
            debit,
            credit,
            learned: origin == "learned",
            approved_at,
        })
        .collect())
}

/// Locks the accounts and returns those that do not exist or are inactive.
async fn unusable_accounts(
    conn: &mut PgConnection,
    numbers: &[&str],
) -> Result<Vec<String>, InfraError> {
    let usable: Vec<String> = sqlx::query_scalar(
        "SELECT number FROM accounts WHERE number = ANY($1) AND active ORDER BY number FOR SHARE",
    )
    .bind(numbers)
    .fetch_all(conn)
    .await?;
    Ok(numbers
        .iter()
        .filter(|number| !usable.iter().any(|u| u == *number))
        .map(|number| (*number).to_owned())
        .collect())
}

async fn audit(
    conn: &mut PgConnection,
    actor: &str,
    action: &str,
    id: Uuid,
    payload: serde_json::Value,
) -> Result<(), InfraError> {
    AuditLog::append_in(
        conn,
        NewAuditEntry::new(actor, action)
            .entity("posting_rule", id.to_string())
            .payload(payload),
    )
    .await?;
    Ok(())
}

fn missing() -> InfraError {
    InfraError::Corrupt("a posting rule disappeared".to_owned())
}
