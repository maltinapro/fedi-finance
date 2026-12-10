//! Validation of access tokens of the tenant's OpenID provider (E02-03, made provider-neutral by E22-03).
//!
//! Checks, in this order: structure and size, `alg` against an allow-list (`RS256`, `ES256`, `EdDSA`), signature with
//! the key identified by `kid`, `iss` (binds the server to its tenant's provider; a trailing slash is ignored, Rauthy
//! publishes its issuer with one), `aud`, `exp`, `nbf`, token type, and the optional `access_expires_at` limit
//! (time-limited accounts such as tax auditors).
//!
//! Roles come from the `roles` claim (Rauthy). The Keycloak claim `realm_access.roles` is still read during the
//! transition and merged in. Client-credentials tokens carry neither `sub` nor `roles` (Rauthy); they are identified
//! by `azp` and get the roles configured for that client (`AUTH_CLIENT_ROLES`, E22-06).

use std::{
    sync::{Arc, RwLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use fedifinance_common::config::AuthConfig;
use fedifinance_domain::auth::{Identity, Role};
use ring::signature;
use serde::Deserialize;

use super::jwks::{
    Algorithm, DiscoveryKeySource, HttpKeySource, KeySet, KeySource, PublicKey, parse_jwks,
};

/// Upper bound for the size of a token; larger ones are rejected before any parsing.
const MAX_TOKEN_BYTES: usize = 16 * 1024;

/// Why a token was not accepted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// The token is not acceptable; the reason is for logs and tests, not for the client.
    #[error("invalid token: {0}")]
    Invalid(&'static str),
    /// The token has expired (also when the account's access window `access_expires_at` has ended).
    #[error("token expired")]
    Expired,
    /// The signing keys could not be loaded from the identity provider.
    #[error("signing keys are unavailable")]
    KeysUnavailable,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: Option<String>,
    crit: Option<Vec<String>>,
}

/// `aud` is either a single string or a list.
#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn contains(&self, wanted: &str) -> bool {
        match self {
            Self::One(one) => one == wanted,
            Self::Many(many) => many.iter().any(|aud| aud == wanted),
        }
    }
}

#[derive(Deserialize)]
struct RealmAccess {
    #[serde(default)]
    roles: Vec<String>,
}

#[derive(Deserialize)]
struct Claims {
    iss: Option<String>,
    sub: Option<String>,
    aud: Option<Audience>,
    exp: Option<i64>,
    nbf: Option<i64>,
    typ: Option<String>,
    /// Authorized party: the client the token was issued to.
    azp: Option<String>,
    preferred_username: Option<String>,
    name: Option<String>,
    email: Option<String>,
    /// Roles as a flat list (Rauthy).
    roles: Option<Vec<String>>,
    /// Keycloak realm roles; only read during the transition from Keycloak.
    realm_access: Option<RealmAccess>,
    /// Unix time after which the account must not be used any more (user attribute, mapped by the realm).
    access_expires_at: Option<i64>,
}

#[derive(Default)]
struct KeyCache {
    keys: Arc<KeySet>,
    fetched_at: Option<Instant>,
    last_attempt: Option<Instant>,
}

/// Validates access tokens against the tenant's provider and keeps the signing keys current.
pub struct Verifier {
    issuer: String,
    audience: String,
    /// Roles of service accounts by client id (`azp`), see [`AuthConfig::client_roles`].
    client_roles: Vec<(String, Vec<Role>)>,
    leeway: i64,
    cache_ttl: Duration,
    min_refresh: Duration,
    source: Arc<dyn KeySource>,
    cache: RwLock<KeyCache>,
    refreshing: tokio::sync::Mutex<()>,
}

impl Verifier {
    /// Verifier that fetches its keys from the configured JWKS endpoint.
    pub fn new(config: &AuthConfig) -> Self {
        let source: Arc<dyn KeySource> = match &config.jwks_url {
            Some(url) => Arc::new(HttpKeySource::new(url)),
            None => Arc::new(DiscoveryKeySource::new(
                config.issuer.trim_end_matches('/'),
                &config.service_url,
            )),
        };
        Self::with_source(config, source)
    }

    pub fn with_source(config: &AuthConfig, source: Arc<dyn KeySource>) -> Self {
        let client_roles = config
            .client_roles
            .iter()
            .map(|(client, names)| {
                let roles = names
                    .iter()
                    .filter_map(|name| {
                        let role = Role::from_name(name);
                        if role.is_none() {
                            tracing::warn!(client, role = %name, "AUTH_CLIENT_ROLES names an unknown role");
                        }
                        role
                    })
                    .collect();
                (client.clone(), roles)
            })
            .collect();
        Self {
            issuer: config.issuer.trim_end_matches('/').to_owned(),
            audience: config.audience.clone(),
            client_roles,
            leeway: i64::try_from(config.leeway.as_secs()).unwrap_or(i64::MAX),
            cache_ttl: config.jwks_cache,
            min_refresh: config.jwks_min_refresh,
            source,
            cache: RwLock::new(KeyCache::default()),
            refreshing: tokio::sync::Mutex::new(()),
        }
    }

    /// Validates `token` now and returns the identity it carries.
    pub async fn verify(&self, token: &str) -> Result<Identity, AuthError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
            });
        self.verify_at(token, now).await
    }

    /// Validates `token` as of the Unix time `now`.
    pub async fn verify_at(&self, token: &str, now: i64) -> Result<Identity, AuthError> {
        if token.len() > MAX_TOKEN_BYTES {
            return Err(AuthError::Invalid("token is too large"));
        }
        let mut parts = token.split('.');
        let (Some(header), Some(payload), Some(signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(AuthError::Invalid("token is not a compact JWS"));
        };
        let header: Header = decode_json(header, "malformed header")?;
        if header.crit.is_some_and(|crit| !crit.is_empty()) {
            return Err(AuthError::Invalid("unsupported critical header"));
        }
        let algorithm = Algorithm::from_name(&header.alg)
            .ok_or(AuthError::Invalid("unsupported signature algorithm"))?;
        let kid = header
            .kid
            .ok_or(AuthError::Invalid("token has no key id"))?;

        let key = self.key(&kid).await?;
        if key.algorithm() != algorithm {
            return Err(AuthError::Invalid("algorithm does not match the key"));
        }
        let signature = URL_SAFE_NO_PAD
            .decode(signature)
            .map_err(|_| AuthError::Invalid("malformed signature"))?;
        let signed = &token[..header_and_payload_len(token)];
        verify_signature(&key, signed.as_bytes(), &signature)?;

        let claims: Claims = decode_json(payload, "malformed claims")?;
        self.check_claims(claims, now)
    }

    fn check_claims(&self, claims: Claims, now: i64) -> Result<Identity, AuthError> {
        if claims.iss.as_deref().map(|iss| iss.trim_end_matches('/')) != Some(self.issuer.as_str())
        {
            return Err(AuthError::Invalid("wrong issuer"));
        }
        if !claims
            .aud
            .as_ref()
            .is_some_and(|aud| aud.contains(&self.audience))
        {
            return Err(AuthError::Invalid("wrong audience"));
        }
        let exp = claims
            .exp
            .ok_or(AuthError::Invalid("token has no expiry"))?;
        if exp.saturating_add(self.leeway) <= now {
            return Err(AuthError::Expired);
        }
        if claims
            .nbf
            .is_some_and(|nbf| nbf.saturating_sub(self.leeway) > now)
        {
            return Err(AuthError::Invalid("token is not valid yet"));
        }
        if claims.typ.as_deref().is_some_and(|typ| typ != "Bearer") {
            return Err(AuthError::Invalid("not an access token"));
        }
        if claims.access_expires_at.is_some_and(|limit| limit <= now) {
            return Err(AuthError::Expired);
        }
        // Client-credentials tokens of Rauthy have no `sub`: the client takes its place and brings the roles
        // configured for it.
        let service_roles: Vec<Role> = match (&claims.sub, &claims.azp) {
            (None, Some(client)) => self
                .client_roles
                .iter()
                .filter(|(id, _)| id == client)
                .flat_map(|(_, roles)| roles.iter().copied())
                .collect(),
            _ => Vec::new(),
        };
        let subject = claims
            .sub
            .or_else(|| claims.azp.clone())
            .filter(|sub| !sub.is_empty())
            .ok_or(AuthError::Invalid("token has no subject"))?;
        let roles = claims
            .roles
            .unwrap_or_default()
            .into_iter()
            .chain(
                claims
                    .realm_access
                    .map(|access| access.roles)
                    .unwrap_or_default(),
            )
            .filter_map(|name| Role::from_name(&name))
            .chain(service_roles)
            .collect();
        Ok(Identity {
            subject,
            username: claims.preferred_username,
            name: claims.name,
            email: claims.email,
            roles,
        })
    }

    /// The key for `kid`; unknown keys and stale caches trigger a (rate-limited) refresh.
    async fn key(&self, kid: &str) -> Result<PublicKey, AuthError> {
        if let Some(key) = self.cached(kid, false) {
            return Ok(key);
        }
        self.refresh().await;
        if let Some(key) = self.cached(kid, true) {
            return Ok(key);
        }
        let never_loaded = self.cache.read().expect("lock").fetched_at.is_none();
        if never_loaded {
            Err(AuthError::KeysUnavailable)
        } else {
            Err(AuthError::Invalid("unknown signing key"))
        }
    }

    fn cached(&self, kid: &str, allow_stale: bool) -> Option<PublicKey> {
        let cache = self.cache.read().expect("lock");
        let age = cache.fetched_at?.elapsed();
        (allow_stale || age < self.cache_ttl)
            .then(|| cache.keys.get(kid).cloned())
            .flatten()
    }

    /// Fetches the keys unless that was attempted less than `min_refresh` ago. Failures keep the old keys.
    async fn refresh(&self) {
        let _guard = self.refreshing.lock().await;
        let recently = self
            .cache
            .read()
            .expect("lock")
            .last_attempt
            .is_some_and(|at| at.elapsed() < self.min_refresh);
        if recently {
            return;
        }
        self.cache.write().expect("lock").last_attempt = Some(Instant::now());
        let keys = match self.source.fetch().await {
            Ok(document) => parse_jwks(&document),
            Err(error) => Err(error),
        };
        match keys {
            Ok(keys) => {
                let mut cache = self.cache.write().expect("lock");
                cache.keys = Arc::new(keys);
                cache.fetched_at = Some(Instant::now());
            }
            Err(error) => tracing::warn!(%error, "could not refresh the signing keys"),
        }
    }
}

/// Length of `<header>.<payload>` within a compact JWS (everything before the last dot).
fn header_and_payload_len(token: &str) -> usize {
    token.rfind('.').unwrap_or(token.len())
}

fn decode_json<T: for<'de> Deserialize<'de>>(
    segment: &str,
    error: &'static str,
) -> Result<T, AuthError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(segment)
        .map_err(|_| AuthError::Invalid(error))?;
    serde_json::from_slice(&bytes).map_err(|_| AuthError::Invalid(error))
}

fn verify_signature(key: &PublicKey, message: &[u8], sig: &[u8]) -> Result<(), AuthError> {
    let result = match key {
        PublicKey::Rsa { n, e } => signature::RsaPublicKeyComponents {
            n: n.as_slice(),
            e: e.as_slice(),
        }
        .verify(&signature::RSA_PKCS1_2048_8192_SHA256, message, sig),
        PublicKey::Ec { point } => {
            signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                .verify(message, sig)
        }
        PublicKey::Ed25519 { key } => {
            signature::UnparsedPublicKey::new(&signature::ED25519, key).verify(message, sig)
        }
    };
    result.map_err(|_| AuthError::Invalid("signature does not match"))
}
