//! Notifications (E04-14). Other modules create them through [`Notifications::create`] (no HTTP involved); users
//! list them, with the read state kept per user. Old notifications are purged to limit what is stored.

use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::InfraError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNotification {
    /// Machine-readable type, e.g. `vat_check.invalid`; the UI maps it to a text and an icon.
    pub kind: String,
    pub title: String,
    pub entity_type: Option<String>,
    pub entity_id: Option<String>,
    /// Only users holding this role see the notification; `None` for every signed-in user.
    pub recipient_role: Option<String>,
}

impl NewNotification {
    pub fn new(kind: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            title: title.into(),
            entity_type: None,
            entity_id: None,
            recipient_role: None,
        }
    }

    pub fn entity(mut self, entity_type: impl Into<String>, entity_id: impl Into<String>) -> Self {
        self.entity_type = Some(entity_type.into());
        self.entity_id = Some(entity_id.into());
        self
    }

    pub fn for_role(mut self, role: impl Into<String>) -> Self {
        self.recipient_role = Some(role.into());
        self
    }
}

/// A notification as one user sees it.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Notification {
    pub id: Uuid,
    pub kind: String,
    pub title: String,
    pub entity_type: Option<String>,
    pub entity_id: Option<String>,
    pub created_at: OffsetDateTime,
    pub read: bool,
}

/// Notifications older than this are removed when a new one is created (data minimisation).
pub const RETENTION_DAYS: i64 = 180;

#[derive(Debug, Clone)]
pub struct Notifications {
    pool: PgPool,
}

impl Notifications {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn create(&self, notification: &NewNotification) -> Result<Uuid, InfraError> {
        let id = sqlx::query_scalar(
            "INSERT INTO notifications (kind, title, entity_type, entity_id, recipient_role) \
             VALUES ($1, $2, $3, $4, $5) RETURNING id",
        )
        .bind(&notification.kind)
        .bind(&notification.title)
        .bind(&notification.entity_type)
        .bind(&notification.entity_id)
        .bind(&notification.recipient_role)
        .fetch_one(&self.pool)
        .await?;
        self.purge_before(OffsetDateTime::now_utc() - time::Duration::days(RETENTION_DAYS))
            .await?;
        Ok(id)
    }

    /// One page of the notifications visible to `subject` with `roles`, newest first, the total number and the
    /// number of unread ones.
    pub async fn list(
        &self,
        subject: &str,
        roles: &[String],
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Notification>, u64, u64), InfraError> {
        let items = sqlx::query_as(
            "SELECT n.id, n.kind, n.title, n.entity_type, n.entity_id, n.created_at, \
                    (r.notification_id IS NOT NULL) AS read \
             FROM notifications n \
             LEFT JOIN notification_reads r ON r.notification_id = n.id AND r.subject = $1 \
             WHERE n.recipient_role IS NULL OR n.recipient_role = ANY($2) \
             ORDER BY n.created_at DESC, n.id LIMIT $3 OFFSET $4",
        )
        .bind(subject)
        .bind(roles)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let (total, unread): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE r.notification_id IS NULL) \
             FROM notifications n \
             LEFT JOIN notification_reads r ON r.notification_id = n.id AND r.subject = $1 \
             WHERE n.recipient_role IS NULL OR n.recipient_role = ANY($2)",
        )
        .bind(subject)
        .bind(roles)
        .fetch_one(&self.pool)
        .await?;
        Ok((
            items,
            u64::try_from(total).unwrap_or_default(),
            u64::try_from(unread).unwrap_or_default(),
        ))
    }

    /// Number of unread notifications of `subject`.
    pub async fn unread(&self, subject: &str, roles: &[String]) -> Result<u64, InfraError> {
        let unread: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM notifications n \
             WHERE (n.recipient_role IS NULL OR n.recipient_role = ANY($2)) \
               AND NOT EXISTS (SELECT 1 FROM notification_reads r \
                               WHERE r.notification_id = n.id AND r.subject = $1)",
        )
        .bind(subject)
        .bind(roles)
        .fetch_one(&self.pool)
        .await?;
        Ok(u64::try_from(unread).unwrap_or_default())
    }

    /// Marks one notification as read; `false` if `subject` cannot see it (or it does not exist).
    pub async fn mark_read(
        &self,
        subject: &str,
        roles: &[String],
        id: Uuid,
    ) -> Result<bool, InfraError> {
        let visible: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM notifications WHERE id = $1 \
               AND (recipient_role IS NULL OR recipient_role = ANY($2))",
        )
        .bind(id)
        .bind(roles)
        .fetch_optional(&self.pool)
        .await?;
        if visible.is_none() {
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO notification_reads (notification_id, subject) VALUES ($1, $2) \
             ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(subject)
        .execute(&self.pool)
        .await?;
        Ok(true)
    }

    /// Marks everything visible to `subject` as read and returns how many notifications changed.
    pub async fn mark_all_read(&self, subject: &str, roles: &[String]) -> Result<u64, InfraError> {
        let result = sqlx::query(
            "INSERT INTO notification_reads (notification_id, subject) \
             SELECT n.id, $1 FROM notifications n \
             WHERE n.recipient_role IS NULL OR n.recipient_role = ANY($2) \
             ON CONFLICT DO NOTHING",
        )
        .bind(subject)
        .bind(roles)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    /// Deletes notifications created before `before` (with their read marks) and returns how many were removed.
    pub async fn purge_before(&self, before: OffsetDateTime) -> Result<u64, InfraError> {
        let result = sqlx::query("DELETE FROM notifications WHERE created_at < $1")
            .bind(before)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }
}
