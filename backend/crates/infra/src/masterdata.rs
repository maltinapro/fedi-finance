//! Persistence of versioned master data (E04-05): company, business partners and articles.
//!
//! All three share the table `masterdata_versions`. A change never updates a row in place: the current version is
//! closed (`valid_to`) and a new one is inserted, in one transaction together with its audit log entry. Versions can
//! be read as of any point in time, so a document can use the master data valid on its document date.

use fedifinance_domain::audit::NewAuditEntry;
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{InfraError, audit::AuditLog};

/// Id of the one company of a tenant (a singleton, enforced by the table).
pub const COMPANY_ID: Uuid = Uuid::nil();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityType {
    Company,
    Partner,
    Article,
}

impl EntityType {
    pub const fn as_str(self) -> &'static str {
        match self {
            EntityType::Company => "company",
            EntityType::Partner => "partner",
            EntityType::Article => "article",
        }
    }
}

/// The content of a new version, prepared by the caller.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Display name and sort key.
    pub title: String,
    /// Searchable text; stored as is and matched case-insensitively, so pass it in lower case.
    pub search: String,
    pub archived: bool,
    pub data: Value,
}

/// A stored version of an entity.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Version {
    pub entity_id: Uuid,
    pub version: i32,
    pub valid_from: OffsetDateTime,
    /// `None` for the current version.
    pub valid_to: Option<OffsetDateTime>,
    pub changed_by: String,
    pub title: String,
    pub archived: bool,
    pub data: Value,
}

/// Outcome of [`MasterData::save`].
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub version: Version,
    /// `false` if the content equals the current version, so no new version was created.
    pub changed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ListFilter {
    /// Matches the (lower-case) search text of the current version.
    pub search: Option<String>,
    /// Only entities whose data has this boolean property set to `true` (e.g. `customer`).
    pub flag: Option<String>,
    /// Only entities whose data has this text property (name, value), e.g. `("source", "federated")`.
    pub property: Option<(String, String)>,
    pub include_archived: bool,
}

/// The advisory lock that serialises writers of one entity.
pub(crate) fn lock_key(entity_type: EntityType, id: Uuid) -> String {
    format!("{}:{id}", entity_type.as_str())
}

#[derive(Debug, Clone)]
pub struct MasterData {
    pool: PgPool,
}

impl MasterData {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Writes `snapshot` as the new current version of the entity. Without a current version the entity is created
    /// if `create_if_missing` is set (version 1), otherwise `None` is returned. Writing the content of the current
    /// version again changes nothing.
    pub async fn save(
        &self,
        entity_type: EntityType,
        id: Uuid,
        snapshot: &Snapshot,
        actor: &str,
        create_if_missing: bool,
    ) -> Result<Option<Saved>, InfraError> {
        self.update(entity_type, id, actor, create_if_missing, |_| {
            Ok::<_, InfraError>(snapshot.clone())
        })
        .await
    }

    /// Like [`save`](Self::save), but the new snapshot is derived from the current version (`None` if there is none)
    /// while the entity is locked, so that concurrent writers cannot overwrite each other's changes in between.
    pub async fn update<E, F>(
        &self,
        entity_type: EntityType,
        id: Uuid,
        actor: &str,
        create_if_missing: bool,
        derive: F,
    ) -> Result<Option<Saved>, E>
    where
        E: From<InfraError>,
        F: FnOnce(Option<&Version>) -> Result<Snapshot, E>,
    {
        self.write(entity_type, id, actor, create_if_missing, |current, _| {
            derive(current)
        })
        .await
    }

    /// Like [`update`](Self::update) for the company, which is created if missing; `derive` also learns whether
    /// anything has been posted. Posting holds the company lock in shared mode, so the answer stays true until the new
    /// version is committed.
    pub async fn update_company<E, F>(&self, actor: &str, derive: F) -> Result<Option<Saved>, E>
    where
        E: From<InfraError>,
        F: FnOnce(Option<&Version>, bool) -> Result<Snapshot, E>,
    {
        self.write(EntityType::Company, COMPANY_ID, actor, true, derive)
            .await
    }

    async fn write<E, F>(
        &self,
        entity_type: EntityType,
        id: Uuid,
        actor: &str,
        create_if_missing: bool,
        derive: F,
    ) -> Result<Option<Saved>, E>
    where
        E: From<InfraError>,
        F: FnOnce(Option<&Version>, bool) -> Result<Snapshot, E>,
    {
        let kind = entity_type.as_str();
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        // Serialise writers per entity. Locking the current row would not do: once the first writer closes it, the
        // others no longer find a row matching `valid_to IS NULL` and would mistake the entity for missing.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(lock_key(entity_type, id))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        let current: Option<Version> = sqlx::query_as(
            "SELECT entity_id, version, valid_from, valid_to, changed_by, title, archived, data \
             FROM masterdata_versions \
             WHERE entity_type = $1 AND entity_id = $2 AND valid_to IS NULL",
        )
        .bind(kind)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        if current.is_none() && !create_if_missing {
            return Ok(None);
        }
        let posted: bool = entity_type == EntityType::Company
            && sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM journal_entries)")
                .fetch_one(&mut *tx)
                .await
                .map_err(InfraError::from)?;
        let snapshot = &derive(current.as_ref(), posted)?;
        let (next, action) = match &current {
            None => (1, format!("{kind}.created")),
            Some(current)
                if current.data == snapshot.data && current.archived == snapshot.archived =>
            {
                return Ok(Some(Saved {
                    version: current.clone(),
                    changed: false,
                }));
            }
            Some(current) => {
                let action = match (current.archived, snapshot.archived) {
                    (false, true) => format!("{kind}.archived"),
                    (true, false) => format!("{kind}.restored"),
                    _ => format!("{kind}.updated"),
                };
                (current.version + 1, action)
            }
        };

        // Not `now()`: that is the start of the transaction, which for a writer that waited for the lock lies before
        // the previous version began.
        let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        if current.is_some() {
            sqlx::query(
                "UPDATE masterdata_versions SET valid_to = $3 \
                 WHERE entity_type = $1 AND entity_id = $2 AND valid_to IS NULL",
            )
            .bind(kind)
            .bind(id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        sqlx::query(
            "INSERT INTO masterdata_versions \
             (entity_type, entity_id, version, valid_from, changed_by, title, search, archived, data) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(kind)
        .bind(id)
        .bind(next)
        .bind(now)
        .bind(actor)
        .bind(&snapshot.title)
        .bind(&snapshot.search)
        .bind(snapshot.archived)
        .bind(&snapshot.data)
        .execute(&mut *tx)
        .await.map_err(InfraError::from)?;
        // Personal data stays out of the audit log: it records who changed which entity, not the content.
        AuditLog::append_in(
            &mut tx,
            NewAuditEntry::new(actor, action)
                .entity(kind, id.to_string())
                .payload(json!({ "version": next })),
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(Some(Saved {
            version: Version {
                entity_id: id,
                version: next,
                valid_from: now,
                valid_to: None,
                changed_by: actor.to_owned(),
                title: snapshot.title.clone(),
                archived: snapshot.archived,
                data: snapshot.data.clone(),
            },
            changed: true,
        }))
    }

    /// The current version, or the version that was valid at `as_of`.
    pub async fn get(
        &self,
        entity_type: EntityType,
        id: Uuid,
        as_of: Option<OffsetDateTime>,
    ) -> Result<Option<Version>, InfraError> {
        let version = sqlx::query_as(
            "SELECT entity_id, version, valid_from, valid_to, changed_by, title, archived, data \
             FROM masterdata_versions \
             WHERE entity_type = $1 AND entity_id = $2 \
               AND (($3::timestamptz IS NULL AND valid_to IS NULL) \
                    OR ($3::timestamptz IS NOT NULL AND valid_from <= $3 \
                        AND (valid_to IS NULL OR valid_to > $3)))",
        )
        .bind(entity_type.as_str())
        .bind(id)
        .bind(as_of)
        .fetch_optional(&self.pool)
        .await?;
        Ok(version)
    }

    /// All versions of an entity, newest first; empty if the entity does not exist.
    pub async fn history(
        &self,
        entity_type: EntityType,
        id: Uuid,
    ) -> Result<Vec<Version>, InfraError> {
        let versions = sqlx::query_as(
            "SELECT entity_id, version, valid_from, valid_to, changed_by, title, archived, data \
             FROM masterdata_versions WHERE entity_type = $1 AND entity_id = $2 ORDER BY version DESC",
        )
        .bind(entity_type.as_str())
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        Ok(versions)
    }

    /// All current versions of a type, archived ones included, ordered by title (for duplicate detection).
    pub async fn list_all(&self, entity_type: EntityType) -> Result<Vec<Version>, InfraError> {
        let items = sqlx::query_as(
            "SELECT entity_id, version, valid_from, valid_to, changed_by, title, archived, data \
             FROM masterdata_versions WHERE entity_type = $1 AND valid_to IS NULL \
             ORDER BY lower(title), entity_id",
        )
        .bind(entity_type.as_str())
        .fetch_all(&self.pool)
        .await?;
        Ok(items)
    }

    /// One page of the current versions ordered by title, and the total number of matches.
    pub async fn list(
        &self,
        entity_type: EntityType,
        filter: &ListFilter,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Version>, u64), InfraError> {
        let pattern = filter
            .search
            .as_deref()
            .map(|term| format!("%{}%", escape_like(term)));
        let property = filter.property.as_ref();
        let items = sqlx::query_as(
            "SELECT entity_id, version, valid_from, valid_to, changed_by, title, archived, data \
             FROM masterdata_versions \
             WHERE entity_type = $1 AND valid_to IS NULL \
               AND ($2::text IS NULL OR search LIKE $2) \
               AND ($3::text IS NULL OR data->$3 = 'true'::jsonb) \
               AND ($4::text IS NULL OR data->>$4 = $5) \
               AND ($6 OR NOT archived) \
             ORDER BY lower(title), entity_id LIMIT $7 OFFSET $8",
        )
        .bind(entity_type.as_str())
        .bind(&pattern)
        .bind(&filter.flag)
        .bind(property.map(|(name, _)| name))
        .bind(property.map(|(_, value)| value))
        .bind(filter.include_archived)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM masterdata_versions \
             WHERE entity_type = $1 AND valid_to IS NULL \
               AND ($2::text IS NULL OR search LIKE $2) \
               AND ($3::text IS NULL OR data->$3 = 'true'::jsonb) \
               AND ($4::text IS NULL OR data->>$4 = $5) \
               AND ($6 OR NOT archived)",
        )
        .bind(entity_type.as_str())
        .bind(&pattern)
        .bind(&filter.flag)
        .bind(property.map(|(name, _)| name))
        .bind(property.map(|(_, value)| value))
        .bind(filter.include_archived)
        .fetch_one(&self.pool)
        .await?;
        Ok((items, u64::try_from(total).unwrap_or_default()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_wildcards_are_escaped() {
        assert_eq!(escape_like(r"100%_a\b"), r"100\%\_a\\b");
        assert_eq!(escape_like("plain"), "plain");
    }
}
