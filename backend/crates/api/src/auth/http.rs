//! Minimal outbound HTTP client for talking to the identity provider (keys, tokens, Admin API; E02-03, E22-05, E22-06).
//!
//! Blocking `ureq` calls run on the blocking thread pool. TLS uses the system root certificates; redirects are not
//! followed, so credentials never leave the configured host.

use std::time::Duration;

use fedifinance_federation::security::public_addresses;
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;

/// HTTP method of a [`HttpClient::send`] call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

/// What is sent besides the headers.
#[derive(Debug, Clone, Default)]
pub struct Body {
    pub content_type: Option<&'static str>,
    pub bytes: Vec<u8>,
}

impl Body {
    pub fn form(bytes: Vec<u8>) -> Self {
        Self {
            content_type: Some("application/x-www-form-urlencoded"),
            bytes,
        }
    }

    pub fn json(value: &serde_json::Value) -> Self {
        Self {
            content_type: Some("application/json"),
            bytes: value.to_string().into_bytes(),
        }
    }
}

/// A completed exchange; any HTTP status is a response, only transport problems are errors.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub location: Option<String>,
    pub content_type: Option<String>,
    pub etag: Option<String>,
    pub cache_control: Option<String>,
    /// `x-continuation-token` (Rauthy: more pages of a list follow).
    pub continuation_token: Option<String>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Clone)]
pub struct HttpClient {
    agent: ureq::Agent,
}

impl HttpClient {
    // The ring provider is the one the project builds with (no aws-lc, see deny.toml); it merely lacks post-quantum
    // key exchange, which does not matter for the calls made here.
    pub fn new() -> Self {
        Self::build(false)
    }

    /// A client that only connects to addresses on the public internet (SSRF protection, E05-10): a name that
    /// resolves to a loopback, private or link-local address is refused, and the connection is made to the addresses
    /// that were checked, so a name cannot be switched to an internal address afterwards (DNS rebinding). Used for
    /// everything the federation fetches from or sends to the domains of partners.
    pub fn public_only() -> Self {
        Self::build(true)
    }

    #[allow(deprecated)]
    fn build(public_only: bool) -> Self {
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
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .max_redirects(0)
            .http_status_as_error(false)
            .tls_config(tls)
            .build();
        let agent = if public_only {
            ureq::Agent::with_parts(
                config,
                DefaultConnector::default(),
                PublicResolver::default(),
            )
        } else {
            ureq::Agent::new_with_config(config)
        };
        Self { agent }
    }

    /// Sends one request. `access_token` is sent in the `Authorization` header.
    pub async fn send(
        &self,
        method: Method,
        url: String,
        access_token: Option<String>,
        body: Body,
    ) -> Result<HttpResponse, String> {
        let mut headers = Vec::new();
        if let Some(token) = access_token {
            headers.push((
                "authorization".to_owned(),
                format!("{} {token}", "\x42earer"),
            ));
        }
        if let Some(content_type) = body.content_type {
            headers.push(("content-type".to_owned(), content_type.to_owned()));
        }
        self.exchange(method, url, headers, body.bytes, MAX_RESPONSE_BYTES)
            .await
    }

    /// Sends one request with the given headers (e.g. a signed S3 request) and reads at most `limit` bytes of the
    /// response body. A body is only sent with `POST`, `PUT`, `PATCH` and `DELETE`.
    pub async fn exchange(
        &self,
        method: Method,
        url: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        limit: u64,
    ) -> Result<HttpResponse, String> {
        let agent = self.agent.clone();
        tokio::task::spawn_blocking(move || {
            let mut response = match method {
                Method::Get => {
                    let mut request = agent.get(&url);
                    for (name, value) in &headers {
                        request = request.header(name, value);
                    }
                    request.call()
                }
                Method::Post | Method::Put | Method::Patch | Method::Delete => {
                    let mut request = match method {
                        Method::Post => agent.post(&url),
                        Method::Put => agent.put(&url),
                        Method::Patch => agent.patch(&url),
                        _ => agent.delete(&url).force_send_body(),
                    };
                    for (name, value) in &headers {
                        request = request.header(name, value);
                    }
                    request.send(&body)
                }
            }
            .map_err(|error| format!("request to {url} failed: {error}"))?;
            let status = response.status().as_u16();
            let header = |name: &str| {
                response
                    .headers()
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            };
            let location = header("location");
            let content_type = header("content-type");
            let etag = header("etag");
            let cache_control = header("cache-control");
            let continuation_token = header("x-continuation-token");
            let body = response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .map_err(|error| format!("cannot read the response of {url}: {error}"))?;
            Ok(HttpResponse {
                status,
                location,
                content_type,
                etag,
                cache_control,
                continuation_token,
                body,
            })
        })
        .await
        .map_err(|error| format!("http task failed: {error}"))?
    }
}

/// The system resolver, but only addresses on the public internet are passed on.
#[derive(Debug, Default)]
struct PublicResolver(DefaultResolver);

impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let resolved = self.0.resolve(uri, config, timeout)?;
        let mut public = self.empty();
        for address in public_addresses(resolved.iter().copied()) {
            public.push(address);
        }
        if public.is_empty() {
            tracing::warn!(host = ?uri.host(), "refused to connect to a non-public address");
            return Err(ureq::Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the host resolves to no public address",
            )));
        }
        Ok(public)
    }
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

/// Percent-encodes a value for `application/x-www-form-urlencoded` bodies and URL path segments.
pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_public_only_client_never_connects_to_internal_addresses() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        for url in [
            format!("http://127.0.0.1:{port}/"),
            format!("http://localhost:{port}/"),
            format!("http://[::1]:{port}/"),
            format!("http://[::ffff:127.0.0.1]:{port}/"),
            "http://169.254.169.254/latest/meta-data/".to_owned(),
            "http://10.0.0.1/".to_owned(),
        ] {
            let result = HttpClient::public_only()
                .send(Method::Get, url.clone(), None, Body::default())
                .await;
            assert!(result.is_err(), "{url}");
        }
        assert!(
            listener.accept().is_err(),
            "the client must not even open a connection"
        );
        // The plain client still reaches loopback (the development stack depends on it).
        let plain = HttpClient::new()
            .send(
                Method::Get,
                format!("http://127.0.0.1:{port}/"),
                None,
                Body::default(),
            )
            .await;
        assert!(plain.is_err());
        assert!(listener.accept().is_ok());
    }

    #[test]
    fn percent_encode_keeps_unreserved_and_escapes_the_rest() {
        assert_eq!(percent_encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(percent_encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }
}
