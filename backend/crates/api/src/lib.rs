//! FediFinance HTTP API (E01): Axum server, middleware, error and API conventions, OpenAPI.

pub mod accounts;
pub mod articles;
pub mod auth;
pub mod branding;
pub mod company;
pub mod error;
pub mod extract;
pub mod federation;
pub mod import;
pub mod mail;
pub mod masterdata;
pub mod middleware;
pub mod notifications;
pub mod openapi;
pub mod pagination;
pub mod partners;
pub mod posting_rules;
pub mod postings;
pub mod routes;
pub mod server;
pub mod storage;
pub mod telemetry;
pub mod users;
pub mod vat;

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
    /// User management through Rauthy's admin API; `None` if no API key is configured (E02-08, E22-05).
    pub admin: Option<Arc<auth::admin::RauthyAdmin>>,
    /// Credentials for outbound calls to the AI gateway and PDFCraft (E02-09).
    pub outbound: Arc<auth::service::Outbound>,
    /// VIES lookup for VAT id checks (E04-07); `None` if `FEDIFINANCE_VIES_URL` is not set.
    pub vies: Option<Arc<vat::Vies>>,
    /// Bucket `data` for logo and signature (E04-01); `None` if `FEDIFINANCE_S3_ENDPOINT` is not set.
    pub data_store: Option<Arc<storage::DataStore>>,
    /// Discovery endpoints and client (E05-03); `None` if `FEDIFINANCE_FEDERATION_DOMAIN` is not set.
    pub federation: Option<Arc<federation::Federation>>,
}

impl AppState {
    /// State without authentication.
    pub fn new(db: PgPool) -> Self {
        Self {
            db,
            auth: None,
            admin: None,
            outbound: Arc::default(),
            vies: None,
            data_store: None,
            federation: None,
        }
    }

    pub fn with_auth(mut self, verifier: Arc<auth::Verifier>) -> Self {
        self.auth = Some(verifier);
        self
    }

    pub fn with_admin(mut self, admin: Arc<auth::admin::RauthyAdmin>) -> Self {
        self.admin = Some(admin);
        self
    }

    pub fn with_vies(mut self, vies: Arc<vat::Vies>) -> Self {
        self.vies = Some(vies);
        self
    }

    pub fn with_data_store(mut self, store: Arc<storage::DataStore>) -> Self {
        self.data_store = Some(store);
        self
    }

    pub fn with_federation(mut self, federation: Arc<federation::Federation>) -> Self {
        self.federation = Some(federation);
        self
    }

    pub fn with_outbound(mut self, outbound: Arc<auth::service::Outbound>) -> Self {
        self.outbound = outbound;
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
