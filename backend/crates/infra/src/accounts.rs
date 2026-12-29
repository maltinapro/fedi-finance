//! The chart of accounts (E06-01): the accounts of a tenant, imported from a bundled standard chart (SKR03/SKR04)
//! or created by hand. Accounts are never deleted; the number, the origin and the creator never change.

use fedifinance_domain::{
    accounts::{AccountType, StandardChart},
    audit::NewAuditEntry,
};
use serde_json::json;
use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;

use crate::{InfraError, audit::AuditLog};

/// One account as stored.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct StoredAccount {
    pub number: String,
    pub name: String,
    pub account_type: String,
    pub chart: Option<String>,
    pub active: bool,
    pub created_by: String,
    pub created_at: OffsetDateTime,
    pub updated_by: String,
    pub updated_at: OffsetDateTime,
}

impl StoredAccount {
    /// The type of the account; the database only holds the known codes.
    pub fn kind(&self) -> Result<AccountType, InfraError> {
        AccountType::from_name(&self.account_type).ok_or_else(|| {
            InfraError::Corrupt(format!(
                "account {} has the unknown type {}",
                self.number, self.account_type
            ))
        })
    }
}

/// The editable part of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountChange {
    pub name: String,
    pub account_type: AccountType,
    pub active: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AccountFilter {
    /// Matches the account number (prefix) or a part of the name, ignoring case.
    pub search: Option<String>,
    pub account_type: Option<AccountType>,
    pub include_inactive: bool,
}

/// The outcome of importing a standard chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportOutcome {
    /// The accounts that were added and the number of those that already existed (and were left as they are).
    Imported { added: u64, skipped: u64 },
    /// Accounts of the other standard chart exist; the two charts are never mixed.
    OtherChart(StandardChart),
}

/// The outcome of resetting the chart of accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResetOutcome {
    /// All accounts were deleted (the number can be 0 if there were none).
    Deleted(u64),
    /// Accounts are used in postings; they are never deleted then.
    InUse,
}

/// Result of an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Updated {
    /// The account after the change (unchanged accounts are returned as they are, without an audit entry).
    Account(StoredAccount),
    NotFound,
    /// The account has postings, so its type cannot change.
    TypeLocked,
}

#[derive(Debug, Clone)]
pub struct Accounts {
    pool: PgPool,
}

impl Accounts {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// One page of accounts ordered by number, and the total number of matches.
    pub async fn list(
        &self,
        filter: &AccountFilter,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<StoredAccount>, u64), InfraError> {
        let pattern = filter
            .search
            .as_deref()
            .map(|term| format!("%{}%", escape_like(&term.to_lowercase())));
        let prefix = filter
            .search
            .as_deref()
            .map(|term| format!("{}%", escape_like(term)));
        let kind = filter.account_type.map(AccountType::as_str);
        let items = sqlx::query_as(
            "SELECT number, name, account_type, chart, active, created_by, created_at, updated_by, updated_at \
             FROM accounts \
             WHERE ($1::text IS NULL OR number LIKE $2 OR lower(name) LIKE $1) \
               AND ($3::text IS NULL OR account_type = $3) \
               AND ($4 OR active) \
             ORDER BY number LIMIT $5 OFFSET $6",
        )
        .bind(&pattern)
        .bind(&prefix)
        .bind(kind)
        .bind(filter.include_inactive)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM accounts \
             WHERE ($1::text IS NULL OR number LIKE $2 OR lower(name) LIKE $1) \
               AND ($3::text IS NULL OR account_type = $3) \
               AND ($4 OR active)",
        )
        .bind(&pattern)
        .bind(&prefix)
        .bind(kind)
        .bind(filter.include_inactive)
        .fetch_one(&self.pool)
        .await?;
        Ok((items, u64::try_from(total).unwrap_or_default()))
    }

    pub async fn get(&self, number: &str) -> Result<Option<StoredAccount>, InfraError> {
        Ok(sqlx::query_as(
            "SELECT number, name, account_type, chart, active, created_by, created_at, updated_by, updated_at \
             FROM accounts WHERE number = $1",
        )
        .bind(number)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Creates a custom account. Returns `None` if the number is taken.
    pub async fn create(
        &self,
        number: &str,
        name: &str,
        account_type: AccountType,
        actor: &str,
    ) -> Result<Option<StoredAccount>, InfraError> {
        let mut tx = self.pool.begin().await?;
        let created: Option<StoredAccount> = sqlx::query_as(
            "INSERT INTO accounts (number, name, account_type, created_by, updated_by) \
             VALUES ($1, $2, $3, $4, $4) ON CONFLICT (number) DO NOTHING \
             RETURNING number, name, account_type, chart, active, created_by, created_at, updated_by, updated_at",
        )
        .bind(number)
        .bind(name)
        .bind(account_type.as_str())
        .bind(actor)
        .fetch_optional(&mut *tx)
        .await?;
        if created.is_some() {
            AuditLog::append_in(
                &mut tx,
                NewAuditEntry::new(actor, "account.created")
                    .entity("account", number)
                    .payload(json!({
                        "name": name,
                        "type": account_type.as_str(),
                    })),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(created)
    }

    /// Changes name, type and active flag of an account. Nothing is written (and nothing audited) if nothing changes.
    pub async fn update(
        &self,
        number: &str,
        change: &AccountChange,
        actor: &str,
    ) -> Result<Updated, InfraError> {
        let mut tx = self.pool.begin().await?;
        let current: Option<StoredAccount> = sqlx::query_as(
            "SELECT number, name, account_type, chart, active, created_by, created_at, updated_by, updated_at \
             FROM accounts WHERE number = $1 FOR UPDATE",
        )
        .bind(number)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(current) = current else {
            return Ok(Updated::NotFound);
        };
        if current.name == change.name
            && current.account_type == change.account_type.as_str()
            && current.active == change.active
        {
            return Ok(Updated::Account(current));
        }
        if current.account_type != change.account_type.as_str() {
            let posted: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM journal_lines WHERE account = $1)",
            )
            .bind(number)
            .fetch_one(&mut *tx)
            .await?;
            if posted {
                return Ok(Updated::TypeLocked);
            }
        }
        let updated: StoredAccount = sqlx::query_as(
            "UPDATE accounts SET name = $2, account_type = $3, active = $4, updated_by = $5, \
             updated_at = clock_timestamp() WHERE number = $1 \
             RETURNING number, name, account_type, chart, active, created_by, created_at, updated_by, updated_at",
        )
        .bind(number)
        .bind(&change.name)
        .bind(change.account_type.as_str())
        .bind(change.active)
        .bind(actor)
        .fetch_one(&mut *tx)
        .await?;
        AuditLog::append_in(
            &mut tx,
            NewAuditEntry::new(actor, "account.updated")
                .entity("account", number)
                .payload(json!({
                    "from": {
                        "name": current.name,
                        "type": current.account_type,
                        "active": current.active,
                    },
                    "to": {
                        "name": updated.name,
                        "type": updated.account_type,
                        "active": updated.active,
                    },
                })),
        )
        .await?;
        tx.commit().await?;
        Ok(Updated::Account(updated))
    }

    /// Adds the accounts of a standard chart that do not exist yet; existing accounts are left untouched, so the
    /// import can be repeated. Refused while accounts of the other standard chart exist.
    pub async fn import_standard(
        &self,
        chart: StandardChart,
        actor: &str,
    ) -> Result<ImportOutcome, InfraError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('accounts:import', 0))")
            .execute(&mut *tx)
            .await?;
        let other = chart.other();
        let other_exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM accounts WHERE chart = $1)")
                .bind(other.as_str())
                .fetch_one(&mut *tx)
                .await?;
        if other_exists {
            return Ok(ImportOutcome::OtherChart(other));
        }
        let accounts = chart.accounts();
        let numbers: Vec<&str> = accounts.iter().map(|a| a.number).collect();
        let names: Vec<&str> = accounts.iter().map(|a| a.name).collect();
        let types: Vec<&str> = accounts.iter().map(|a| a.account_type.as_str()).collect();
        let added = sqlx::query(
            "INSERT INTO accounts (number, name, account_type, chart, created_by, updated_by) \
             SELECT n, m, t, $4, $5, $5 FROM UNNEST($1::text[], $2::text[], $3::text[]) AS a(n, m, t) \
             ON CONFLICT (number) DO NOTHING",
        )
        .bind(&numbers)
        .bind(&names)
        .bind(&types)
        .bind(chart.as_str())
        .bind(actor)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        let skipped = (accounts.len() as u64).saturating_sub(added);
        AuditLog::append_in(
            &mut tx,
            NewAuditEntry::new(actor, "account.chart_imported")
                .entity("chart", chart.as_str())
                .payload(json!({
                    "chart": chart.as_str(),
                    "added": added,
                    "skipped": skipped,
                })),
        )
        .await?;
        tx.commit().await?;
        Ok(ImportOutcome::Imported { added, skipped })
    }

    /// Deletes all accounts so that another chart can be imported (for example after a wrong import). Only possible
    /// while no account is used in a posting: the database trigger enforces this as well (migration `0014`).
    pub async fn reset(&self, actor: &str) -> Result<ResetOutcome, InfraError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('accounts:import', 0))")
            .execute(&mut *tx)
            .await?;
        let in_use: bool = sqlx::query_scalar("SELECT accounts_in_use()")
            .fetch_one(&mut *tx)
            .await?;
        if in_use {
            return Ok(ResetOutcome::InUse);
        }
        let charts: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT chart FROM accounts WHERE chart IS NOT NULL ORDER BY chart",
        )
        .fetch_all(&mut *tx)
        .await?;
        // The rules of the classification refer to the accounts and go with them.
        let rules: i64 = sqlx::query_scalar("SELECT count(*) FROM posting_rules")
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("SELECT set_config('fedifinance.account_reset', 'on', true)")
            .execute(&mut *tx)
            .await?;
        let deleted = sqlx::query("DELETE FROM accounts")
            .execute(&mut *tx)
            .await?
            .rows_affected();
        AuditLog::append_in(
            &mut tx,
            NewAuditEntry::new(actor, "account.chart_reset")
                .entity("chart", "all")
                .payload(json!({ "deleted": deleted, "charts": charts, "rules": rules })),
        )
        .await?;
        tx.commit().await?;
        Ok(ResetOutcome::Deleted(deleted))
    }
}

/// Escapes the wildcards of `LIKE` (default escape character `\`).
fn escape_like(term: &str) -> String {
    let mut escaped = String::with_capacity(term.len());
    for c in term.chars() {
        if matches!(c, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}
