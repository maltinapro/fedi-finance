//! Signing keys of the identity provider (JWKS, RFC 7517) and how to fetch them.

use std::{collections::HashMap, future::Future, pin::Pin};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;

use super::http::{Body, HttpClient, Method};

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
    client: HttpClient,
    url: String,
}

impl HttpKeySource {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            client: HttpClient::new(),
            url: url.into(),
        }
    }
}

impl KeySource for HttpKeySource {
    fn fetch(&self) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        Box::pin(async move {
            let response = self
                .client
                .send(Method::Get, self.url.clone(), None, Body::default())
                .await?;
            if !response.is_success() {
                return Err(format!(
                    "cannot fetch {}: HTTP status {}",
                    self.url, response.status
                ));
            }
            Ok(response.body)
        })
    }
}
