//! Bucket `data` (docs/storage.md, section 3): current, replaceable files such as the company logo (E04-13).
//!
//! Plain S3 REST calls signed with AWS Signature Version 4 (header-based, `x-amz-content-sha256` over the payload),
//! sent through the shared [`HttpClient`]. The browser never talks to S3; everything goes through the API. The full
//! storage abstraction with the archive bucket (Object Lock) follows in E08-01 and builds on this client.

use fedifinance_common::config::{Secret, StorageConfig};
use ring::{digest, hmac};
use time::OffsetDateTime;

use crate::auth::http::{HttpClient, Method};

/// An object read from the bucket.
#[derive(Debug, Clone)]
pub struct Object {
    pub content_type: Option<String>,
    pub bytes: Vec<u8>,
}

/// Access to the bucket `data` of the tenant.
pub struct DataStore {
    http: HttpClient,
    endpoint: String,
    region: String,
    bucket: String,
    path_style: bool,
    access_key_id: String,
    secret_access_key: Secret,
}

impl DataStore {
    pub fn new(http: HttpClient, config: &StorageConfig) -> Self {
        Self {
            http,
            endpoint: config.endpoint.clone(),
            region: config.region.clone(),
            bucket: config.data_bucket.clone(),
            path_style: config.force_path_style,
            access_key_id: config.data_access_key_id.clone(),
            secret_access_key: config.data_secret_access_key.clone(),
        }
    }

    /// Stores `bytes` under `key`, replacing an existing object.
    pub async fn put(&self, key: &str, content_type: &str, bytes: Vec<u8>) -> Result<(), String> {
        let headers = vec![("content-type".to_owned(), content_type.to_owned())];
        let response = self
            .call(Method::Put, key, headers, bytes, 64 * 1024)
            .await?;
        if response.is_success() {
            Ok(())
        } else {
            Err(format!(
                "storing `{key}` in bucket `{}` failed with status {}",
                self.bucket, response.status
            ))
        }
    }

    /// Reads the object `key`; `None` if it does not exist. Objects larger than `limit` bytes are an error.
    pub async fn get(&self, key: &str, limit: u64) -> Result<Option<Object>, String> {
        let response = self
            .call(Method::Get, key, Vec::new(), Vec::new(), limit)
            .await?;
        match response.status {
            200 => Ok(Some(Object {
                content_type: response.content_type,
                bytes: response.body,
            })),
            404 => Ok(None),
            status => Err(format!(
                "reading `{key}` from bucket `{}` failed with status {status}",
                self.bucket
            )),
        }
    }

    async fn call(
        &self,
        method: Method,
        key: &str,
        extra_headers: Vec<(String, String)>,
        body: Vec<u8>,
        limit: u64,
    ) -> Result<crate::auth::http::HttpResponse, String> {
        let (scheme, authority) = self
            .endpoint
            .split_once("://")
            .ok_or_else(|| format!("invalid S3 endpoint `{}`", self.endpoint))?;
        let (host, path) = if self.path_style {
            (
                authority.to_owned(),
                format!("/{}/{}", self.bucket, uri_encode_path(key)),
            )
        } else {
            (
                format!("{}.{authority}", self.bucket),
                format!("/{}", uri_encode_path(key)),
            )
        };
        let url = format!("{scheme}://{host}{path}");
        let request = Request {
            method,
            host: &host,
            path: &path,
            headers: extra_headers,
            payload: &body,
        };
        let headers = request.sign(
            &self.access_key_id,
            self.secret_access_key.expose(),
            &self.region,
            OffsetDateTime::now_utc(),
        );
        self.http.exchange(method, url, headers, body, limit).await
    }
}

/// A request to be signed with AWS Signature Version 4.
struct Request<'a> {
    method: Method,
    host: &'a str,
    /// Already URI-encoded absolute path.
    path: &'a str,
    /// Further headers to sign and send (lower-case names).
    headers: Vec<(String, String)>,
    payload: &'a [u8],
}

impl Request<'_> {
    /// Returns the headers to send: the given ones plus `x-amz-date`, `x-amz-content-sha256` and `authorization`.
    /// `host` is signed but set by the HTTP client from the URL.
    fn sign(
        self,
        access_key_id: &str,
        secret_access_key: &str,
        region: &str,
        now: OffsetDateTime,
    ) -> Vec<(String, String)> {
        let now = now.to_offset(time::UtcOffset::UTC);
        let amz_date = format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        let date = &amz_date[..8];
        let payload_hash = hex(digest::digest(&digest::SHA256, self.payload).as_ref());

        let mut headers = self.headers;
        headers.push(("x-amz-content-sha256".to_owned(), payload_hash.clone()));
        headers.push(("x-amz-date".to_owned(), amz_date.clone()));
        let mut signed: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
            .chain([("host".to_owned(), self.host.to_owned())])
            .collect();
        signed.sort();
        let canonical_headers: String = signed
            .iter()
            .map(|(name, value)| format!("{name}:{value}\n"))
            .collect();
        let signed_headers = signed
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(";");
        let method = match self.method {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        };
        let canonical_request = format!(
            "{method}\n{}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}",
            self.path
        );
        let scope = format!("{date}/{region}/s3/aws4_request");
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            hex(digest::digest(&digest::SHA256, canonical_request.as_bytes()).as_ref())
        );
        let mut key = format!("AWS4{secret_access_key}").into_bytes();
        for part in [date, region, "s3", "aws4_request"] {
            key = hmac_sha256(&key, part.as_bytes());
        }
        let signature = hex(&hmac_sha256(&key, string_to_sign.as_bytes()));
        headers.push((
            "authorization".to_owned(),
            format!(
                "AWS4-HMAC-SHA256 Credential={access_key_id}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
            ),
        ));
        headers
    }
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), data)
        .as_ref()
        .to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// URI-encodes an object key for the path (S3 rules: everything but unreserved characters and `/`).
fn uri_encode_path(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for byte in key.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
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

    fn may_24_2013() -> OffsetDateTime {
        time::Date::from_calendar_date(2013, time::Month::May, 24)
            .unwrap()
            .midnight()
            .assume_utc()
    }

    // Example credentials and signatures from the AWS documentation "Signature Calculations for the Authorization
    // Header: Transferring Payload in a Single Chunk (AWS Signature Version 4)".
    const ACCESS_KEY: &str = "AKIAIOSFODNN7EXAMPLE";
    const SECRET_KEY: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

    fn authorization(headers: &[(String, String)]) -> &str {
        &headers
            .iter()
            .find(|(name, _)| name == "authorization")
            .unwrap()
            .1
    }

    #[test]
    fn get_object_matches_the_aws_example() {
        let headers = Request {
            method: Method::Get,
            host: "examplebucket.s3.amazonaws.com",
            path: "/test.txt",
            headers: vec![("range".to_owned(), "bytes=0-9".to_owned())],
            payload: b"",
        }
        .sign(ACCESS_KEY, SECRET_KEY, "us-east-1", may_24_2013());
        assert_eq!(
            authorization(&headers),
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn put_object_matches_the_aws_example() {
        let path = format!("/{}", uri_encode_path("test$file.text"));
        assert_eq!(path, "/test%24file.text");
        let headers = Request {
            method: Method::Put,
            host: "examplebucket.s3.amazonaws.com",
            path: &path,
            headers: vec![
                (
                    "date".to_owned(),
                    "Fri, 24 May 2013 00:00:00 GMT".to_owned(),
                ),
                (
                    "x-amz-storage-class".to_owned(),
                    "REDUCED_REDUNDANCY".to_owned(),
                ),
            ],
            payload: b"Welcome to Amazon S3.",
        }
        .sign(ACCESS_KEY, SECRET_KEY, "us-east-1", may_24_2013());
        assert!(authorization(&headers).ends_with(
            "SignedHeaders=date;host;x-amz-content-sha256;x-amz-date;x-amz-storage-class, \
             Signature=98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
        ));
    }
}
