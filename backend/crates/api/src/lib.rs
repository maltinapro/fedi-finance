//! FediFinance HTTP API (E01): Axum server, middleware, error and API conventions, OpenAPI.

pub mod auth;
pub mod error;
pub mod extract;
pub mod middleware;
pub mod openapi;
pub mod pagination;
pub mod routes;
pub mod server;
pub mod telemetry;

use std::sync::Arc;

use fedifinance_common::config::HttpConfig;
use fedifinance_infra::PgPool;

/// Name of the application, reported by the binary and the version endpoint.
pub const APP_NAME: &str = "FediFinance";

/// Returns the banner printed at startup.
pub fn banner() -> String {
    format!("{APP_NAME} API {}", env!("CARGO_PKG_VERSION"))
}

/// Shared state of all request handlers.
#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    /// Validates access tokens; `None` if authentication is not configured (protected endpoints answer 503).
    pub auth: Option<Arc<auth::Verifier>>,
}

impl AppState {
    /// State without authentication.
    pub fn new(db: PgPool) -> Self {
        Self { db, auth: None }
    }

    pub fn with_auth(mut self, verifier: Arc<auth::Verifier>) -> Self {
        self.auth = Some(verifier);
        self
    }
}

/// The complete application: routes plus the standard middleware stack.
pub fn app(state: AppState, http: &HttpConfig) -> axum::Router {
    middleware::apply(routes::router(state), http)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_contains_name_and_version() {
        let banner = banner();
        assert!(banner.starts_with(APP_NAME));
        assert!(banner.ends_with(env!("CARGO_PKG_VERSION")));
    }
}
