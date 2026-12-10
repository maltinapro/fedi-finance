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
    /// EdDSA over Ed25519 (RFC 8037; Rauthy signs with it when a client asks for `EdDSA`).
    EdDsa,
}

impl Algorithm {
    /// The algorithm named by a JWS `alg` header or JWK `alg` value.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "RS256" => Some(Self::Rs256),
            "ES256" => Some(Self::Es256),
            "EdDSA" => Some(Self::EdDsa),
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
    /// Raw 32-byte Ed25519 public key.
    Ed25519 { key: Vec<u8> },
}

impl PublicKey {
    pub fn algorithm(&self) -> Algorithm {
        match self {
            Self::Rsa { .. } => Algorithm::Rs256,
            Self::Ec { .. } => Algorithm::Es256,
            Self::Ed25519 { .. } => Algorithm::EdDsa,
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

/// Parses a JWKS document. Keys that cannot be used to verify RS256/ES256/EdDSA signatures (encryption keys, other
/// algorithms such as the RS384/RS512 keys Rauthy also publishes, keys without `kid`, malformed keys) are skipped;
/// an empty result is an error.
pub fn parse_jwks(document: &[u8]) -> Result<KeySet, String> {
    let set: JwkSet =
        serde_json::from_slice(document).map_err(|error| format!("invalid JWKS: {error}"))?;
    let keys: KeySet = set
        .keys
        .iter()
        .filter_map(|jwk| Some((jwk.kid.clone()?, jwk.public_key()?)))
        .collect();
    if keys.is_empty() {
        return Err("the JWKS contains no usable RS256, ES256 or EdDSA signing key".to_owned());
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
            "OKP" if self.crv.as_deref() == Some("Ed25519") => {
                let key = decode(&self.x)?;
                if key.len() != 32 {
                    return None;
                }
                PublicKey::Ed25519 { key }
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

/// Finds the JWKS through OIDC discovery (`<service_url>/.well-known/openid-configuration`, `jwks_uri`) and fetches it.
/// Works with any OpenID provider (Rauthy, Keycloak, …) without knowing its URL layout.
///
/// The discovery document names the public address of the provider. If the backend reaches the provider under a
/// different (cluster-internal) base URL, `jwks_uri` is rewritten from the public `issuer` to `service_url`.
pub struct DiscoveryKeySource {
    client: HttpClient,
    issuer: String,
    service_url: String,
}

impl DiscoveryKeySource {
    /// `issuer` and `service_url` are given without a trailing slash.
    pub fn new(issuer: impl Into<String>, service_url: impl Into<String>) -> Self {
        Self {
            client: HttpClient::new(),
            issuer: issuer.into(),
            service_url: service_url.into(),
        }
    }

    fn discovery_url(&self) -> String {
        format!("{}/.well-known/openid-configuration", self.service_url)
    }

    async fn get(&self, url: String) -> Result<Vec<u8>, String> {
        let response = self
            .client
            .send(Method::Get, url.clone(), None, Body::default())
            .await?;
        if !response.is_success() {
            return Err(format!(
                "cannot fetch {url}: HTTP status {}",
                response.status
            ));
        }
        Ok(response.body)
    }
}

/// The endpoint `field` (e.g. `jwks_uri`, `token_endpoint`) named by a discovery document, reachable under
/// `service_url`: addresses below the public `issuer` are rebased onto `service_url`, others are kept.
pub fn discovered_endpoint(
    document: &[u8],
    field: &str,
    issuer: &str,
    service_url: &str,
) -> Result<String, String> {
    let discovery: serde_json::Value = serde_json::from_slice(document)
        .map_err(|error| format!("invalid discovery document: {error}"))?;
    let uri = discovery
        .get(field)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("the discovery document has no {field}"))?
        .to_owned();
    let uri = match uri.strip_prefix(issuer) {
        Some(rest) if rest.starts_with('/') => format!("{service_url}{rest}"),
        _ => uri,
    };
    if uri.starts_with("https://") || uri.starts_with("http://") {
        Ok(uri)
    } else {
        Err(format!(
            "{field} of the discovery document is not an http(s) URL"
        ))
    }
}

impl KeySource for DiscoveryKeySource {
    fn fetch(&self) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        Box::pin(async move {
            let document = self.get(self.discovery_url()).await?;
            let uri = discovered_endpoint(&document, "jwks_uri", &self.issuer, &self.service_url)?;
            self.get(uri).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwks_uri_is_rebased_onto_the_service_url() {
        let document = br#"{"jwks_uri":"https://id.example.com/auth/v1/oidc/certs"}"#;
        assert_eq!(
            discovered_endpoint(
                document,
                "jwks_uri",
                "https://id.example.com/auth/v1",
                "http://rauthy:8080/auth/v1"
            )
            .unwrap(),
            "http://rauthy:8080/auth/v1/oidc/certs"
        );
        assert_eq!(
            discovered_endpoint(
                document,
                "jwks_uri",
                "https://id.example.com/auth/v1",
                "https://id.example.com/auth/v1"
            )
            .unwrap(),
            "https://id.example.com/auth/v1/oidc/certs"
        );
    }

    #[test]
    fn the_token_endpoint_is_found_like_the_keys() {
        let document = br#"{"jwks_uri":"https://i/a","token_endpoint":"https://id.example.com/auth/v1/oauth2/token"}"#;
        assert_eq!(
            discovered_endpoint(
                document,
                "token_endpoint",
                "https://id.example.com/auth/v1",
                "http://rauthy:8080/auth/v1"
            )
            .unwrap(),
            "http://rauthy:8080/auth/v1/oauth2/token"
        );
        assert!(
            discovered_endpoint(
                br#"{"jwks_uri":"https://i/a"}"#,
                "token_endpoint",
                "https://i",
                "http://s"
            )
            .is_err()
        );
    }

    #[test]
    fn jwks_uri_outside_the_issuer_is_kept_and_bad_documents_fail() {
        let elsewhere = br#"{"jwks_uri":"https://keys.example.com/certs"}"#;
        assert_eq!(
            discovered_endpoint(
                elsewhere,
                "jwks_uri",
                "https://id.example.com",
                "http://idp:8080"
            )
            .unwrap(),
            "https://keys.example.com/certs"
        );
        // A prefix match must end at a path boundary.
        let lookalike = br#"{"jwks_uri":"https://id.example.com.evil.test/certs"}"#;
        assert_eq!(
            discovered_endpoint(
                lookalike,
                "jwks_uri",
                "https://id.example.com",
                "http://idp:8080"
            )
            .unwrap(),
            "https://id.example.com.evil.test/certs"
        );
        assert!(discovered_endpoint(b"{}", "jwks_uri", "https://i", "http://s").is_err());
        assert!(discovered_endpoint(b"nope", "jwks_uri", "https://i", "http://s").is_err());
        assert!(
            discovered_endpoint(
                br#"{"jwks_uri":"file:///keys"}"#,
                "jwks_uri",
                "https://i",
                "http://s"
            )
            .is_err()
        );
    }
}
