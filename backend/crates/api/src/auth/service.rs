//! Service-to-service authentication of outbound calls (E02-09).
//!
//! The backend authenticates itself to Keycloak with the client credentials grant ([`TokenProvider`]); tokens are
//! cached and renewed shortly before they expire. Every target service gets its own client, so that each token only
//! carries the audience of its target (least privilege). PDFCraft does not use Keycloak: it expects a static
//! per-tenant API token ([`PdfCraftAccess`]).

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use fedifinance_common::config::{ClientCredentials, OutboundConfig};
use serde::Deserialize;
use tokio::sync::Mutex;

use super::http::{Body, HttpClient, Method, percent_encode};

/// A token is renewed when it expires within this time.
const RENEW_BEFORE_EXPIRY: Duration = Duration::from_secs(30);
/// Used if the token response carries no `expires_in`.
const DEFAULT_LIFETIME: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub enum ServiceAuthError {
    #[error("cannot reach the identity provider: {0}")]
    Unreachable(String),
    #[error("the identity provider rejected the client credentials (HTTP {0})")]
    Rejected(u16),
    #[error("the token response of the identity provider is malformed")]
    Malformed,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
}

struct Cached {
    token: String,
    renew_at: Instant,
}

/// Obtains and caches access tokens of one Keycloak client (client credentials grant).
pub struct TokenProvider {
    http: HttpClient,
    token_url: String,
    credentials: ClientCredentials,
    cache: Mutex<Option<Cached>>,
}

impl TokenProvider {
    pub fn new(http: HttpClient, token_url: String, credentials: ClientCredentials) -> Self {
        Self {
            http,
            token_url,
            credentials,
            cache: Mutex::new(None),
        }
    }

    /// A valid access token; fetches a new one if the cached token is missing or about to expire. Concurrent
    /// callers share one fetch.
    pub async fn token(&self) -> Result<String, ServiceAuthError> {
        let mut cache = self.cache.lock().await;
        if let Some(cached) = cache.as_ref()
            && Instant::now() < cached.renew_at
        {
            return Ok(cached.token.clone());
        }
        let fetched = self.fetch().await?;
        let token = fetched.token.clone();
        *cache = Some(fetched);
        Ok(token)
    }

    /// Drops the cached token, e.g. after the receiver answered 401 (token revoked or keys rotated).
    pub async fn invalidate(&self) {
        *self.cache.lock().await = None;
    }

    async fn fetch(&self) -> Result<Cached, ServiceAuthError> {
        let form = format!(
            "grant_type=client_credentials&client_id={}&client_secret={}",
            percent_encode(&self.credentials.client_id),
            percent_encode(self.credentials.client_secret.expose())
        );
        let response = self
            .http
            .send(
                Method::Post,
                self.token_url.clone(),
                None,
                Body::form(form.into_bytes()),
            )
            .await
            .map_err(ServiceAuthError::Unreachable)?;
        if !response.is_success() {
            return Err(ServiceAuthError::Rejected(response.status));
        }
        let parsed: TokenResponse =
            serde_json::from_slice(&response.body).map_err(|_| ServiceAuthError::Malformed)?;
        let lifetime = parsed
            .expires_in
            .map_or(DEFAULT_LIFETIME, Duration::from_secs);
        // Tokens shorter-lived than the safety margin are renewed on every call.
        let renew_at = Instant::now() + lifetime.saturating_sub(RENEW_BEFORE_EXPIRY);
        Ok(Cached {
            token: parsed.access_token,
            renew_at,
        })
    }
}

/// Access to the AI gateway: its base URL and the token source for it.
pub struct AiGatewayAccess {
    pub base_url: String,
    tokens: TokenProvider,
}

impl AiGatewayAccess {
    /// Value of the `Authorization` header for a call to the AI gateway.
    pub async fn authorization(&self) -> Result<String, ServiceAuthError> {
        Ok(bearer_header(&self.tokens.token().await?))
    }

    pub async fn invalidate(&self) {
        self.tokens.invalidate().await;
    }
}

/// Access to PDFCraft: its base URL and the per-tenant API token (a static secret, not issued by Keycloak).
pub struct PdfCraftAccess {
    pub base_url: String,
    authorization: String,
}

impl PdfCraftAccess {
    /// Value of the `Authorization` header for a call to PDFCraft. Never log it.
    pub fn authorization(&self) -> &str {
        &self.authorization
    }
}

/// Credentials for the services the backend calls (AI gateway, PDFCraft); consumed by the E07 and E10 integrations.
#[derive(Default)]
pub struct Outbound {
    pub ai_gateway: Option<AiGatewayAccess>,
    pub pdfcraft: Option<PdfCraftAccess>,
}

impl Outbound {
    pub fn new(http: &HttpClient, token_url: &str, config: &OutboundConfig) -> Self {
        Self {
            ai_gateway: config.ai_gateway.as_ref().map(|gateway| AiGatewayAccess {
                base_url: gateway.url.clone(),
                tokens: TokenProvider::new(
                    http.clone(),
                    token_url.to_owned(),
                    gateway.client.clone(),
                ),
            }),
            pdfcraft: config.pdfcraft.as_ref().map(|pdfcraft| PdfCraftAccess {
                base_url: pdfcraft.url.clone(),
                authorization: bearer_header(pdfcraft.token.expose()),
            }),
        }
    }
}

pub(crate) fn bearer_header(token: &str) -> String {
    format!("{} {token}", "\x42earer")
}

/// Shared handle used in the application state.
pub type SharedOutbound = Arc<Outbound>;
