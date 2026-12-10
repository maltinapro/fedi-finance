//! Service-to-service authentication of outbound calls (E02-09).
//!
//! The backend authenticates itself to the tenant's identity provider (Rauthy) with the client credentials grant
//! ([`TokenProvider`]); tokens are cached and renewed shortly before they expire. Every target service gets its own
//! client, so that each token only carries the audience of its target (least privilege); the audience is requested
//! with the `resource` parameter (RFC 8707, E22-06). The token endpoint is found through OIDC discovery
//! ([`TokenEndpoint`]). PDFCraft does not use the identity provider: it expects a static per-tenant API token
//! ([`PdfCraftAccess`]).

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use fedifinance_common::config::{AuthConfig, ClientCredentials, OutboundConfig};
use serde::Deserialize;
use tokio::sync::Mutex;

use super::{
    http::{Body, HttpClient, Method, percent_encode},
    jwks::discovered_endpoint,
};

/// A token is renewed when it expires within this time.
const RENEW_BEFORE_EXPIRY: Duration = Duration::from_secs(30);
/// Used if the token response carries no `expires_in`.
const DEFAULT_LIFETIME: Duration = Duration::from_secs(60);
/// Audience of the tokens the backend sends to the AI gateway (E14-04); not accepted by the backend's own API.
pub const AI_GATEWAY_AUDIENCE: &str = "fedifinance-ai-gateway";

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

/// The token endpoint of the identity provider, found through OIDC discovery on first use (so that the backend
/// starts even if the provider is not up yet) and then remembered.
pub struct TokenEndpoint {
    discovery: Option<Discovery>,
    url: Mutex<Option<String>>,
}

struct Discovery {
    http: HttpClient,
    issuer: String,
    service_url: String,
}

impl TokenEndpoint {
    /// An endpoint that is already known.
    pub fn fixed(url: impl Into<String>) -> Self {
        Self {
            discovery: None,
            url: Mutex::new(Some(url.into())),
        }
    }

    /// Looks the endpoint up in `<service_url>/.well-known/openid-configuration`. `issuer` and `service_url` are
    /// given without a trailing slash; an address below the issuer is rebased onto `service_url`.
    pub fn discover(
        http: HttpClient,
        issuer: impl Into<String>,
        service_url: impl Into<String>,
    ) -> Self {
        Self {
            discovery: Some(Discovery {
                http,
                issuer: issuer.into(),
                service_url: service_url.into(),
            }),
            url: Mutex::new(None),
        }
    }

    pub fn from_config(http: HttpClient, auth: &AuthConfig) -> Self {
        Self::discover(http, auth.issuer.trim_end_matches('/'), &auth.service_url)
    }

    async fn url(&self) -> Result<String, ServiceAuthError> {
        let mut known = self.url.lock().await;
        if let Some(url) = known.as_ref() {
            return Ok(url.clone());
        }
        let discovery = self.discovery.as_ref().ok_or(ServiceAuthError::Malformed)?;
        let document_url = format!("{}/.well-known/openid-configuration", discovery.service_url);
        let response = discovery
            .http
            .send(Method::Get, document_url, None, Body::default())
            .await
            .map_err(ServiceAuthError::Unreachable)?;
        if !response.is_success() {
            return Err(ServiceAuthError::Unreachable(format!(
                "OIDC discovery answered HTTP {}",
                response.status
            )));
        }
        let url = discovered_endpoint(
            &response.body,
            "token_endpoint",
            &discovery.issuer,
            &discovery.service_url,
        )
        .map_err(ServiceAuthError::Unreachable)?;
        *known = Some(url.clone());
        Ok(url)
    }
}

/// Obtains and caches access tokens of one client of the identity provider (client credentials grant).
pub struct TokenProvider {
    http: HttpClient,
    endpoint: Arc<TokenEndpoint>,
    credentials: ClientCredentials,
    /// Audience the token is requested for (`resource`, RFC 8707); `None` for the client's default audience.
    resource: Option<String>,
    cache: Mutex<Option<Cached>>,
}

impl TokenProvider {
    pub fn new(
        http: HttpClient,
        endpoint: Arc<TokenEndpoint>,
        credentials: ClientCredentials,
        resource: Option<String>,
    ) -> Self {
        Self {
            http,
            endpoint,
            credentials,
            resource,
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
        let mut form = format!(
            "grant_type=client_credentials&client_id={}&client_secret={}",
            percent_encode(&self.credentials.client_id),
            percent_encode(self.credentials.client_secret.expose())
        );
        if let Some(resource) = &self.resource {
            form.push_str(&format!("&resource={}", percent_encode(resource)));
        }
        let response = self
            .http
            .send(
                Method::Post,
                self.endpoint.url().await?,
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

/// Access to PDFCraft: its base URL and the per-tenant API token (a static secret, not issued by the identity provider).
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
    pub fn new(http: &HttpClient, endpoint: Arc<TokenEndpoint>, config: &OutboundConfig) -> Self {
        Self {
            ai_gateway: config.ai_gateway.as_ref().map(|gateway| AiGatewayAccess {
                base_url: gateway.url.clone(),
                tokens: TokenProvider::new(
                    http.clone(),
                    endpoint,
                    gateway.client.clone(),
                    Some(AI_GATEWAY_AUDIENCE.to_owned()),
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
