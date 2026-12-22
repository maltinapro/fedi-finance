//! The journal (E06-02): double-entry postings. Entries are only ever added, never changed or deleted (GoBD).

use std::collections::HashMap;

use fedifinance_domain::{
    audit::NewAuditEntry,
    classification::{Subject, classify},
    posting::{Line, fiscal_period, format_cents, main_accounts},
};
use serde_json::json;
use sqlx::{FromRow, PgPool};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    InfraError,
    audit::AuditLog,
    masterdata::{COMPANY_ID, EntityType, lock_key},
    posting_rules::active_rules,
};

/// An entry to post. The lines must already satisfy `fedifinance_domain::posting::check_entry`.
#[derive(Debug, Clone)]
pub struct NewEntry {
    pub booking_date: Date,
    pub reference: String,
    pub text: String,
    pub counterparty: Option<String>,
    pub lines: Vec<Line>,
}

/// An entry of the journal with its lines.
#[derive(Debug, Clone)]
pub struct StoredEntry {
    pub header: EntryHeader,
    pub lines: Vec<StoredLine>,
}

#[derive(Debug, Clone, FromRow)]
pub struct EntryHeader {
    pub id: Uuid,
    pub fiscal_year: i32,
    pub period: i32,
    /// Sequential number within the fiscal year, without gaps.
    pub number: i64,
    pub booking_date: Date,
    pub reference: String,
    pub text: String,
    pub counterparty: Option<String>,
    /// The rule that applied when the entry was posted, and whether it was followed.
    pub rule_id: Option<Uuid>,
    pub rule_followed: Option<bool>,
    pub created_by: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, FromRow)]
pub struct StoredLine {
    pub entry_id: Uuid,
    pub account: String,
    pub account_name: String,
    pub side: String,
    pub amount_cents: i64,
}

#[derive(Debug, Clone, Default)]
pub struct EntryFilter {
    pub fiscal_year: Option<i32>,
    pub period: Option<u8>,
    /// Only entries with a line on this account.
    pub account: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PostOutcome {
    Posted(Box<StoredEntry>),
    /// Accounts that do not exist or are inactive; nothing was posted.
    UnusableAccounts(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Postings {
    pool: PgPool,
}

impl Postings {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Posts an entry: assigns the next number of the fiscal year, records the rule that applied and writes the audit
    /// log, all in one transaction.
    pub async fn post(&self, entry: &NewEntry, actor: &str) -> Result<PostOutcome, InfraError> {
        let Some((main_debit, main_credit)) = main_accounts(&entry.lines) else {
            return Err(InfraError::Corrupt(
                "an entry needs a debit and a credit line".to_owned(),
            ));
        };
        let mut tx = self.pool.begin().await?;
        // Shared with other postings, exclusive for company updates: the fiscal year cannot change under this entry.
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1, 0))")
            .bind(lock_key(EntityType::Company, COMPANY_ID))
            .execute(&mut *tx)
            .await?;
        let start_month: Option<i32> = sqlx::query_scalar(
            "SELECT (data->>'fiscal_year_start_month')::int FROM masterdata_versions \
             WHERE entity_type = $1 AND entity_id = $2 AND valid_to IS NULL",
        )
        .bind(EntityType::Company.as_str())
        .bind(COMPANY_ID)
        .fetch_optional(&mut *tx)
        .await?
        .flatten();
        // Without company data (the API requires it) the fiscal year is the calendar year.
        let start_month = start_month.and_then(|m| u8::try_from(m).ok()).unwrap_or(1);
        let period = fiscal_period(entry.booking_date, start_month);
        let mut accounts: Vec<&str> = entry.lines.iter().map(|l| l.account.as_str()).collect();
        accounts.sort_unstable();
        accounts.dedup();
        // The lock keeps the accounts as they are (type, active) until the entry is committed.
        let usable: Vec<String> = sqlx::query_scalar(
            "SELECT number FROM accounts WHERE number = ANY($1) AND active ORDER BY number FOR SHARE",
        )
        .bind(&accounts)
        .fetch_all(&mut *tx)
        .await?;
        let unusable: Vec<String> = accounts
            .iter()
            .filter(|account| !usable.iter().any(|u| u == *account))
            .map(|account| (*account).to_owned())
            .collect();
        if !unusable.is_empty() {
            return Ok(PostOutcome::UnusableAccounts(unusable));
        }

        // Serialises the numbering of one fiscal year, so that the numbers have no gaps.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('postings:number', $1))")
            .bind(i64::from(period.year))
            .execute(&mut *tx)
            .await?;
        let number: i64 = sqlx::query_scalar(
            "SELECT coalesce(max(number), 0) + 1 FROM journal_entries WHERE fiscal_year = $1",
        )
        .bind(period.year)
        .fetch_one(&mut *tx)
        .await?;

        let subject = Subject::new(entry.counterparty.as_deref(), &entry.text);
        let rules = active_rules(&mut tx).await?;
        let rule = classify(&rules, &subject);
        let rule_id = rule.map(|rule| rule.id);
        let followed = rule.map(|rule| rule.debit == main_debit && rule.credit == main_credit);
        let words: Vec<&str> = subject.words().into_iter().collect();

        let id = Uuid::new_v4();
        let header: EntryHeader = sqlx::query_as(
            "INSERT INTO journal_entries (id, fiscal_year, period, number, booking_date, reference, text, \
             counterparty, line_count, main_debit, main_credit, words, rule_id, rule_followed, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) \
             RETURNING id, fiscal_year, period, number, booking_date, reference, text, counterparty, rule_id, \
             rule_followed, created_by, created_at",
        )
        .bind(id)
        .bind(period.year)
        .bind(i32::from(period.period))
        .bind(number)
        .bind(entry.booking_date)
        .bind(&entry.reference)
        .bind(&entry.text)
        .bind(&entry.counterparty)
        .bind(i32::try_from(entry.lines.len()).unwrap_or(i32::MAX))
        .bind(main_debit)
        .bind(main_credit)
        .bind(&words)
        .bind(rule_id)
        .bind(followed)
        .bind(actor)
        .fetch_one(&mut *tx)
        .await?;

        let line_accounts: Vec<&str> = entry.lines.iter().map(|l| l.account.as_str()).collect();
        let sides: Vec<&str> = entry.lines.iter().map(|l| l.side.as_str()).collect();
        let amounts: Vec<i64> = entry.lines.iter().map(|l| l.cents).collect();
        sqlx::query(
            "INSERT INTO journal_lines (entry_id, position, account, side, amount_cents) \
             SELECT $1, position, account, side, amount_cents \
             FROM UNNEST($2::text[], $3::text[], $4::bigint[]) WITH ORDINALITY \
             AS l(account, side, amount_cents, position)",
        )
        .bind(id)
        .bind(&line_accounts)
        .bind(&sides)
        .bind(&amounts)
        .execute(&mut *tx)
        .await?;

        AuditLog::append_in(
            &mut tx,
            NewAuditEntry::new(actor, "posting.created")
                .entity("posting", id.to_string())
                .payload(json!({
                    "fiscal_year": header.fiscal_year,
                    "period": header.period,
                    "number": header.number,
                    "booking_date": header.booking_date.to_string(),
                    "reference": header.reference,
                    "text": header.text,
                    "counterparty": header.counterparty,
                    "lines": entry.lines.iter().map(line_json).collect::<Vec<_>>(),
                    "rule_id": rule_id,
                    "rule_followed": followed,
                })),
        )
        .await?;
        let lines = lines_of(&mut tx, &[id]).await?;
        tx.commit().await?;
        Ok(PostOutcome::Posted(Box::new(StoredEntry { header, lines })))
    }

    /// One page of the journal, newest number of the newest fiscal year first, and the number of matches.
    pub async fn list(
        &self,
        filter: &EntryFilter,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<StoredEntry>, u64), InfraError> {
        let period = filter.period.map(i32::from);
        let mut tx = self.pool.begin().await?;
        let headers: Vec<EntryHeader> = sqlx::query_as(
            "SELECT id, fiscal_year, period, number, booking_date, reference, text, counterparty, rule_id, \
             rule_followed, created_by, created_at FROM journal_entries e \
             WHERE ($1::int IS NULL OR fiscal_year = $1) \
               AND ($2::int IS NULL OR period = $2) \
               AND ($3::text IS NULL OR EXISTS (SELECT 1 FROM journal_lines l WHERE l.entry_id = e.id AND l.account = $3)) \
             ORDER BY fiscal_year DESC, number DESC LIMIT $4 OFFSET $5",
        )
        .bind(filter.fiscal_year)
        .bind(period)
        .bind(&filter.account)
        .bind(limit)
        .bind(offset)
        .fetch_all(&mut *tx)
        .await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM journal_entries e \
             WHERE ($1::int IS NULL OR fiscal_year = $1) \
               AND ($2::int IS NULL OR period = $2) \
               AND ($3::text IS NULL OR EXISTS (SELECT 1 FROM journal_lines l WHERE l.entry_id = e.id AND l.account = $3))",
        )
        .bind(filter.fiscal_year)
        .bind(period)
        .bind(&filter.account)
        .fetch_one(&mut *tx)
        .await?;
        let ids: Vec<Uuid> = headers.iter().map(|header| header.id).collect();
        let mut lines: HashMap<Uuid, Vec<StoredLine>> = HashMap::new();
        for line in lines_of(&mut tx, &ids).await? {
            lines.entry(line.entry_id).or_default().push(line);
        }
        tx.commit().await?;
        let entries = headers
            .into_iter()
            .map(|header| StoredEntry {
                lines: lines.remove(&header.id).unwrap_or_default(),
                header,
            })
            .collect();
        Ok((entries, u64::try_from(total).unwrap_or_default()))
    }
}

async fn lines_of(
    conn: &mut sqlx::PgConnection,
    ids: &[Uuid],
) -> Result<Vec<StoredLine>, InfraError> {
    Ok(sqlx::query_as(
        "SELECT l.entry_id, l.account, a.name AS account_name, l.side, l.amount_cents \
         FROM journal_lines l JOIN accounts a ON a.number = l.account \
         WHERE l.entry_id = ANY($1) ORDER BY l.entry_id, l.position",
    )
    .bind(ids)
    .fetch_all(conn)
    .await?)
}

fn line_json(line: &Line) -> serde_json::Value {
    json!({ "account": line.account, "side": line.side.as_str(), "amount": format_cents(line.cents) })
}
