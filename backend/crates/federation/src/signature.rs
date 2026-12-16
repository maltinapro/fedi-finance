//! HTTP message signatures (RFC 9421) with Ed25519, for requests between instances (E05-05).
//!
//! A fixed profile, so that there is little to get wrong (docs/federation.md, "Signaturen"):
//!
//! * Signature label `sig`, exactly one signature per request, `alg="ed25519"`, `tag="fedifinance/1"`.
//! * Covered components: `@method`, `@target-uri` and, for every request with a body, `content-digest`
//!   (RFC 9530, SHA-256). `@target-uri` is the full URL, so a signature is only good for one recipient.
//! * Parameters `created`, `expires`, `nonce` and `keyid` are all required. The validity is at most
//!   [`MAX_VALIDITY_SECS`]; the nonce lets the recipient reject a replay inside that window (the nonce store is the
//!   business of the backend, this module only checks that there is a well-formed one).
//!
//! The module works on strings and byte slices and takes the current time as an argument; HTTP types, the
//! database and the discovery of keys live in `fedifinance-api`.

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};

use crate::keys::{self, SigningKey};

/// The only signature label.
pub const LABEL: &str = "sig";
/// The only algorithm (RFC 9421, section 3.3.6).
pub const ALGORITHM: &str = "ed25519";
/// The application tag; a signature made for another purpose is rejected.
pub const TAG: &str = "fedifinance/1";
/// How long a signature is valid at most (`expires` − `created`), and how long a signer makes it valid.
pub const MAX_VALIDITY_SECS: i64 = 300;
/// How far the clock of the other instance may differ from ours.
pub const CLOCK_SKEW_SECS: i64 = 60;

const METHOD: &str = "@method";
const TARGET_URI: &str = "@target-uri";
const CONTENT_DIGEST: &str = "content-digest";
const SIGNATURE_PARAMS: &str = "@signature-params";
const DIGEST_ALGORITHM: &str = "sha-256";
const ED25519_SIGNATURE_LEN: usize = 64;
const MIN_NONCE_LEN: usize = 16;
const MAX_NONCE_LEN: usize = 64;
const MAX_KEY_ID_LEN: usize = 512;
/// Longest `Signature-Input` or `Signature` header that is looked at; a real one has well below 1 KiB.
pub const MAX_HEADER_LEN: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SignatureError {
    /// A header is not valid Structured Fields (RFC 8941) or lacks a required parameter.
    #[error("malformed signature: {0}")]
    Malformed(String),
    /// Well-formed, but outside of the profile: other algorithm, label, tag, covered components or several signatures.
    #[error("unsupported signature: {0}")]
    Unsupported(String),
    #[error("the signature is not valid yet (`created` is in the future)")]
    NotYetValid,
    #[error("the signature has expired")]
    Expired,
    #[error("the signature is valid for longer than {MAX_VALIDITY_SECS} seconds")]
    TooLong,
    /// The request has a body, but the signature does not cover its digest, or the header is missing.
    #[error("missing content digest: {0}")]
    MissingDigest(String),
    #[error("the content digest does not match the body")]
    DigestMismatch,
    #[error("the signature does not match the request")]
    BadSignature,
    #[error("the system random generator failed")]
    Random,
}

fn malformed(reason: impl Into<String>) -> SignatureError {
    SignatureError::Malformed(reason.into())
}

fn unsupported(reason: impl Into<String>) -> SignatureError {
    SignatureError::Unsupported(reason.into())
}

/// A fresh nonce: 128 random bits in hexadecimal.
pub fn new_nonce() -> Result<String, SignatureError> {
    let mut bytes = [0; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| SignatureError::Random)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The `Content-Digest` header value for `body`: `sha-256=:<base64>:` (RFC 9530).
pub fn content_digest(body: &[u8]) -> String {
    format!(
        "{DIGEST_ALGORITHM}=:{}:",
        STANDARD.encode(digest::digest(&digest::SHA256, body))
    )
}

/// What is signed.
#[derive(Debug, Clone)]
pub struct SigningParams<'a> {
    /// `keyid`: the actor URL with the fragment of the key (`keys::key_id`).
    pub key_id: &'a str,
    /// `POST`
    pub method: &'a str,
    /// The full URL the request goes to, exactly as it is sent.
    pub target_uri: &'a str,
    /// The body, if the request has one; then `Content-Digest` is added and covered.
    pub body: Option<&'a [u8]>,
    /// Unix time of the signature; it is valid for [`MAX_VALIDITY_SECS`] from then on.
    pub created: i64,
    /// A value that is never used twice with this key, see [`new_nonce`].
    pub nonce: &'a str,
}

/// The headers of a signed request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedHeaders {
    /// `Content-Digest`, present if the request has a body.
    pub content_digest: Option<String>,
    /// `Signature-Input`
    pub signature_input: String,
    /// `Signature`
    pub signature: String,
}

/// Signs a request with the key of the instance.
pub fn sign(key: &SigningKey, params: &SigningParams<'_>) -> Result<SignedHeaders, SignatureError> {
    let content_digest = params.body.map(content_digest);
    let mut covered = vec![METHOD, TARGET_URI];
    if content_digest.is_some() {
        covered.push(CONTENT_DIGEST);
    }
    let signature_params = SignatureParams {
        covered: covered.into_iter().map(str::to_owned).collect(),
        created: params.created,
        expires: params.created + MAX_VALIDITY_SECS,
        nonce: params.nonce.to_owned(),
        key_id: params.key_id.to_owned(),
        order: DEFAULT_ORDER
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
    };
    check_nonce(&signature_params.nonce)?;
    check_key_id(&signature_params.key_id)?;
    let params_line = signature_params.serialize()?;
    let base = signature_base(
        params.method,
        params.target_uri,
        content_digest.as_deref(),
        &params_line,
    )?;
    Ok(SignedHeaders {
        content_digest,
        signature_input: format!("{LABEL}={params_line}"),
        signature: format!("{LABEL}=:{}:", STANDARD.encode(key.sign(&base))),
    })
}

/// A request as the recipient sees it.
#[derive(Debug, Clone)]
pub struct ReceivedRequest<'a> {
    pub method: &'a str,
    /// The full URL of this request, built from the configured origin of the instance, not from what the client
    /// claims (`Host` header).
    pub target_uri: &'a str,
    /// The `Content-Digest` header, if there is one.
    pub content_digest: Option<&'a str>,
    pub body: &'a [u8],
}

/// A signature that is well-formed, inside of the profile and currently valid, but not yet checked against a key.
/// The caller reads [`key_id`](Self::key_id), finds the public key, and calls [`verify`](Self::verify).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSignature {
    pub key_id: String,
    pub created: i64,
    pub expires: i64,
    /// Never seen before with this key, or the request is a replay: the caller has to check.
    pub nonce: String,
    covers_digest: bool,
    params_line: String,
    signature: Vec<u8>,
}

impl ParsedSignature {
    /// Parses the headers `Signature-Input` and `Signature` and checks the profile and the validity at `now`
    /// (Unix time). Cheap, so it is done before any key is fetched.
    pub fn parse(signature_input: &str, signature: &str, now: i64) -> Result<Self, SignatureError> {
        if signature_input.len() > MAX_HEADER_LEN || signature.len() > MAX_HEADER_LEN {
            return Err(malformed(format!(
                "the signature headers must be at most {MAX_HEADER_LEN} bytes"
            )));
        }
        let params = SignatureParams::parse(signature_input)?;
        let covers_digest = match params
            .covered
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()[..]
        {
            [METHOD, TARGET_URI] => false,
            [METHOD, TARGET_URI, CONTENT_DIGEST] => true,
            _ => {
                return Err(unsupported(format!(
                    "the signature must cover exactly {METHOD}, {TARGET_URI} and, with a body, {CONTENT_DIGEST}"
                )));
            }
        };
        if params.expires <= params.created {
            return Err(malformed("`expires` must be after `created`"));
        }
        if params.expires - params.created > MAX_VALIDITY_SECS {
            return Err(SignatureError::TooLong);
        }
        if params.created > now + CLOCK_SKEW_SECS {
            return Err(SignatureError::NotYetValid);
        }
        if now > params.expires + CLOCK_SKEW_SECS {
            return Err(SignatureError::Expired);
        }
        check_nonce(&params.nonce)?;
        check_key_id(&params.key_id)?;
        let signature = parse_signature(signature)?;
        Ok(Self {
            covers_digest,
            params_line: params.serialize()?,
            key_id: params.key_id,
            created: params.created,
            expires: params.expires,
            nonce: params.nonce,
            signature,
        })
    }

    /// Until when the nonce has to be remembered (Unix time): after that the signature is rejected anyway.
    pub fn nonce_expires(&self) -> i64 {
        self.expires + CLOCK_SKEW_SECS
    }

    /// Checks the body against its digest and the signature against `public_key`.
    pub fn verify(
        &self,
        public_key: &[u8],
        request: &ReceivedRequest<'_>,
    ) -> Result<(), SignatureError> {
        let needs_digest = !request.body.is_empty() || !matches!(request.method, "GET" | "HEAD");
        if needs_digest && !self.covers_digest {
            return Err(SignatureError::MissingDigest(
                "the signature does not cover `content-digest`".to_owned(),
            ));
        }
        let digest = if self.covers_digest {
            let header = request.content_digest.ok_or_else(|| {
                SignatureError::MissingDigest("the `Content-Digest` header is missing".to_owned())
            })?;
            check_digest(header, request.body)?;
            Some(header.trim())
        } else {
            None
        };
        let base = signature_base(
            request.method,
            request.target_uri,
            digest,
            &self.params_line,
        )?;
        keys::verify(public_key, &base, &self.signature).map_err(|_| SignatureError::BadSignature)
    }
}

/// Compares the `sha-256` member of a `Content-Digest` header with the body. Other algorithms are ignored, but
/// there has to be a `sha-256` member.
fn check_digest(header: &str, body: &[u8]) -> Result<(), SignatureError> {
    let mut expected = None;
    for member in header.split(',') {
        let Some((name, value)) = member.trim().split_once('=') else {
            return Err(malformed("`Content-Digest` is not a dictionary"));
        };
        if name == DIGEST_ALGORITHM {
            if expected.is_some() {
                return Err(malformed("`Content-Digest` has `sha-256` twice"));
            }
            expected = Some(byte_sequence(value, "`Content-Digest`")?);
        }
    }
    let expected = expected.ok_or_else(|| {
        SignatureError::MissingDigest("`Content-Digest` has no `sha-256` member".to_owned())
    })?;
    // The digest is public data, no need for a constant-time comparison.
    if expected.as_slice() == digest::digest(&digest::SHA256, body).as_ref() {
        Ok(())
    } else {
        Err(SignatureError::DigestMismatch)
    }
}

fn parse_signature(header: &str) -> Result<Vec<u8>, SignatureError> {
    let header = header.trim();
    let value = header
        .strip_prefix(LABEL)
        .and_then(|rest| rest.strip_prefix('='))
        .ok_or_else(|| unsupported("`Signature` must contain exactly the signature `sig`"))?;
    let signature = byte_sequence(value, "`Signature`")?;
    if signature.len() != ED25519_SIGNATURE_LEN {
        return Err(malformed("an Ed25519 signature has 64 bytes"));
    }
    Ok(signature)
}

/// A Structured Fields byte sequence: `:<base64>:`.
fn byte_sequence(value: &str, what: &str) -> Result<Vec<u8>, SignatureError> {
    value
        .trim()
        .strip_prefix(':')
        .and_then(|rest| rest.strip_suffix(':'))
        .and_then(|encoded| STANDARD.decode(encoded).ok())
        .ok_or_else(|| malformed(format!("{what} is not a base64 byte sequence")))
}

fn check_nonce(nonce: &str) -> Result<(), SignatureError> {
    let valid = (MIN_NONCE_LEN..=MAX_NONCE_LEN).contains(&nonce.len())
        && nonce
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    if valid {
        Ok(())
    } else {
        Err(malformed(format!(
            "`nonce` must have {MIN_NONCE_LEN} to {MAX_NONCE_LEN} letters, digits, `-` or `_`"
        )))
    }
}

fn check_key_id(key_id: &str) -> Result<(), SignatureError> {
    if key_id.is_empty() || key_id.len() > MAX_KEY_ID_LEN {
        return Err(malformed(format!(
            "`keyid` must have 1 to {MAX_KEY_ID_LEN} characters"
        )));
    }
    Ok(())
}

/// The signature base (RFC 9421, section 2.5).
fn signature_base(
    method: &str,
    target_uri: &str,
    content_digest: Option<&str>,
    params_line: &str,
) -> Result<Vec<u8>, SignatureError> {
    let mut lines = vec![
        component_line(METHOD, method)?,
        component_line(TARGET_URI, target_uri)?,
    ];
    if let Some(digest) = content_digest {
        lines.push(component_line(CONTENT_DIGEST, digest)?);
    }
    lines.push(format!("\"{SIGNATURE_PARAMS}\": {params_line}"));
    Ok(lines.join("\n").into_bytes())
}

fn component_line(name: &str, value: &str) -> Result<String, SignatureError> {
    if value.bytes().any(|byte| byte.is_ascii_control()) {
        return Err(malformed(format!(
            "the value of {name} contains a control character"
        )));
    }
    Ok(format!("\"{name}\": {}", value.trim()))
}

/// The order of the parameters we send. It is the one in which `httpsig-hyper` rebuilds them, so that both
/// implementations agree on the signature base (RFC 9421 requires the received order to be kept).
const DEFAULT_ORDER: [&str; 6] = ["created", "expires", "nonce", "alg", "keyid", "tag"];

/// The parameters of the signature in the profile, with the order in which they were received (the signature
/// base contains the serialization of the received `Signature-Input`).
struct SignatureParams {
    covered: Vec<String>,
    created: i64,
    expires: i64,
    nonce: String,
    key_id: String,
    order: Vec<String>,
}

impl SignatureParams {
    /// `("@method" "@target-uri");created=…;expires=…;nonce="…";alg="ed25519";keyid="…";tag="…"`
    fn serialize(&self) -> Result<String, SignatureError> {
        let covered: Vec<String> = self
            .covered
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect();
        let mut line = format!("({})", covered.join(" "));
        for name in &self.order {
            let value = match name.as_str() {
                "created" => self.created.to_string(),
                "expires" => self.expires.to_string(),
                "nonce" => string_item(&self.nonce)?,
                "keyid" => string_item(&self.key_id)?,
                "alg" => string_item(ALGORITHM)?,
                "tag" => string_item(TAG)?,
                _ => return Err(malformed(format!("unknown parameter `{name}`"))),
            };
            line.push_str(&format!(";{name}={value}"));
        }
        Ok(line)
    }

    /// Parses the `Signature-Input` header: a dictionary with the one member `sig`.
    fn parse(header: &str) -> Result<Self, SignatureError> {
        let mut input = Input::new(header.trim());
        let label = input.key()?;
        if label != LABEL {
            return Err(unsupported(format!(
                "the signature must be called `{LABEL}`, not `{label}`"
            )));
        }
        input.expect(b'=')?;
        input.expect(b'(')?;
        let mut covered = Vec::new();
        loop {
            input.skip_spaces();
            if input.peek() == Some(b')') {
                input.bump();
                break;
            }
            covered.push(input.string()?);
            if !matches!(input.peek(), Some(b' ' | b')')) {
                return Err(malformed(
                    "components are separated by a space and carry no parameters",
                ));
            }
        }

        let (mut created, mut expires, mut nonce, mut key_id) = (None, None, None, None);
        let (mut algorithm, mut tag) = (None, None);
        let mut order = Vec::new();
        while input.peek() == Some(b';') {
            input.bump();
            input.skip_spaces();
            let name = input.key()?;
            if order.contains(&name) {
                return Err(malformed(format!("parameter `{name}` appears twice")));
            }
            input.expect(b'=')?;
            match name.as_str() {
                "created" => created = Some(input.integer()?),
                "expires" => expires = Some(input.integer()?),
                "nonce" => nonce = Some(input.string()?),
                "keyid" => key_id = Some(input.string()?),
                "alg" => algorithm = Some(input.string()?),
                "tag" => tag = Some(input.string()?),
                _ => return Err(unsupported(format!("unknown parameter `{name}`"))),
            }
            order.push(name);
        }
        match input.peek() {
            None => {}
            Some(b',') => return Err(unsupported("exactly one signature is accepted")),
            Some(_) => return Err(malformed("unexpected characters after the parameters")),
        }

        let missing = |name: &str| malformed(format!("`{name}` is required"));
        let algorithm = algorithm.ok_or_else(|| missing("alg"))?;
        if algorithm != ALGORITHM {
            return Err(unsupported(format!(
                "`alg` must be `{ALGORITHM}`, not `{algorithm}`"
            )));
        }
        let tag = tag.ok_or_else(|| missing("tag"))?;
        if tag != TAG {
            return Err(unsupported(format!("`tag` must be `{TAG}`")));
        }
        Ok(Self {
            covered,
            created: created.ok_or_else(|| missing("created"))?,
            expires: expires.ok_or_else(|| missing("expires"))?,
            nonce: nonce.ok_or_else(|| missing("nonce"))?,
            key_id: key_id.ok_or_else(|| missing("keyid"))?,
            order,
        })
    }
}

/// An sf-string (RFC 8941, section 3.3.3): printable ASCII in quotes, `\` and `"` escaped.
fn string_item(value: &str) -> Result<String, SignatureError> {
    if !value.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
        return Err(malformed("only printable ASCII is allowed in a parameter"));
    }
    Ok(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

/// The little of Structured Fields (RFC 8941) that the profile needs.
struct Input<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Input<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            position: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn bump(&mut self) {
        self.position += 1;
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(b' ') {
            self.bump();
        }
    }

    fn expect(&mut self, expected: u8) -> Result<(), SignatureError> {
        if self.peek() == Some(expected) {
            self.bump();
            Ok(())
        } else {
            Err(malformed(format!(
                "`Signature-Input`: expected `{}` at position {}",
                char::from(expected),
                self.position
            )))
        }
    }

    /// A key: `[a-z*][a-z0-9_.*-]*`.
    fn key(&mut self) -> Result<String, SignatureError> {
        let start = self.position;
        while let Some(byte) = self.peek() {
            let valid = byte.is_ascii_lowercase()
                || byte == b'*'
                || (self.position > start
                    && (byte.is_ascii_digit() || matches!(byte, b'_' | b'.' | b'-')));
            if !valid {
                break;
            }
            self.bump();
        }
        if self.position == start {
            return Err(malformed("`Signature-Input`: a name is missing"));
        }
        Ok(String::from_utf8_lossy(&self.bytes[start..self.position]).into_owned())
    }

    fn string(&mut self) -> Result<String, SignatureError> {
        self.expect(b'"')?;
        let mut value = Vec::new();
        loop {
            let byte = self
                .peek()
                .ok_or_else(|| malformed("`Signature-Input`: a string is not terminated"))?;
            self.bump();
            match byte {
                b'"' => break,
                b'\\' => match self.peek() {
                    Some(escaped @ (b'"' | b'\\')) => {
                        value.push(escaped);
                        self.bump();
                    }
                    _ => return Err(malformed("`Signature-Input`: invalid escape in a string")),
                },
                0x20..=0x7e => value.push(byte),
                _ => {
                    return Err(malformed(
                        "`Signature-Input`: invalid character in a string",
                    ));
                }
            }
        }
        String::from_utf8(value).map_err(|_| malformed("`Signature-Input`: invalid string"))
    }

    /// An integer of at most 15 digits.
    fn integer(&mut self) -> Result<i64, SignatureError> {
        let start = self.position;
        if self.peek() == Some(b'-') {
            self.bump();
        }
        let digits = self.position;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.bump();
        }
        if self.position == digits || self.position - digits > 15 {
            return Err(malformed("`Signature-Input`: invalid integer"));
        }
        String::from_utf8_lossy(&self.bytes[start..self.position])
            .parse()
            .map_err(|_| malformed("`Signature-Input`: invalid integer"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_ID: &str = "https://acme.example/actor#key-1";
    const URI: &str = "https://beta.example/inbox";
    const NOW: i64 = 1_800_000_000;
    const BODY: &[u8] = br#"{"type":"Create"}"#;

    struct Fixture {
        key: SigningKey,
        headers: SignedHeaders,
    }

    fn signed(method: &str, body: Option<&[u8]>) -> Fixture {
        let (key, _) = SigningKey::generate().unwrap();
        let headers = sign(
            &key,
            &SigningParams {
                key_id: KEY_ID,
                method,
                target_uri: URI,
                body,
                created: NOW,
                nonce: &new_nonce().unwrap(),
            },
        )
        .unwrap();
        Fixture { key, headers }
    }

    impl Fixture {
        fn request<'a>(&'a self, method: &'a str, body: &'a [u8]) -> ReceivedRequest<'a> {
            ReceivedRequest {
                method,
                target_uri: URI,
                content_digest: self.headers.content_digest.as_deref(),
                body,
            }
        }

        fn parse(&self, now: i64) -> Result<ParsedSignature, SignatureError> {
            ParsedSignature::parse(&self.headers.signature_input, &self.headers.signature, now)
        }

        fn verify(&self, request: &ReceivedRequest<'_>) -> Result<(), SignatureError> {
            self.parse(NOW)?.verify(&self.key.public_key(), request)
        }
    }

    #[test]
    fn a_post_with_a_body_is_signed_and_verified() {
        let signed = signed("POST", Some(BODY));
        assert_eq!(
            signed.headers.content_digest.as_deref(),
            Some(content_digest(BODY).as_str())
        );
        assert!(
            signed
                .headers
                .signature_input
                .starts_with(r#"sig=("@method" "@target-uri" "content-digest");created=1800000000;expires=1800000300;nonce=""#),
            "{}",
            signed.headers.signature_input
        );
        assert!(signed.headers.signature_input.ends_with(&format!(
            r#";alg="ed25519";keyid="{KEY_ID}";tag="fedifinance/1""#
        )));
        assert!(signed.headers.signature.starts_with("sig=:"));

        let parsed = signed.parse(NOW).unwrap();
        assert_eq!(parsed.key_id, KEY_ID);
        assert_eq!((parsed.created, parsed.expires), (NOW, NOW + 300));
        assert_eq!(parsed.nonce_expires(), NOW + 300 + CLOCK_SKEW_SECS);
        assert_eq!(signed.verify(&signed.request("POST", BODY)), Ok(()));
    }

    #[test]
    fn a_get_without_a_body_needs_no_digest() {
        let signed = signed("GET", None);
        assert_eq!(signed.headers.content_digest, None);
        assert!(!signed.headers.signature_input.contains("content-digest"));
        assert_eq!(signed.verify(&signed.request("GET", b"")), Ok(()));
        // A body that the signature does not cover is not accepted.
        assert!(matches!(
            signed.verify(&signed.request("GET", b"x")),
            Err(SignatureError::MissingDigest(_))
        ));
        // A POST has to cover its body even if it is empty.
        let signed_post = self::signed("POST", None);
        assert!(matches!(
            signed_post.verify(&signed_post.request("POST", b"")),
            Err(SignatureError::MissingDigest(_))
        ));
    }

    #[test]
    fn every_signature_has_its_own_nonce() {
        let (a, b) = (new_nonce().unwrap(), new_nonce().unwrap());
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
        assert_eq!(check_nonce(&a), Ok(()));
    }

    #[test]
    fn a_changed_request_is_rejected() {
        let signed = signed("POST", Some(BODY));
        let request = signed.request("POST", BODY);

        // Another method or target: a signature is good for one request to one recipient.
        let other_method = ReceivedRequest {
            method: "PUT",
            ..request.clone()
        };
        let other_target = ReceivedRequest {
            target_uri: "https://gamma.example/inbox",
            ..request.clone()
        };
        let other_path = ReceivedRequest {
            target_uri: "https://beta.example/outbox",
            ..request.clone()
        };
        for tampered in [other_method, other_target, other_path] {
            assert_eq!(signed.verify(&tampered), Err(SignatureError::BadSignature));
        }

        // Another body: the digest header no longer matches …
        let other_body = ReceivedRequest {
            body: br#"{"type":"Delete"}"#,
            ..request.clone()
        };
        assert_eq!(
            signed.verify(&other_body),
            Err(SignatureError::DigestMismatch)
        );
        // … and a forged digest header for the other body is not covered by the signature.
        let forged = content_digest(br#"{"type":"Delete"}"#);
        let forged_digest = ReceivedRequest {
            body: br#"{"type":"Delete"}"#,
            content_digest: Some(&forged),
            ..request.clone()
        };
        assert_eq!(
            signed.verify(&forged_digest),
            Err(SignatureError::BadSignature)
        );
    }

    #[test]
    fn a_wrong_key_is_rejected() {
        let signed = signed("POST", Some(BODY));
        let (other, _) = SigningKey::generate().unwrap();
        assert_eq!(
            signed
                .parse(NOW)
                .unwrap()
                .verify(&other.public_key(), &signed.request("POST", BODY)),
            Err(SignatureError::BadSignature)
        );
    }

    #[test]
    fn the_content_digest_header_is_checked() {
        let signed = signed("POST", Some(BODY));
        let parsed = signed.parse(NOW).unwrap();
        let verify = |header: Option<&str>| {
            parsed.verify(
                &signed.key.public_key(),
                &ReceivedRequest {
                    content_digest: header,
                    ..signed.request("POST", BODY)
                },
            )
        };
        assert!(matches!(
            verify(None),
            Err(SignatureError::MissingDigest(_))
        ));
        for header in ["", "sha-256", "sha-256=abc", "sha-256=:!!:", "x"] {
            assert!(
                matches!(verify(Some(header)), Err(SignatureError::Malformed(_))),
                "{header}"
            );
        }
        let wrong = content_digest(b"other");
        assert_eq!(verify(Some(&wrong)), Err(SignatureError::DigestMismatch));
        assert!(matches!(
            verify(Some("sha-512=:AAAA:")),
            Err(SignatureError::MissingDigest(_))
        ));
        let twice = format!("{0}, {0}", content_digest(BODY));
        assert!(matches!(
            verify(Some(&twice)),
            Err(SignatureError::Malformed(_))
        ));
        // Other algorithms next to `sha-256` do no harm, but they are not the ones signed either.
        let extra = format!("sha-512=:AAAA:, {}", content_digest(BODY));
        assert_eq!(verify(Some(&extra)), Err(SignatureError::BadSignature));
    }

    #[test]
    fn the_validity_window_is_enforced() {
        let signed = signed("GET", None);
        let created = NOW;
        assert!(signed.parse(created).is_ok());
        assert!(signed.parse(created - CLOCK_SKEW_SECS).is_ok());
        assert!(
            signed
                .parse(created + MAX_VALIDITY_SECS + CLOCK_SKEW_SECS)
                .is_ok()
        );
        assert_eq!(
            signed.parse(created - CLOCK_SKEW_SECS - 1),
            Err(SignatureError::NotYetValid)
        );
        assert_eq!(
            signed.parse(created + MAX_VALIDITY_SECS + CLOCK_SKEW_SECS + 1),
            Err(SignatureError::Expired)
        );
    }

    fn rewrite(headers: &SignedHeaders, from: &str, to: &str) -> String {
        assert!(headers.signature_input.contains(from), "{from}");
        headers.signature_input.replacen(from, to, 1)
    }

    #[test]
    fn a_signature_that_is_valid_for_too_long_or_backwards_is_rejected() {
        let signed = signed("GET", None);
        let parse = |input: String| ParsedSignature::parse(&input, &signed.headers.signature, NOW);
        assert_eq!(
            parse(rewrite(
                &signed.headers,
                "expires=1800000300",
                "expires=1800000301"
            )),
            Err(SignatureError::TooLong)
        );
        assert!(matches!(
            parse(rewrite(
                &signed.headers,
                "expires=1800000300",
                "expires=1800000000"
            )),
            Err(SignatureError::Malformed(_))
        ));
        assert!(matches!(
            parse(rewrite(
                &signed.headers,
                "expires=1800000300",
                "expires=1799999999"
            )),
            Err(SignatureError::Malformed(_))
        ));
    }

    #[test]
    fn changed_parameters_break_the_signature() {
        let signed = signed("GET", None);
        let request = signed.request("GET", b"");
        let verify = |input: String| {
            ParsedSignature::parse(&input, &signed.headers.signature, NOW)?
                .verify(&signed.key.public_key(), &request)
        };
        // Moving the window forward to make an old signature "fresh" does not work.
        assert_eq!(
            verify(rewrite(
                &signed.headers,
                "created=1800000000;expires=1800000300",
                "created=1800000010;expires=1800000310"
            )),
            Err(SignatureError::BadSignature)
        );
        assert_eq!(
            verify(rewrite(
                &signed.headers,
                KEY_ID,
                "https://evil.example/actor#key-1"
            )),
            Err(SignatureError::BadSignature)
        );
        // The received order of the parameters is what was signed.
        let reordered = rewrite(
            &signed.headers,
            "created=1800000000;expires=1800000300",
            "expires=1800000300;created=1800000000",
        );
        assert_eq!(verify(reordered), Err(SignatureError::BadSignature));
    }

    #[test]
    fn signatures_outside_of_the_profile_are_rejected() {
        let signed = signed("POST", Some(BODY));
        let parse = |input: String| ParsedSignature::parse(&input, &signed.headers.signature, NOW);
        let unsupported = |result: Result<ParsedSignature, SignatureError>| {
            assert!(
                matches!(result, Err(SignatureError::Unsupported(_))),
                "{result:?}"
            );
        };
        unsupported(parse(rewrite(
            &signed.headers,
            r#"alg="ed25519""#,
            r#"alg="rsa-v1_5-sha256""#,
        )));
        unsupported(parse(rewrite(
            &signed.headers,
            r#"tag="fedifinance/1""#,
            r#"tag="other""#,
        )));
        unsupported(parse(
            signed.headers.signature_input.replacen("sig=", "sig2=", 1),
        ));
        unsupported(parse(rewrite(&signed.headers, r#""@method" "#, "")));
        unsupported(parse(rewrite(
            &signed.headers,
            r#""content-digest""#,
            r#""content-digest" "date""#,
        )));
        unsupported(parse(format!(
            "{}, other=();created=1",
            signed.headers.signature_input
        )));
        unsupported(parse(format!("{};extra=1", signed.headers.signature_input)));
        // Dropping `content-digest` from the covered components is no way around the digest.
        let without_digest = parse(rewrite(&signed.headers, r#" "content-digest""#, "")).unwrap();
        assert!(matches!(
            without_digest.verify(&signed.key.public_key(), &signed.request("POST", BODY)),
            Err(SignatureError::MissingDigest(_))
        ));
        // The label of the `Signature` header counts as well.
        unsupported(ParsedSignature::parse(
            &signed.headers.signature_input,
            &signed.headers.signature.replacen("sig=", "other=", 1),
            NOW,
        ));
    }

    #[test]
    fn malformed_headers_are_rejected() {
        let signed = signed("POST", Some(BODY));
        let input = &signed.headers.signature_input;
        for broken in [
            String::new(),
            "sig".to_owned(),
            "sig=".to_owned(),
            "sig=(".to_owned(),
            "sig=\"@method\"".to_owned(),
            input.replacen("sig=(", "sig=(\"@method\"\"@target-uri\" ", 1),
            input.replacen(";created=1800000000", "", 1),
            input.replacen(";expires=1800000300", "", 1),
            input.replacen("created=1800000000", "created=soon", 1),
            input.replacen("created=1800000000", "created=1.5", 1),
            input.replacen("created=1800000000", "created=1234567890123456", 1),
            input.replacen(";created=1800000000", ";created", 1),
            format!("{input};created=1800000000"),
            input.replacen(r#"nonce=""#, r#"nonce="\x"#, 1),
            input.replacen(KEY_ID, "", 1),
            input.replace('"', ""),
        ] {
            let result = ParsedSignature::parse(&broken, &signed.headers.signature, NOW);
            assert!(
                matches!(result, Err(SignatureError::Malformed(_))),
                "{broken}: {result:?}"
            );
        }
        // Oversized headers are refused before they are parsed.
        let huge = format!("{input};x=\"{}\"", "a".repeat(MAX_HEADER_LEN));
        assert!(matches!(
            ParsedSignature::parse(&huge, &signed.headers.signature, NOW),
            Err(SignatureError::Malformed(_))
        ));
        let huge_signature = format!("sig=:{}:", "A".repeat(MAX_HEADER_LEN));
        assert!(matches!(
            ParsedSignature::parse(input, &huge_signature, NOW),
            Err(SignatureError::Malformed(_))
        ));
        // Whitespace around the header value is not part of it.
        let padded = format!(" {input}\n");
        assert!(ParsedSignature::parse(&padded, &signed.headers.signature, NOW).is_ok());
        let parse_signature = |signature: &str| ParsedSignature::parse(input, signature, NOW);
        let bytes = STANDARD.encode([7; 64]);
        assert!(parse_signature(&format!("sig=:{bytes}:")).is_ok());
        for broken in [
            String::new(),
            "sig=".to_owned(),
            format!("sig={bytes}"),
            format!("sig=:{bytes}"),
            "sig=:!!!:".to_owned(),
            format!("sig=:{}:", STANDARD.encode([7; 63])),
            format!("sig=:{}:", STANDARD.encode([7; 65])),
        ] {
            assert!(parse_signature(&broken).is_err(), "{broken}");
        }
    }

    fn params<'a>(key_id: &'a str, nonce: &'a str) -> SigningParams<'a> {
        SigningParams {
            key_id,
            method: "GET",
            target_uri: URI,
            body: None,
            created: NOW,
            nonce,
        }
    }

    #[test]
    fn nonces_and_key_ids_are_checked_when_signing_and_parsing() {
        let (key, _) = SigningKey::generate().unwrap();
        let nonce = "0123456789abcdef";
        assert!(sign(&key, &params(KEY_ID, nonce)).is_ok());
        let too_long = "a".repeat(65);
        for bad in [
            "",
            "short",
            "0123456789abcde!",
            "0123456789abcdef\"",
            &too_long,
        ] {
            assert!(sign(&key, &params(KEY_ID, bad)).is_err(), "{bad}");
        }
        assert!(sign(&key, &params("", nonce)).is_err());
        assert!(sign(&key, &params("é", nonce)).is_err());
        let long = "k".repeat(MAX_KEY_ID_LEN + 1);
        assert!(sign(&key, &params(&long, nonce)).is_err());
        assert!(
            sign(
                &key,
                &SigningParams {
                    target_uri: "https://x/\n",
                    ..params(KEY_ID, nonce)
                }
            )
            .is_err()
        );
    }

    #[test]
    fn quotes_in_a_key_id_are_escaped() {
        let (key, _) = SigningKey::generate().unwrap();
        let key_id = r#"https://acme.example/actor#k"\1"#;
        let headers = sign(
            &key,
            &SigningParams {
                key_id,
                method: "GET",
                target_uri: URI,
                body: None,
                created: NOW,
                nonce: "0123456789abcdef",
            },
        )
        .unwrap();
        let parsed =
            ParsedSignature::parse(&headers.signature_input, &headers.signature, NOW).unwrap();
        assert_eq!(parsed.key_id, key_id);
        assert_eq!(
            parsed.verify(
                &key.public_key(),
                &ReceivedRequest {
                    method: "GET",
                    target_uri: URI,
                    content_digest: None,
                    body: b"",
                }
            ),
            Ok(())
        );
    }

    #[test]
    fn the_digest_matches_the_rfc_9530_example() {
        // RFC 9530, appendix B.1: the body `{"hello": "world"}` followed by a newline.
        assert_eq!(
            content_digest(b"{\"hello\": \"world\"}\n"),
            "sha-256=:RK/0qy18MlBSVnWgjwz6lZEWjP/lF5HF9bvEF8FabDg=:"
        );
    }
}
