//! Token validation (E02-03) and authorization (E02-05) of the API.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode, header},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use fedifinance_api::{
    AppState, app,
    auth::{
        AuthError, Authenticated, Permission, Role, Verifier,
        jwks::{BoxFuture, DiscoveryKeySource, HttpKeySource, KeySource, parse_jwks},
    },
    error::ApiError,
};
use fedifinance_common::config::{AuthConfig, DatabaseConfig, HttpConfig, Secret};
use fedifinance_infra::db;
use http_body_util::BodyExt;
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, Ed25519KeyPair, KeyPair},
};
use serde_json::{Value, json};
use tower::ServiceExt;

const ISSUER: &str = "https://id.example.com/realms/acme";
const AUDIENCE: &str = "fedifinance-api";
const NOW: i64 = 1_700_000_000;

fn config() -> AuthConfig {
    AuthConfig {
        issuer: ISSUER.to_owned(),
        audience: AUDIENCE.to_owned(),
        jwks_url: Some(format!("{ISSUER}/protocol/openid-connect/certs")),
        service_url: ISSUER.to_owned(),
        jwks_cache: Duration::from_secs(3600),
        jwks_min_refresh: Duration::from_secs(30),
        leeway: Duration::from_secs(30),
        admin_url: ISSUER.to_owned(),
        admin_api_key: None,
        client_roles: Vec::new(),
    }
}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// An identity provider with one ES256 signing key (generated for the test, never stored).
struct TestIdp {
    kid: String,
    pair: EcdsaKeyPair,
    rng: SystemRandom,
}

impl TestIdp {
    fn new(kid: &str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .unwrap();
        Self {
            kid: kid.to_owned(),
            pair,
            rng,
        }
    }

    fn jwk(&self) -> Value {
        let point = self.pair.public_key().as_ref();
        json!({
            "kid": self.kid, "kty": "EC", "alg": "ES256", "use": "sig", "crv": "P-256",
            "x": b64(&point[1..33]), "y": b64(&point[33..65]),
        })
    }

    fn jwks(&self) -> Vec<u8> {
        json!({"keys": [self.jwk()]}).to_string().into_bytes()
    }

    fn sign_raw(&self, header: &Value, claims: &Value) -> String {
        let signed = format!(
            "{}.{}",
            b64(header.to_string().as_bytes()),
            b64(claims.to_string().as_bytes())
        );
        let signature = self.pair.sign(&self.rng, signed.as_bytes()).unwrap();
        format!("{signed}.{}", b64(signature.as_ref()))
    }

    fn sign(&self, claims: &Value) -> String {
        self.sign_raw(
            &json!({"alg": "ES256", "typ": "JWT", "kid": self.kid}),
            claims,
        )
    }
}

/// Claims of a valid access token, overridable per test.
fn claims(overrides: Value) -> Value {
    let mut claims = json!({
        "iss": ISSUER,
        "aud": ["fedifinance-api", "account"],
        "sub": "7f6e2c1e-0000-4000-8000-000000000001",
        "typ": "Bearer",
        "exp": NOW + 300,
        "iat": NOW,
        "preferred_username": "anna",
        "name": "Anna Accountant",
        "email": "anna@example.com",
        "realm_access": {"roles": ["accountant", "offline_access", "uma_authorization"]},
    });
    for (key, value) in overrides.as_object().unwrap() {
        if value.is_null() {
            claims.as_object_mut().unwrap().remove(key);
        } else {
            claims[key] = value.clone();
        }
    }
    claims
}

/// Key source returning a fixed document (or failing) and counting the fetches.
#[derive(Clone)]
struct FakeKeys {
    document: Arc<Mutex<Result<Vec<u8>, String>>>,
    fetches: Arc<AtomicUsize>,
}

impl FakeKeys {
    fn new(document: Result<Vec<u8>, String>) -> Self {
        Self {
            document: Arc::new(Mutex::new(document)),
            fetches: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn set(&self, document: Result<Vec<u8>, String>) {
        *self.document.lock().unwrap() = document;
    }

    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }
}

impl KeySource for FakeKeys {
    fn fetch(&self) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        self.fetches.fetch_add(1, Ordering::SeqCst);
        let document = self.document.lock().unwrap().clone();
        Box::pin(async move { document })
    }
}

fn verifier(idp: &TestIdp) -> (Verifier, FakeKeys) {
    verifier_with(idp, config())
}

fn verifier_with(idp: &TestIdp, config: AuthConfig) -> (Verifier, FakeKeys) {
    let keys = FakeKeys::new(Ok(idp.jwks()));
    (Verifier::with_source(&config, Arc::new(keys.clone())), keys)
}

async fn reject(verifier: &Verifier, token: &str) -> AuthError {
    verifier.verify_at(token, NOW).await.unwrap_err()
}

#[tokio::test]
async fn valid_token_yields_the_identity_with_known_roles_only() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let identity = verifier
        .verify_at(&idp.sign(&claims(json!({}))), NOW)
        .await
        .unwrap();
    assert_eq!(identity.subject, "7f6e2c1e-0000-4000-8000-000000000001");
    assert_eq!(identity.username.as_deref(), Some("anna"));
    assert_eq!(identity.name.as_deref(), Some("Anna Accountant"));
    assert_eq!(identity.email.as_deref(), Some("anna@example.com"));
    assert_eq!(
        identity.roles.iter().collect::<Vec<_>>(),
        [&Role::Accountant]
    );
}

#[tokio::test]
async fn audience_may_be_a_single_string() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let token = idp.sign(&claims(json!({"aud": AUDIENCE})));
    assert!(verifier.verify_at(&token, NOW).await.is_ok());
}

#[tokio::test]
async fn token_without_roles_is_valid_but_has_no_permissions() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let token = idp.sign(&claims(json!({"realm_access": null})));
    let identity = verifier.verify_at(&token, NOW).await.unwrap();
    assert!(identity.roles.is_empty());
    assert!(identity.permissions().is_empty());
}

#[tokio::test]
async fn expired_tokens_are_rejected_beyond_the_leeway() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let token = idp.sign(&claims(json!({"exp": NOW - 31})));
    assert_eq!(reject(&verifier, &token).await, AuthError::Expired);
    let within_leeway = idp.sign(&claims(json!({"exp": NOW - 10})));
    assert!(verifier.verify_at(&within_leeway, NOW).await.is_ok());
}

#[tokio::test]
async fn tokens_that_are_not_yet_valid_are_rejected() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let token = idp.sign(&claims(json!({"nbf": NOW + 120})));
    assert!(matches!(
        reject(&verifier, &token).await,
        AuthError::Invalid(_)
    ));
}

#[tokio::test]
async fn tokens_of_another_tenants_realm_are_rejected() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    for issuer in [
        "https://id.example.com/realms/other-tenant",
        "https://evil.example/realms/acme",
    ] {
        let token = idp.sign(&claims(json!({"iss": issuer})));
        assert_eq!(
            reject(&verifier, &token).await,
            AuthError::Invalid("wrong issuer"),
            "{issuer}"
        );
    }
    let no_issuer = idp.sign(&claims(json!({"iss": null})));
    assert!(matches!(
        reject(&verifier, &no_issuer).await,
        AuthError::Invalid(_)
    ));
}

#[tokio::test]
async fn tokens_for_other_audiences_are_rejected() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    for aud in [json!("account"), json!(["account", "other"]), json!([])] {
        let token = idp.sign(&claims(json!({"aud": aud})));
        assert_eq!(
            reject(&verifier, &token).await,
            AuthError::Invalid("wrong audience")
        );
    }
    let no_audience = idp.sign(&claims(json!({"aud": null})));
    assert!(matches!(
        reject(&verifier, &no_audience).await,
        AuthError::Invalid(_)
    ));
}

#[tokio::test]
async fn id_and_refresh_tokens_are_not_accepted() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    for typ in ["ID", "Refresh", "Offline"] {
        let token = idp.sign(&claims(json!({"typ": typ})));
        assert_eq!(
            reject(&verifier, &token).await,
            AuthError::Invalid("not an access token")
        );
    }
}

#[tokio::test]
async fn tokens_need_an_expiry_and_a_subject() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    for missing in ["exp", "sub"] {
        let token = idp.sign(&claims(json!({ missing: null })));
        assert!(
            matches!(reject(&verifier, &token).await, AuthError::Invalid(_)),
            "{missing}"
        );
    }
    let empty_subject = idp.sign(&claims(json!({"sub": ""})));
    assert!(matches!(
        reject(&verifier, &empty_subject).await,
        AuthError::Invalid(_)
    ));
}

#[tokio::test]
async fn account_access_window_is_enforced() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let ended = idp.sign(&claims(json!({"access_expires_at": NOW - 1})));
    assert_eq!(reject(&verifier, &ended).await, AuthError::Expired);
    let open = idp.sign(&claims(json!({"access_expires_at": NOW + 86_400})));
    assert!(verifier.verify_at(&open, NOW).await.is_ok());
    let garbage = idp.sign(&claims(json!({"access_expires_at": "tomorrow"})));
    assert!(matches!(
        reject(&verifier, &garbage).await,
        AuthError::Invalid(_)
    ));
}

#[tokio::test]
async fn tampered_tokens_are_rejected() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let token = idp.sign(&claims(json!({})));
    let parts: Vec<&str> = token.split('.').collect();

    let escalated = b64(claims(json!({"realm_access": {"roles": ["owner"]}}))
        .to_string()
        .as_bytes());
    let forged = format!("{}.{escalated}.{}", parts[0], parts[2]);
    assert_eq!(
        reject(&verifier, &forged).await,
        AuthError::Invalid("signature does not match")
    );

    let truncated = format!(
        "{}.{}.{}",
        parts[0],
        parts[1],
        &parts[2][..parts[2].len() - 4]
    );
    assert!(matches!(
        reject(&verifier, &truncated).await,
        AuthError::Invalid(_)
    ));
    let unsigned = format!("{}.{}.", parts[0], parts[1]);
    assert!(matches!(
        reject(&verifier, &unsigned).await,
        AuthError::Invalid(_)
    ));
}

#[tokio::test]
async fn tokens_signed_with_another_key_are_rejected() {
    let idp = TestIdp::new("k1");
    let attacker = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let token = attacker.sign(&claims(json!({})));
    assert_eq!(
        reject(&verifier, &token).await,
        AuthError::Invalid("signature does not match")
    );
}

#[tokio::test]
async fn unsupported_algorithms_are_rejected() {
    let idp = TestIdp::new("k1");
    let (verifier, keys) = verifier(&idp);
    let claims = claims(json!({}));
    for alg in ["none", "HS256", "RS512", "ES384", "PS256", ""] {
        let token = idp.sign_raw(&json!({"alg": alg, "kid": "k1"}), &claims);
        assert_eq!(
            reject(&verifier, &token).await,
            AuthError::Invalid("unsupported signature algorithm"),
            "{alg}"
        );
    }
    // The algorithm of the header must match the type of the key.
    let confused = idp.sign_raw(&json!({"alg": "RS256", "kid": "k1"}), &claims);
    assert_eq!(
        reject(&verifier, &confused).await,
        AuthError::Invalid("algorithm does not match the key")
    );
    let critical = idp.sign_raw(
        &json!({"alg": "ES256", "kid": "k1", "crit": ["exp"]}),
        &claims,
    );
    assert!(matches!(
        reject(&verifier, &critical).await,
        AuthError::Invalid(_)
    ));
    let no_kid = idp.sign_raw(&json!({"alg": "ES256"}), &claims);
    assert!(matches!(
        reject(&verifier, &no_kid).await,
        AuthError::Invalid(_)
    ));
    assert_eq!(
        keys.fetches(),
        1,
        "only the algorithm confusion test needed the keys"
    );
}

#[tokio::test]
async fn malformed_tokens_are_rejected_without_touching_the_keys() {
    let idp = TestIdp::new("k1");
    let (verifier, keys) = verifier(&idp);
    let valid = idp.sign(&claims(json!({})));
    let too_long = format!("{valid}{}", "a".repeat(20_000));
    for token in [
        "",
        "abc",
        "a.b",
        "a.b.c.d",
        "....",
        "!!!.???.***",
        &format!("{}.{}.x", b64(b"not json"), b64(b"{}")),
        &too_long,
    ] {
        assert!(
            matches!(reject(&verifier, token).await, AuthError::Invalid(_)),
            "{token:?}"
        );
    }
    assert_eq!(keys.fetches(), 0);
}

#[tokio::test]
async fn unknown_key_ids_refetch_the_keys_at_most_once_per_interval() {
    let idp = TestIdp::new("k1");
    let rotated = TestIdp::new("k2");
    let (verifier, keys) = verifier(&idp);
    verifier
        .verify_at(&idp.sign(&claims(json!({}))), NOW)
        .await
        .unwrap();
    assert_eq!(keys.fetches(), 1);

    // Key rotation: the new key is unknown, but a refetch within the interval is suppressed.
    keys.set(Ok(rotated.jwks()));
    let token = rotated.sign(&claims(json!({})));
    assert_eq!(
        reject(&verifier, &token).await,
        AuthError::Invalid("unknown signing key")
    );
    assert_eq!(keys.fetches(), 1);
    for _ in 0..5 {
        let _ = reject(&verifier, &token).await;
    }
    assert_eq!(
        keys.fetches(),
        1,
        "bogus key ids must not hammer the identity provider"
    );
}

#[tokio::test]
async fn rotated_keys_are_picked_up_and_removed_keys_are_dropped() {
    let idp = TestIdp::new("k1");
    let rotated = TestIdp::new("k2");
    let mut cfg = config();
    cfg.jwks_min_refresh = Duration::ZERO;
    let (verifier, keys) = verifier_with(&idp, cfg);
    assert!(
        verifier
            .verify_at(&idp.sign(&claims(json!({}))), NOW)
            .await
            .is_ok()
    );

    keys.set(Ok(rotated.jwks()));
    assert!(
        verifier
            .verify_at(&rotated.sign(&claims(json!({}))), NOW)
            .await
            .is_ok()
    );
    assert_eq!(
        reject(&verifier, &idp.sign(&claims(json!({})))).await,
        AuthError::Invalid("unknown signing key"),
        "the old key is gone after the refresh"
    );
}

#[tokio::test]
async fn unavailable_keys_are_reported_and_recover() {
    let idp = TestIdp::new("k1");
    let mut cfg = config();
    cfg.jwks_min_refresh = Duration::ZERO;
    let keys = FakeKeys::new(Err("connection refused".into()));
    let verifier = Verifier::with_source(&cfg, Arc::new(keys.clone()));
    let token = idp.sign(&claims(json!({})));
    assert_eq!(reject(&verifier, &token).await, AuthError::KeysUnavailable);

    keys.set(Ok(idp.jwks()));
    assert!(verifier.verify_at(&token, NOW).await.is_ok());
}

#[tokio::test]
async fn known_keys_keep_working_when_a_refresh_fails() {
    let idp = TestIdp::new("k1");
    let mut cfg = config();
    cfg.jwks_cache = Duration::ZERO;
    cfg.jwks_min_refresh = Duration::ZERO;
    let (verifier, keys) = verifier_with(&idp, cfg);
    let token = idp.sign(&claims(json!({})));
    assert!(verifier.verify_at(&token, NOW).await.is_ok());
    keys.set(Err("keycloak is down".into()));
    assert!(verifier.verify_at(&token, NOW).await.is_ok());
    assert_eq!(
        keys.fetches(),
        2,
        "the stale cache was refreshed, then kept"
    );
}

#[test]
fn jwks_parsing_skips_unusable_keys() {
    let idp = TestIdp::new("sig-key");
    let document = json!({"keys": [
        idp.jwk(),
        {"kid": "enc-key", "kty": "RSA", "use": "enc", "alg": "RSA-OAEP", "n": "AQAB", "e": "AQAB"},
        {"kid": "other-alg", "kty": "RSA", "use": "sig", "alg": "RS512", "n": "AQAB", "e": "AQAB"},
        {"kty": "EC", "crv": "P-256", "x": "AA", "y": "AA"},
        {"kid": "bad-curve", "kty": "EC", "crv": "P-384", "x": "AA", "y": "AA"},
        {"kid": "oct", "kty": "oct", "k": "c2VjcmV0"},
    ]});
    let keys = parse_jwks(document.to_string().as_bytes()).unwrap();
    assert_eq!(keys.keys().collect::<Vec<_>>(), ["sig-key"]);

    assert!(parse_jwks(b"{\"keys\": []}").is_err());
    assert!(parse_jwks(b"<html>").is_err());
}

// RS256 test vector: a public key and a token signed with a throw-away key whose private half was discarded.
const RS256_N: &str = "oq2BDBXrmtEHthW0cYbkJKIkm5qDLQ5IaXdpb4qgHIOMxyqlHSfIoZQeKRKugnytJ0X9opa_oZaqQxXWBKRp5XIJGDUBPLE_jt-mTPotUEfoavFfhIu6xOJMq0Nvf4bhix_c1-RjokjJrW49kBKMNLQAO_ztWEXpecCzpFbBl9zFSjWUbWGztOe5BBaEOeu9Kyl_tHGghUiBbZRe2jonM1ph0mWrU0IpxY4atanKhPA8mvPu4pS3LaFupuTaHqFIiQoQwW4uNUw2w6MJzQFRtQaSBBpq1uRq-4Oopqs7Oo3RvhcnCSkbgBBq45meF0xOjZEHaZQXxZH-3W9xGo4NsQ";
const RS256_HEADER: &str = r#"{"alg":"RS256","typ":"JWT","kid":"rsa-test-key"}"#;
const RS256_PAYLOAD: &str = r#"{"iss":"https://id.example.com/realms/acme","aud":"fedifinance-api","sub":"user-1","typ":"Bearer","exp":2000000000,"preferred_username":"anna","realm_access":{"roles":["accountant","offline_access"]}}"#;
const RS256_SIGNATURE: &str = "iuJvga8FtsS4mUejLpjkZ8b-FjrdFC6EeubrduBCR2EM7BspAjqgOLqxIxW0wMqh6WLOb6AikLT0sNKsLV6RaunpKc6ZG8t5O6E3vcrBdE-G2k_hHsK8PxsG4m4BHB3TKAlddpx2I4kwvMWLISiwWG1u-ByjSYvromgrPaLXTA46h2ukvpSsEbw1XxExbiJx71rNDIORHfBZkcPgme_oBygbDmU6JTs8ljOE_bpp8-lomZtGWzBoTjUOqUf6mZZgkr3SQ-biajnnTk6B5VQxa07jmXp-COhHozy5C_O1YmNQzWxVoQsfeTOy5TIxwhZiurFhs0tuTSERKlFUD-EW4Q";

fn rs256_token() -> String {
    format!(
        "{}.{}.{RS256_SIGNATURE}",
        b64(RS256_HEADER.as_bytes()),
        b64(RS256_PAYLOAD.as_bytes())
    )
}

fn rs256_verifier() -> Verifier {
    let document = json!({"keys": [
        {"kid": "rsa-test-key", "kty": "RSA", "alg": "RS256", "use": "sig", "n": RS256_N, "e": "AQAB"},
    ]});
    let keys = FakeKeys::new(Ok(document.to_string().into_bytes()));
    Verifier::with_source(&config(), Arc::new(keys))
}

#[tokio::test]
async fn rs256_tokens_are_verified() {
    let verifier = rs256_verifier();
    let identity = verifier.verify_at(&rs256_token(), NOW).await.unwrap();
    assert_eq!(identity.username.as_deref(), Some("anna"));
    assert_eq!(
        identity.roles.iter().collect::<Vec<_>>(),
        [&Role::Accountant]
    );

    // Any change to the signed content invalidates the signature.
    let changed = rs256_token().replacen("user-1", "user-2", 1);
    let tampered = format!(
        "{}.{}.{RS256_SIGNATURE}",
        b64(RS256_HEADER.as_bytes()),
        b64(RS256_PAYLOAD.replace("user-1", "user-2").as_bytes())
    );
    assert_eq!(changed, rs256_token(), "the payload is base64 encoded");
    assert_eq!(
        reject(&verifier, &tampered).await,
        AuthError::Invalid("signature does not match")
    );
}

// --- IdP-neutral validation (E22-03): Rauthy-style tokens ---

/// Like [`TestIdp`], but signing with Ed25519 (`EdDSA`), the default algorithm of Rauthy.
struct EdIdp {
    kid: String,
    pair: Ed25519KeyPair,
}

impl EdIdp {
    fn new(kid: &str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        Self {
            kid: kid.to_owned(),
            pair: Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap(),
        }
    }

    fn jwks(&self) -> Vec<u8> {
        json!({"keys": [{
            "kid": self.kid, "kty": "OKP", "alg": "EdDSA", "use": "sig", "crv": "Ed25519",
            "x": b64(self.pair.public_key().as_ref()),
        }]})
        .to_string()
        .into_bytes()
    }

    fn sign(&self, claims: &Value) -> String {
        let header = json!({"alg": "EdDSA", "typ": "at+jwt", "kid": self.kid});
        let signed = format!(
            "{}.{}",
            b64(header.to_string().as_bytes()),
            b64(claims.to_string().as_bytes())
        );
        format!(
            "{signed}.{}",
            b64(self.pair.sign(signed.as_bytes()).as_ref())
        )
    }
}

fn rauthy_claims(overrides: Value) -> Value {
    let mut claims = json!({
        "iss": "https://acme.example.com/auth/v1/",
        "aud": AUDIENCE,
        "sub": "w7e9k2m4p6r8t0v2x4z6b8d0",
        "azp": "fedifinance-app",
        "typ": "Bearer",
        "exp": NOW + 300,
        "iat": NOW,
        "scope": "openid email profile",
        "email": "anna@example.com",
        "roles": ["accountant"],
    });
    for (key, value) in overrides.as_object().unwrap() {
        if value.is_null() {
            claims.as_object_mut().unwrap().remove(key);
        } else {
            claims[key] = value.clone();
        }
    }
    claims
}

fn rauthy_verifier(idp: &EdIdp) -> Verifier {
    let mut cfg = config();
    cfg.issuer = "https://acme.example.com/auth/v1/".to_owned();
    let keys = FakeKeys::new(Ok(idp.jwks()));
    Verifier::with_source(&cfg, Arc::new(keys))
}

#[tokio::test]
async fn eddsa_tokens_with_a_roles_claim_are_verified() {
    let idp = EdIdp::new("ed1");
    let verifier = rauthy_verifier(&idp);
    let identity = verifier
        .verify_at(&idp.sign(&rauthy_claims(json!({}))), NOW)
        .await
        .unwrap();
    assert_eq!(identity.subject, "w7e9k2m4p6r8t0v2x4z6b8d0");
    assert_eq!(identity.email.as_deref(), Some("anna@example.com"));
    assert_eq!(
        identity.roles.iter().collect::<Vec<_>>(),
        [&Role::Accountant]
    );

    // Any change to the signed content invalidates the signature.
    let token = idp.sign(&rauthy_claims(json!({})));
    let other = idp.sign(&rauthy_claims(json!({"roles": ["owner"]})));
    let forged = format!(
        "{}.{}.{}",
        token.split('.').next().unwrap(),
        other.split('.').nth(1).unwrap(),
        token.split('.').nth(2).unwrap()
    );
    assert_eq!(
        reject(&verifier, &forged).await,
        AuthError::Invalid("signature does not match")
    );
    let other_key = EdIdp::new("ed1");
    assert_eq!(
        reject(&verifier, &other_key.sign(&rauthy_claims(json!({})))).await,
        AuthError::Invalid("signature does not match")
    );
}

#[tokio::test]
async fn roles_claim_and_realm_access_roles_are_merged() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let token = idp.sign(&claims(json!({"roles": ["owner", "offline_access"]})));
    let identity = verifier.verify_at(&token, NOW).await.unwrap();
    assert_eq!(
        identity.roles.iter().collect::<Vec<_>>(),
        [&Role::Owner, &Role::Accountant]
    );
}

#[tokio::test]
async fn issuers_are_compared_without_a_trailing_slash() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let with_slash = idp.sign(&claims(json!({"iss": format!("{ISSUER}/")})));
    assert!(verifier.verify_at(&with_slash, NOW).await.is_ok());
    let other = idp.sign(&claims(json!({"iss": format!("{ISSUER}x")})));
    assert!(matches!(
        reject(&verifier, &other).await,
        AuthError::Invalid(_)
    ));
}

#[tokio::test]
async fn service_tokens_without_a_subject_are_identified_by_the_client() {
    let idp = EdIdp::new("ed1");
    let verifier = rauthy_verifier(&idp);
    let token = idp.sign(&rauthy_claims(
        json!({"sub": null, "azp": "ai-gateway", "roles": ["ai-service"]}),
    ));
    let identity = verifier.verify_at(&token, NOW).await.unwrap();
    assert_eq!(identity.subject, "ai-gateway");
    assert_eq!(
        identity.roles.iter().collect::<Vec<_>>(),
        [&Role::AiService]
    );
    let nameless = idp.sign(&rauthy_claims(json!({"sub": null, "azp": null})));
    assert!(matches!(
        reject(&verifier, &nameless).await,
        AuthError::Invalid(_)
    ));
}

#[tokio::test]
async fn client_credentials_tokens_get_the_configured_service_roles() {
    let idp = EdIdp::new("ed1");
    let mut cfg = config();
    cfg.issuer = "https://acme.example.com/auth/v1/".to_owned();
    cfg.client_roles = vec![
        ("fedifinance-ai".to_owned(), vec!["ai-service".to_owned()]),
        ("typo".to_owned(), vec!["no-such-role".to_owned()]),
    ];
    let verifier = Verifier::with_source(&cfg, Arc::new(FakeKeys::new(Ok(idp.jwks()))));
    let token = idp.sign(&rauthy_claims(
        json!({"sub": null, "azp": "fedifinance-ai", "roles": []}),
    ));
    let identity = verifier.verify_at(&token, NOW).await.unwrap();
    assert_eq!(identity.subject, "fedifinance-ai");
    assert_eq!(
        identity.roles.iter().collect::<Vec<_>>(),
        [&Role::AiService]
    );

    // Unknown clients and unknown role names grant nothing; users keep the roles of their token.
    for azp in ["someone-else", "typo"] {
        let token = idp.sign(&rauthy_claims(
            json!({"sub": null, "azp": azp, "roles": []}),
        ));
        let identity = verifier.verify_at(&token, NOW).await.unwrap();
        assert!(identity.roles.is_empty(), "{azp}");
    }
    let user = idp.sign(&rauthy_claims(json!({"azp": "fedifinance-ai"})));
    let identity = verifier.verify_at(&user, NOW).await.unwrap();
    assert_eq!(
        identity.roles.iter().collect::<Vec<_>>(),
        [&Role::Accountant]
    );
}

#[tokio::test]
async fn tokens_for_the_ai_gateway_are_not_accepted_by_the_api() {
    let idp = EdIdp::new("ed1");
    let verifier = rauthy_verifier(&idp);
    let token = idp.sign(&rauthy_claims(
        json!({"sub": null, "azp": "fedifinance-backend-ai", "aud": "fedifinance-ai-gateway"}),
    ));
    assert!(matches!(
        reject(&verifier, &token).await,
        AuthError::Invalid(_)
    ));
}

#[test]
fn jwks_parsing_accepts_ed25519_keys_only_with_a_valid_key() {
    let idp = EdIdp::new("ed1");
    assert_eq!(
        parse_jwks(&idp.jwks()).unwrap().keys().collect::<Vec<_>>(),
        ["ed1"]
    );
    let document = json!({"keys": [
        {"kid": "ed448", "kty": "OKP", "crv": "Ed448", "x": "AA"},
        {"kid": "short", "kty": "OKP", "crv": "Ed25519", "x": "AA"},
        {"kid": "rs384", "kty": "RSA", "alg": "RS384", "use": "sig", "n": "AQAB", "e": "AQAB"},
    ]});
    assert!(parse_jwks(document.to_string().as_bytes()).is_err());
}

#[tokio::test]
async fn keys_are_found_through_discovery() {
    let idp = EdIdp::new("ed1");
    let document = String::from_utf8(idp.jwks()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    // The discovery document names the public issuer; the keys are fetched from the service URL.
    let discovery = json!({"issuer": "https://acme.example.com/auth/v1/",
        "jwks_uri": "https://acme.example.com/auth/v1/oidc/certs"})
    .to_string();
    let router = Router::new()
        .route(
            "/auth/v1/.well-known/openid-configuration",
            get(move || async move { discovery.clone() }),
        )
        .route(
            "/auth/v1/oidc/certs",
            get(move || async move { document.clone() }),
        );
    tokio::spawn(async move { axum::serve(listener, router).await });

    let source = DiscoveryKeySource::new(
        "https://acme.example.com/auth/v1",
        format!("{base}/auth/v1"),
    );
    assert!(
        parse_jwks(&source.fetch().await.unwrap())
            .unwrap()
            .contains_key("ed1")
    );

    // End to end: no explicit JWKS URL means discovery.
    let mut cfg = config();
    cfg.issuer = "https://acme.example.com/auth/v1/".to_owned();
    cfg.jwks_url = None;
    cfg.service_url = format!("{base}/auth/v1");
    let verifier = Verifier::new(&cfg);
    assert!(
        verifier
            .verify_at(&idp.sign(&rauthy_claims(json!({}))), NOW)
            .await
            .is_ok()
    );

    let unreachable = DiscoveryKeySource::new(
        "https://acme.example.com/auth/v1",
        "http://127.0.0.1:1/auth/v1",
    );
    assert!(unreachable.fetch().await.is_err());
}

// --- HTTP layer ---

fn http_config() -> HttpConfig {
    HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: Vec::new(),
        max_body_bytes: 1024,
        request_timeout: Duration::from_secs(5),
    }
}

fn state(verifier: Option<Verifier>) -> AppState {
    let db = db::pool(&DatabaseConfig {
        url: Secret::new("postgres://nobody@127.0.0.1:1/none"),
        max_connections: 1,
        migrate_on_start: false,
    })
    .unwrap();
    match verifier {
        Some(verifier) => AppState::new(db).with_auth(Arc::new(verifier)),
        None => AppState::new(db),
    }
}

fn request(uri: &str, authorization: Option<&str>) -> Request<Body> {
    let mut request = Request::get(uri);
    if let Some(value) = authorization {
        request = request.header(header::AUTHORIZATION, value);
    }
    request.body(Body::empty()).unwrap()
}

fn bearer(token: &str) -> String {
    format!("{} {token}", "Bearer")
}

async fn body_json(response: Response<Body>) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn me_returns_identity_roles_and_permissions() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let token = idp.sign(&claims(json!({"exp": 4_000_000_000_i64})));
    let app = app(state(Some(verifier)), &http_config());
    let response = app
        .oneshot(request("/api/v1/me", Some(&bearer(&token))))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["username"], "anna");
    assert_eq!(body["roles"], json!(["accountant"]));
    let permissions = body["permissions"].as_array().unwrap();
    assert!(permissions.contains(&json!("documents.release")));
    assert!(!permissions.contains(&json!("users.manage")));
}

#[tokio::test]
async fn me_requires_a_valid_token() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let app = app(state(Some(verifier)), &http_config());

    let missing = app
        .clone()
        .oneshot(request("/api/v1/me", None))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(missing.headers()[header::WWW_AUTHENTICATE], "Bearer");
    assert_eq!(
        missing.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
    assert_eq!(body_json(missing).await["status"], 401);

    let expired = idp.sign(&claims(json!({"exp": 1_000})));
    let basic_auth = String::from("Basic YW5uYTpwdw==");
    let wrong_issuer = idp.sign(&claims(
        json!({"iss": "https://evil.example/realms/acme", "exp": 4_000_000_000_i64}),
    ));
    for authorization in [
        bearer("not-a-jwt"),
        bearer(&expired),
        bearer(&wrong_issuer),
        basic_auth,
        "Bearer".to_owned(),
    ] {
        let response = app
            .clone()
            .oneshot(request("/api/v1/me", Some(&authorization)))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{authorization}"
        );
        assert_eq!(
            response.headers()[header::WWW_AUTHENTICATE],
            concat!("Bearer", " error=\"invalid_token\"")
        );
        let body = body_json(response).await;
        assert_eq!(body["type"], "urn:fedifinance:problem:unauthorized");
    }
}

#[tokio::test]
async fn error_responses_do_not_reveal_why_a_token_was_rejected() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let app = app(state(Some(verifier)), &http_config());
    let token = idp.sign(&claims(
        json!({"iss": "https://evil.example", "exp": 4_000_000_000_i64}),
    ));
    let response = app
        .oneshot(request("/api/v1/me", Some(&bearer(&token))))
        .await
        .unwrap();
    let body = body_json(response).await;
    assert_eq!(body["detail"], "the access token is invalid");
}

#[tokio::test]
async fn me_is_unavailable_without_authentication_or_keys() {
    let app = app(state(None), &http_config());
    let response = app
        .oneshot(request("/api/v1/me", Some(&bearer("x.y.z"))))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);

    let idp = TestIdp::new("k1");
    let keys = FakeKeys::new(Err("down".into()));
    let verifier = Verifier::with_source(&config(), Arc::new(keys));
    let app = app_with(state(Some(verifier)));
    let token = idp.sign(&claims(json!({"exp": 4_000_000_000_i64})));
    let response = app
        .oneshot(request("/api/v1/me", Some(&bearer(&token))))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}

fn app_with(state: AppState) -> Router {
    app(state, &http_config())
}

/// Use-case endpoints guarded by one permission each, as feature code will write them.
fn guarded_routes(state: AppState) -> Router {
    async fn guarded(identity: Authenticated, permission: Permission) -> Result<String, ApiError> {
        identity.0.require(permission)?;
        Ok(identity.0.actor())
    }
    let router = Router::new()
        .route(
            "/documents",
            get(|identity: Authenticated| guarded(identity, Permission::DocumentsRead)),
        )
        .route(
            "/documents/release",
            get(|identity: Authenticated| guarded(identity, Permission::DocumentsRelease)),
        )
        .route(
            "/users",
            get(|identity: Authenticated| guarded(identity, Permission::UsersManage)),
        )
        .route(
            "/audit",
            get(|identity: Authenticated| guarded(identity, Permission::AuditRead)),
        )
        .with_state(state);
    fedifinance_api::middleware::apply(router, &http_config())
}

/// The authorization matrix, end to end: token role → HTTP status of each guarded endpoint.
#[tokio::test]
async fn roles_are_enforced_on_guarded_endpoints() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let app = guarded_routes(state(Some(verifier)));
    let endpoints = ["/documents", "/documents/release", "/users", "/audit"];
    let permissions = [
        Permission::DocumentsRead,
        Permission::DocumentsRelease,
        Permission::UsersManage,
        Permission::AuditRead,
    ];

    for role in Role::ALL {
        let token = idp.sign(&claims(
            json!({"exp": 4_000_000_000_i64, "realm_access": {"roles": [role.as_str()]}}),
        ));
        for (endpoint, permission) in endpoints.iter().zip(permissions) {
            let response = app
                .clone()
                .oneshot(request(endpoint, Some(&bearer(&token))))
                .await
                .unwrap();
            let expected = if role.permissions().contains(&permission) {
                StatusCode::OK
            } else {
                StatusCode::FORBIDDEN
            };
            assert_eq!(response.status(), expected, "{role} on {endpoint}");
            if expected == StatusCode::FORBIDDEN {
                assert!(response.headers().get(header::WWW_AUTHENTICATE).is_none());
                assert_eq!(
                    body_json(response).await["detail"],
                    format!("the missing permission `{permission}`")
                );
            }
        }
    }
}

#[tokio::test]
async fn users_without_known_roles_are_forbidden_everywhere() {
    let idp = TestIdp::new("k1");
    let (verifier, _) = verifier(&idp);
    let app = guarded_routes(state(Some(verifier)));
    let token = idp.sign(&claims(
        json!({"exp": 4_000_000_000_i64, "realm_access": {"roles": ["offline_access", "admin"]}}),
    ));
    let response = app
        .oneshot(request("/documents", Some(&bearer(&token))))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn keys_are_fetched_over_http() {
    use axum::{Router, routing::get};

    let idp = TestIdp::new("k1");
    let document = String::from_utf8(idp.jwks()).unwrap();
    let router = Router::new()
        .route("/certs", get(move || async move { document.clone() }))
        .route(
            "/broken",
            get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "oops") }),
        )
        .route(
            "/moved",
            get(|| async { (StatusCode::FOUND, [(header::LOCATION, "/certs")]) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });

    let source = HttpKeySource::new(format!("{base}/certs"));
    let keys = parse_jwks(&source.fetch().await.unwrap()).unwrap();
    assert!(keys.contains_key("k1"));
    assert!(
        HttpKeySource::new(format!("{base}/broken"))
            .fetch()
            .await
            .is_err()
    );
    assert!(
        HttpKeySource::new(format!("{base}/moved"))
            .fetch()
            .await
            .is_err(),
        "redirects are not followed"
    );
    assert!(
        HttpKeySource::new("http://127.0.0.1:1/certs")
            .fetch()
            .await
            .is_err()
    );

    // End to end with the real key source.
    let mut cfg = config();
    cfg.jwks_url = Some(format!("{base}/certs"));
    let verifier = Verifier::new(&cfg);
    assert!(
        verifier
            .verify_at(&idp.sign(&claims(json!({}))), NOW)
            .await
            .is_ok()
    );
}
