//! Cross-check of the signature implementation (E05-05) against an independent one: `httpsig-hyper` (RFC 9421,
//! RustCrypto instead of `ring`). What one signs, the other has to accept, in both directions; and the independent
//! implementation has to reject what we tamper with, as a check that the tests are meaningful.

use bytes::Bytes;
use fedifinance_federation::{
    keys::SigningKey,
    signature::{
        self, ALGORITHM, MAX_VALIDITY_SECS, ParsedSignature, ReceivedRequest, SigningParams, TAG,
    },
};
use http::Request;
use http_body_util::Full;
use httpsig_hyper::{prelude::*, *};

const KEY_ID: &str = "https://acme.example/actor#key-1";
const URI: &str = "https://beta.example/inbox";
const BODY: &[u8] = br#"{"id":"https://acme.example/activities/1","type":"Create"}"#;
const NONCE: &str = "0123456789abcdef0123456789abcdef";
const CREATED: u64 = 1_800_000_000;

/// The same key in both implementations: ring's PKCS#8 holds the 32-byte seed at offset 16.
fn keys() -> (SigningKey, SecretKey, PublicKey) {
    let (key, pkcs8) = SigningKey::generate().unwrap();
    let alg = AlgorithmName::Ed25519;
    let secret = SecretKey::from_bytes(&alg, &pkcs8[16..48]).unwrap();
    let public = PublicKey::from_bytes(&alg, &key.public_key()).unwrap();
    (key, secret, public)
}

fn request(
    method: &str,
    headers: &signature::SignedHeaders,
    body: &'static [u8],
) -> Request<Full<Bytes>> {
    let mut request = Request::builder().method(method).uri(URI);
    if let Some(digest) = &headers.content_digest {
        request = request.header("content-digest", digest);
    }
    request
        .header("signature-input", &headers.signature_input)
        .header("signature", &headers.signature)
        .body(Full::new(Bytes::from_static(body)))
        .unwrap()
}

#[tokio::test]
async fn what_we_sign_the_other_implementation_verifies() {
    let (key, _, public) = keys();
    for (method, body) in [("POST", Some(BODY)), ("GET", None)] {
        let headers = signature::sign(
            &key,
            &SigningParams {
                key_id: KEY_ID,
                method,
                target_uri: URI,
                body,
                created: CREATED as i64,
                nonce: NONCE,
            },
        )
        .unwrap();
        let signed = request(method, &headers, body.unwrap_or_default());
        let name = signed
            .verify_message_signature(&public, None)
            .await
            .unwrap_or_else(|e| panic!("{method}: {e}: {headers:?}"));
        assert_eq!(name, "sig");
        if body.is_some() {
            signed.clone().verify_content_digest().await.unwrap();
        }

        // The same request with another target or method is not accepted by the other implementation either.
        let (parts, body) = signed.into_parts();
        let mut other_target = Request::from_parts(parts.clone(), body.clone());
        *other_target.uri_mut() = "https://gamma.example/inbox".parse().unwrap();
        assert!(
            other_target
                .verify_message_signature(&public, None)
                .await
                .is_err()
        );
        let mut other_method = Request::from_parts(parts, body);
        *other_method.method_mut() = http::Method::PUT;
        assert!(
            other_method
                .verify_message_signature(&public, None)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn what_the_other_implementation_signs_we_verify() {
    let (key, secret, _) = keys();
    let mut request = Request::builder()
        .method("POST")
        .uri(URI)
        .body(Full::new(Bytes::from_static(BODY)))
        .unwrap()
        .set_content_digest(&ContentDigestType::Sha256)
        .await
        .unwrap();
    let covered: Vec<_> = ["@method", "@target-uri", "content-digest"]
        .into_iter()
        .map(|name| message_component::HttpMessageComponentId::try_from(name).unwrap())
        .collect();
    let mut params = HttpSignatureParams::try_new(&covered).unwrap();
    params
        .set_created(CREATED)
        .set_expires(CREATED + MAX_VALIDITY_SECS as u64)
        .set_nonce(NONCE)
        .set_alg(&AlgorithmName::Ed25519)
        .set_keyid(KEY_ID)
        .set_tag(TAG);
    request
        .set_message_signature(&params, &secret, Some("sig"))
        .await
        .unwrap();

    let header = |name: &str| request.headers()[name].to_str().unwrap().to_owned();
    let (digest, input, signature) = (
        header("content-digest"),
        header("signature-input"),
        header("signature"),
    );
    assert!(input.contains(&format!("alg=\"{ALGORITHM}\"")), "{input}");

    let parsed = ParsedSignature::parse(&input, &signature, CREATED as i64 + 1).unwrap();
    assert_eq!(
        (parsed.key_id.as_str(), parsed.nonce.as_str()),
        (KEY_ID, NONCE)
    );
    let received = ReceivedRequest {
        method: "POST",
        target_uri: URI,
        content_digest: Some(&digest),
        body: BODY,
    };
    assert_eq!(parsed.verify(&key.public_key(), &received), Ok(()));
    assert_eq!(digest, signature::content_digest(BODY));

    let tampered = ReceivedRequest {
        body: br#"{"type":"Delete"}"#,
        ..received.clone()
    };
    assert!(parsed.verify(&key.public_key(), &tampered).is_err());
    let other_target = ReceivedRequest {
        target_uri: "https://gamma.example/inbox",
        ..received
    };
    assert!(parsed.verify(&key.public_key(), &other_target).is_err());
}
