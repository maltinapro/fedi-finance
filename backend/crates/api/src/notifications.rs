//! Notifications of the signed-in user (E04-14): list with the number of unread ones, mark as read. Every signed-in
//! user sees the notifications meant for everyone or for one of their roles; the read state is per user. Other
//! modules create notifications through `fedifinance_infra::notifications::Notifications`, not over HTTP.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use fedifinance_infra::notifications::{Notification as Stored, Notifications};
use serde::Serialize;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, Problem},
    extract::ApiQuery,
    pagination::{Page, PageParams},
};

#[derive(Debug, Serialize, ToSchema)]
pub struct Notification {
    pub id: Uuid,
    /// Machine-readable type, e.g. `vat_check.invalid`; the UI chooses text and icon.
    pub kind: String,
    /// Fallback text (English).
    pub title: String,
    /// What the notification refers to, e.g. `partner`.
    pub entity_type: Option<String>,
    pub entity_id: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub read: bool,
}

impl From<Stored> for Notification {
    fn from(stored: Stored) -> Self {
        Self {
            id: stored.id,
            kind: stored.kind,
            title: stored.title,
            entity_type: stored.entity_type,
            entity_id: stored.entity_id,
            created_at: stored.created_at,
            read: stored.read,
        }
    }
}

/// One page of notifications, newest first.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationPage {
    pub items: Vec<Notification>,
    pub page: u32,
    pub per_page: u32,
    /// Total number of notifications over all pages.
    pub total: u64,
    /// Number of unread notifications (for the badge), over all pages.
    pub unread: u64,
}

/// Number of notifications that were marked as read.
#[derive(Debug, Serialize, ToSchema)]
pub struct MarkedRead {
    pub updated: u64,
}

fn role_names(identity: &fedifinance_domain::auth::Identity) -> Vec<String> {
    identity
        .roles
        .iter()
        .map(|role| role.as_str().to_owned())
        .collect()
}

/// Lists the notifications of the signed-in user.
#[utoipa::path(
    get,
    path = "/api/v1/notifications",
    tag = "notifications",
    security(("bearer" = [])),
    params(PageParams),
    responses(
        (status = 200, description = "One page of notifications", body = NotificationPage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_notifications(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<PageParams>,
) -> Result<Json<NotificationPage>, ApiError> {
    let page = params.validate()?;
    let (items, total, unread) = Notifications::new(state.db)
        .list(
            &identity.subject,
            &role_names(&identity),
            page.limit(),
            page.offset(),
        )
        .await?;
    let page = Page::new(
        items.into_iter().map(Notification::from).collect(),
        page,
        total,
    );
    Ok(Json(NotificationPage {
        items: page.items,
        page: page.page,
        per_page: page.per_page,
        total: page.total,
        unread,
    }))
}

/// Marks one notification as read.
#[utoipa::path(
    post,
    path = "/api/v1/notifications/{id}/read",
    tag = "notifications",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Notification id")),
    responses(
        (status = 204, description = "The notification is marked as read"),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The notification does not exist or is not meant for the user",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn mark_notification_read(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let not_found = || ApiError::not_found("the notification does not exist");
    let id = Uuid::parse_str(&id).map_err(|_| not_found())?;
    let found = Notifications::new(state.db)
        .mark_read(&identity.subject, &role_names(&identity), id)
        .await?;
    if found {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}

/// Marks all notifications of the signed-in user as read.
#[utoipa::path(
    post,
    path = "/api/v1/notifications/read-all",
    tag = "notifications",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "How many notifications changed", body = MarkedRead),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn mark_all_notifications_read(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Json<MarkedRead>, ApiError> {
    let updated = Notifications::new(state.db)
        .mark_all_read(&identity.subject, &role_names(&identity))
        .await?;
    Ok(Json(MarkedRead { updated }))
}
