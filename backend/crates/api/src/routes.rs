//! HTTP routes. Operational endpoints live at the root, the business API under `/api/v1` (E01-02, E01-05).

use std::time::Duration;

use axum::{Json, Router, extract::State, routing::get};
use fedifinance_infra::db;
use serde::Serialize;
use utoipa::{OpenApi, ToSchema};

use crate::{AppState, error::ApiError, openapi::ApiDoc};

/// Prefix of the versioned API; breaking changes get a new prefix (`/api/v2`).
pub const API_V1: &str = "/api/v1";

const READY_CHECK_TIMEOUT: Duration = Duration::from_secs(2);

pub fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .route("/version", get(version))
        .route("/openapi.json", get(openapi_json));
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .nest(API_V1, v1)
        .with_state(state)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Status {
    #[schema(example = "ok")]
    pub status: &'static str,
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
