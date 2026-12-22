//! HTTP routes. Operational endpoints live at the root, the business API under `/api/v1` (E01-02, E01-05).

use std::time::Duration;

use axum::{Json, Router, extract::State, routing::get};
use fedifinance_infra::db;
use serde::Serialize;
use utoipa::{OpenApi, ToSchema};

use crate::{AppState, auth::Authenticated, error::ApiError, openapi::ApiDoc};

/// Prefix of the versioned API; breaking changes get a new prefix (`/api/v2`).
pub const API_V1: &str = "/api/v1";

const READY_CHECK_TIMEOUT: Duration = Duration::from_secs(2);

pub fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .route("/version", get(version))
        .route("/me", get(me))
        .route(
            "/users",
            get(crate::users::list_users).post(crate::users::create_user),
        )
        .route(
            "/users/{id}",
            get(crate::users::get_user).patch(crate::users::update_user),
        )
        .route(
            "/company",
            get(crate::company::get_company).put(crate::company::put_company),
        )
        .route("/company/history", get(crate::company::company_history))
        .route("/tenant", get(crate::company::tenant))
        .route(
            "/partners",
            get(crate::partners::list_partners).post(crate::partners::create_partner),
        )
        .route(
            "/partners/federated",
            axum::routing::post(crate::federation::partners::add_federated_partner),
        )
        .route(
            "/partners/{id}",
            get(crate::partners::get_partner).put(crate::partners::update_partner),
        )
        .route(
            "/partners/{id}/history",
            get(crate::partners::partner_history),
        )
        .route(
            "/articles",
            get(crate::articles::list_articles).post(crate::articles::create_article),
        )
        .route(
            "/articles/{id}",
            get(crate::articles::get_article).put(crate::articles::update_article),
        )
        .route(
            "/articles/{id}/history",
            get(crate::articles::article_history),
        )
        .route(
            "/accounts",
            get(crate::accounts::list_accounts)
                .post(crate::accounts::create_account)
                .delete(crate::accounts::reset_chart),
        )
        .route(
            "/accounts/import",
            axum::routing::post(crate::accounts::import_chart),
        )
        .route(
            "/accounts/{number}",
            get(crate::accounts::get_account).put(crate::accounts::update_account),
        )
        .route("/fiscal-year", get(crate::postings::fiscal_year))
        .route(
            "/postings",
            get(crate::postings::list_postings).post(crate::postings::create_posting),
        )
        .route(
            "/posting-rules",
            get(crate::posting_rules::list_posting_rules)
                .post(crate::posting_rules::create_posting_rule),
        )
        .route(
            "/posting-rules/match",
            get(crate::posting_rules::match_posting_rule),
        )
        .route(
            "/posting-rules/{id}/approve",
            axum::routing::post(crate::posting_rules::approve_posting_rule),
        )
        .route(
            "/posting-rules/{id}/reject",
            axum::routing::post(crate::posting_rules::reject_posting_rule),
        )
        .route(
            "/posting-rules/{id}/retire",
            axum::routing::post(crate::posting_rules::retire_posting_rule),
        )
        .route(
            "/vat-checks",
            get(crate::vat::vat_check_history).post(crate::vat::check_vat_id),
        )
        .route(
            "/notifications",
            get(crate::notifications::list_notifications),
        )
        .route(
            "/notifications/read-all",
            axum::routing::post(crate::notifications::mark_all_notifications_read),
        )
        .route(
            "/notifications/{id}/read",
            axum::routing::post(crate::notifications::mark_notification_read),
        )
        .route("/federation/keys", get(crate::federation::admin::list_keys))
        .route(
            "/federation/keys/rotate",
            axum::routing::post(crate::federation::admin::rotate_key),
        )
        .route(
            "/federation/blocks",
            get(crate::federation::blocks::list_blocks)
                .post(crate::federation::blocks::block_domain),
        )
        .route(
            "/federation/blocks/{domain}",
            axum::routing::delete(crate::federation::blocks::unblock_domain),
        )
        .route(
            "/federation/links",
            get(crate::federation::links::list_links).post(crate::federation::links::request_link),
        )
        .route(
            "/federation/links/{domain}/accept",
            axum::routing::post(crate::federation::links::accept_link),
        )
        .route(
            "/federation/links/{domain}/reject",
            axum::routing::post(crate::federation::links::reject_link),
        )
        .route(
            "/federation/links/{domain}/remove",
            axum::routing::post(crate::federation::links::remove_link),
        )
        .route(
            "/federation/links/{domain}/company",
            get(crate::federation::sync::partner_company),
        )
        .route(
            "/federation/links/{domain}/sync",
            axum::routing::post(crate::federation::sync::sync_partner),
        )
        .merge(crate::federation::documents::routes())
        .merge(crate::federation::fallback::routes())
        .merge(crate::federation::deliveries::routes())
        .merge(crate::import::routes())
        .merge(crate::branding::routes())
        .route("/openapi.json", get(openapi_json));
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .nest(API_V1, v1)
        .merge(crate::federation::routes())
        .with_state(state)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Status {
    #[schema(example = "ok")]
    pub status: &'static str,
}

/// The authenticated user or service account.
#[derive(Debug, Serialize, ToSchema)]
pub struct Me {
    /// Stable user id (the `sub` claim).
    pub subject: String,
    pub username: Option<String>,
    pub name: Option<String>,
    pub email: Option<String>,
    /// Roles held by the user (only roles known to FediFinance).
    #[schema(example = json!(["accountant"]))]
    pub roles: Vec<String>,
    /// Permissions granted by the roles.
    #[schema(example = json!(["documents.read", "documents.write"]))]
    pub permissions: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionInfo {
    #[schema(example = "FediFinance")]
    pub name: &'static str,
    #[schema(example = "0.1.0")]
    pub version: &'static str,
}

/// Liveness probe: the process is running and serving requests. Does not touch dependencies.
#[utoipa::path(
    get,
    path = "/health",
    tag = "operations",
    responses((status = 200, description = "The service is alive", body = Status))
)]
pub async fn health() -> Json<Status> {
    Json(Status { status: "ok" })
}

/// Readiness probe: the database is reachable and all migrations are applied.
#[utoipa::path(
    get,
    path = "/ready",
    tag = "operations",
    responses(
        (status = 200, description = "The service can handle requests", body = Status),
        (status = 503, description = "The database is unreachable or migrations are pending",
            body = crate::error::Problem, content_type = "application/problem+json"),
    )
)]
pub async fn ready(State(state): State<AppState>) -> Result<Json<Status>, ApiError> {
    let check = async {
        db::ping(&state.db).await?;
        db::migrations_applied(&state.db).await
    };
    match tokio::time::timeout(READY_CHECK_TIMEOUT, check).await {
        Ok(Ok(true)) => Ok(Json(Status { status: "ready" })),
        Ok(Ok(false)) => Err(ApiError::unavailable("database migrations are pending")),
        Ok(Err(error)) => {
            tracing::warn!(%error, "readiness check failed");
            Err(ApiError::unavailable("database is not available"))
        }
        Err(_) => Err(ApiError::unavailable("database check timed out")),
    }
}

/// Name and version of the running API.
#[utoipa::path(
    get,
    path = "/api/v1/version",
    tag = "meta",
    responses((status = 200, description = "Application name and version", body = VersionInfo))
)]
pub async fn version() -> Json<VersionInfo> {
    Json(VersionInfo {
        name: crate::APP_NAME,
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// Who is calling: identity, roles and permissions of the access token.
#[utoipa::path(
    get,
    path = "/api/v1/me",
    tag = "identity",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The authenticated identity", body = Me),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = crate::error::Problem, content_type = "application/problem+json"),
        (status = 503, description = "Authentication is not available",
            body = crate::error::Problem, content_type = "application/problem+json"),
    )
)]
pub async fn me(Authenticated(identity): Authenticated) -> Json<Me> {
    Json(Me {
        roles: identity.roles.iter().map(|role| role.to_string()).collect(),
        permissions: identity
            .permissions()
            .iter()
            .map(|permission| permission.to_string())
            .collect(),
        subject: identity.subject,
        username: identity.username,
        name: identity.name,
        email: identity.email,
    })
}

/// The OpenAPI specification of this API.
#[utoipa::path(
    get,
    path = "/api/v1/openapi.json",
    tag = "meta",
    responses((status = 200, description = "OpenAPI 3.1 document", content_type = "application/json"))
)]
pub async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
