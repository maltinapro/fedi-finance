//! Signing keys of the identity provider (JWKS, RFC 7517) and how to fetch them.

use std::{collections::HashMap, future::Future, pin::Pin, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;

/// Upper bound for the size of a JWKS response.
const MAX_JWKS_BYTES: u64 = 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(5);

/// Signature algorithms accepted for access tokens. `none` and symmetric algorithms are never accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// RSASSA-PKCS1-v1_5 with SHA-256 (the Keycloak default).
    Rs256,
    /// ECDSA over P-256 with SHA-256.
    Es256,
}

impl Algorithm {
    /// The algorithm named by a JWS `alg` header or JWK `alg` value.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "RS256" => Some(Self::Rs256),
            "ES256" => Some(Self::Es256),
            _ => None,
        }
    }
}

/// A public key usable for verifying signatures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicKey {
    /// Big-endian modulus and exponent without leading zeros.
    Rsa { n: Vec<u8>, e: Vec<u8> },
    /// Uncompressed SEC1 point (`0x04 || x || y`).
    Ec { point: Vec<u8> },
}

impl PublicKey {
    pub fn algorithm(&self) -> Algorithm {
        match self {
            Self::Rsa { .. } => Algorithm::Rs256,
            Self::Ec { .. } => Algorithm::Es256,
        }
    }
}

/// Signing keys by `kid`.
pub type KeySet = HashMap<String, PublicKey>;

#[derive(Deserialize)]
struct JwkSet {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    #[serde(rename = "use")]
    use_: Option<String>,
    alg: Option<String>,
    n: Option<String>,
    e: Option<String>,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
}

/// Parses a JWKS document. Keys that cannot be used to verify RS256/ES256 signatures (encryption keys, other
/// algorithms, keys without `kid`, malformed keys) are skipped; an empty result is an error.
pub fn parse_jwks(document: &[u8]) -> Result<KeySet, String> {
    let set: JwkSet =
        serde_json::from_slice(document).map_err(|error| format!("invalid JWKS: {error}"))?;
    let keys: KeySet = set
        .keys
        .iter()
        .filter_map(|jwk| Some((jwk.kid.clone()?, jwk.public_key()?)))
        .collect();
    if keys.is_empty() {
        return Err("the JWKS contains no usable RS256 or ES256 signing key".to_owned());
    }
    Ok(keys)
}

impl Jwk {
    fn public_key(&self) -> Option<PublicKey> {
        if self.use_.as_deref().is_some_and(|usage| usage != "sig") {
            return None;
        }
        let decode = |value: &Option<String>| URL_SAFE_NO_PAD.decode(value.as_deref()?).ok();
        let key = match self.kty.as_str() {
            "RSA" => {
                let n = strip_leading_zeros(decode(&self.n)?);
                let e = strip_leading_zeros(decode(&self.e)?);
                if n.is_empty() || e.is_empty() {
                    return None;
                }
                PublicKey::Rsa { n, e }
            }
            "EC" if self.crv.as_deref() == Some("P-256") => {
                let (x, y) = (decode(&self.x)?, decode(&self.y)?);
                if x.len() != 32 || y.len() != 32 {
                    return None;
                }
                let mut point = vec![0x04];
                point.extend_from_slice(&x);
                point.extend_from_slice(&y);
                PublicKey::Ec { point }
            }
            _ => return None,
        };
        match self.alg.as_deref() {
            None => Some(key),
            Some(alg) if Algorithm::from_name(alg) == Some(key.algorithm()) => Some(key),
            Some(_) => None,
        }
    }
}

fn strip_leading_zeros(mut bytes: Vec<u8>) -> Vec<u8> {
    let zeros = bytes.iter().take_while(|byte| **byte == 0).count();
    bytes.drain(..zeros);
    bytes
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where the JWKS document comes from.
pub trait KeySource: Send + Sync + 'static {
    /// Fetches the raw JWKS document.
    fn fetch(&self) -> BoxFuture<'_, Result<Vec<u8>, String>>;
}

/// Fetches the JWKS over HTTP(S) from the identity provider. TLS uses the system root certificates.
pub struct HttpKeySource {
    agent: ureq::Agent,
    url: String,
}

impl HttpKeySource {
    // The ring provider is the one the project builds with (no aws-lc, see deny.toml); it merely lacks post-quantum
    // key exchange, which does not matter for fetching public keys.
    #[allow(deprecated)]
    pub fn new(url: impl Into<String>) -> Self {
        let native = rustls_native_certs::load_native_certs();
        for error in &native.errors {
            tracing::warn!(%error, "could not load a system root certificate");
        }
        let roots: Vec<_> = native
            .certs
            .iter()
            .map(|cert| ureq::tls::Certificate::from_der(cert.as_ref()).to_owned())
            .collect();
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::new_with_certs(&roots))
            .unversioned_rustls_crypto_provider(std::sync::Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .build();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(FETCH_TIMEOUT))
            .max_redirects(0)
            .tls_config(tls)
            .build()
            .new_agent();
        Self {
            agent,
            url: url.into(),
        }
    }
}

impl KeySource for HttpKeySource {
    fn fetch(&self) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        let agent = self.agent.clone();
        let url = self.url.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                agent
                    .get(&url)
                    .call()
                    .and_then(|mut response| {
                        if !response.status().is_success() {
                            return Err(ureq::Error::StatusCode(response.status().as_u16()));
                        }
                        response
                            .body_mut()
                            .with_config()
                            .limit(MAX_JWKS_BYTES)
                            .read_to_vec()
                    })
                    .map_err(|error| format!("cannot fetch {url}: {error}"))
            })
            .await
            .map_err(|error| format!("key fetch task failed: {error}"))?
        })
    }
}
