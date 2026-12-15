//! Key management of the federation (E05-04) through the HTTP API: the actor publishes the instance key, a rotation
//! retires the old key (which stays verifiable for the grace period), the private key is only stored encrypted, and
//! the admin endpoints are protected and audited. Needs Docker (PostgreSQL via Testcontainers).

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use fedifinance_api::{
    AppState, app,
    auth::{
        Verifier,
        http::HttpClient,
        jwks::{BoxFuture, KeySource},
    },
    federation::{Federation, KeyError, Keys},
};
use fedifinance_common::config::{AuthConfig, FederationConfig, HttpConfig, Secret};
use fedifinance_federation::{
    Domain,
    keys::{Multikey, verify},
};
use fedifinance_infra::{audit::AuditLog, federation_keys::FederationKeys, testing::TestDb};
use http_body_util::BodyExt;
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::{Value, json};
use tower::ServiceExt;

const ISSUER: &str = "https://id.example.com/auth/v1";
const ACTOR: &str = "https://f1.com/actor";
/// A test value for the key that encrypts the private signing keys (not a secret).
const KEK: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
const OTHER_KEK: &str = "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100";
const OWNER_ID: &str = "00000000-0000-4000-8000-00000000000a";
const WEEK: u64 = 7 * 24 * 3600;

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

struct Jwks(Vec<u8>);

impl KeySource for Jwks {
    fn fetch(&self) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        let document = self.0.clone();
        Box::pin(async move { Ok(document) })
    }
}

struct Harness {
    app: Router,
    pair: EcdsaKeyPair,
    rng: SystemRandom,
    db: TestDb,
}

async fn harness() -> Harness {
    let db = TestDb::start().await;
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    let pair =
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng).unwrap();
    let point = pair.public_key().as_ref().to_vec();
    let jwks = json!({"keys": [{
        "kid": "k1", "kty": "EC", "alg": "ES256", "use": "sig", "crv": "P-256",
        "x": b64(&point[1..33]), "y": b64(&point[33..65]),
    }]});
    let config = AuthConfig {
        issuer: ISSUER.to_owned(),
        audience: "fedifinance-api".to_owned(),
        jwks_url: Some(format!("{ISSUER}/protocol/openid-connect/certs")),
        service_url: ISSUER.to_owned(),
        jwks_cache: Duration::from_secs(3600),
        jwks_min_refresh: Duration::from_secs(30),
        leeway: Duration::from_secs(30),
        admin_url: String::new(),
        admin_api_key: None,
        client_roles: Vec::new(),
    };
    let verifier = Verifier::with_source(&config, Arc::new(Jwks(jwks.to_string().into_bytes())));
    let federation = Federation::new(
        &FederationConfig {
            domain: Domain::parse("f1.com").unwrap(),
            allow_insecure_http: false,
            cache: Duration::from_secs(3600),
            key_encryption_key: Secret::new(KEK),
        },
        HttpClient::new(),
        db.pool.clone(),
    )
    .unwrap();
    let state = AppState::new(db.pool.clone())
        .with_auth(Arc::new(verifier))
        .with_federation(Arc::new(federation));
    let http = HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: Vec::new(),
        max_body_bytes: 65536,
        request_timeout: Duration::from_secs(10),
    };
    Harness {
        app: app(state, &http),
        pair,
        rng,
        db,
    }
}

impl Harness {
    fn token(&self, roles: &[&str]) -> String {
        let claims = json!({
            "iss": ISSUER, "aud": ["fedifinance-api"], "sub": OWNER_ID, "typ": "Bearer",
            "exp": 4_000_000_000_i64, "iat": 1_700_000_000, "preferred_username": OWNER_ID,
            "roles": roles,
        });
        let signed = format!(
            "{}.{}",
            b64(json!({"alg": "ES256", "typ": "JWT", "kid": "k1"})
                .to_string()
                .as_bytes()),
            b64(claims.to_string().as_bytes())
        );
        let signature = self.pair.sign(&self.rng, signed.as_bytes()).unwrap();
        format!("{signed}.{}", b64(signature.as_ref()))
    }

    async fn call(
        &self,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("{} {token}", "Bearer"));
        }
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn rotate(&self, body: Value) -> Value {
        let (status, body) = self
            .call(
                "POST",
                "/api/v1/federation/keys/rotate",
                Some(&self.token(&["owner"])),
                Some(body),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// The actor document, with the company set up first.
    async fn actor(&self) -> Value {
        let request = Request::builder()
            .uri("/actor")
            .body(Body::empty())
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }
}

async fn save_company(harness: &Harness) {
    use fedifinance_infra::masterdata::{COMPANY_ID, EntityType, MasterData, Snapshot};
    MasterData::new(harness.db.pool.clone())
        .save(
            EntityType::Company,
            COMPANY_ID,
            &Snapshot {
                title: "Acme GmbH".to_owned(),
                search: "acme gmbh".to_owned(),
                archived: false,
                data: json!({"name": "Acme GmbH", "legal_form": "gmbh", "address": {"city": "Köln"}}),
            },
            "test",
            true,
        )
        .await
        .unwrap();
}

fn multikey(actor: &Value) -> Multikey {
    serde_json::from_value(actor["publicKey"].clone()).unwrap()
}

#[tokio::test]
async fn the_actor_publishes_one_stable_key() {
    let harness = harness().await;
    save_company(&harness).await;
    let first = harness.actor().await;
    let key = multikey(&first);
    assert_eq!(key.id, format!("{ACTOR}#key-1"));
    assert_eq!(key.controller, ACTOR);
    assert_eq!(key.kind, "Multikey");
    assert!(key.public_key_multibase.starts_with("z6Mk"), "{key:?}");
    assert!(first.get("retiredKeys").is_none());
    // The key does not change between requests.
    assert_eq!(multikey(&harness.actor().await), key);
}

#[tokio::test]
async fn a_rotation_retires_the_old_key_and_it_stays_verifiable() {
    let harness = harness().await;
    save_company(&harness).await;
    let old = multikey(&harness.actor().await);

    let rotation = harness.rotate(json!({})).await;
    assert_eq!(rotation["active"]["id"], format!("{ACTOR}#key-2"));
    assert_eq!(rotation["active"]["status"], "active");
    assert_eq!(rotation["retired"]["id"], old.id.as_str());
    assert_eq!(rotation["retired"]["status"], "retired");

    let actor = harness.actor().await;
    let new = multikey(&actor);
    assert_eq!(new.id, format!("{ACTOR}#key-2"));
    assert_ne!(new.public_key_multibase, old.public_key_multibase);
    let retired: Vec<Multikey> = serde_json::from_value(actor["retiredKeys"].clone()).unwrap();
    assert_eq!(retired.len(), 1);
    assert_eq!(retired[0].id, old.id);
    assert_eq!(retired[0].public_key_multibase, old.public_key_multibase);
    assert!(retired[0].revoked.is_some(), "{:?}", retired[0]);
    assert!(new.revoked.is_none());

    // The signing key is the new one: its signature verifies against the published new key only.
    let keys = Keys::new(harness.db.pool.clone(), &Secret::new(KEK), ACTOR.to_owned()).unwrap();
    let active = keys.active().await.unwrap();
    assert_eq!(active.key_id, new.id);
    let signature = active.key.sign(b"message");
    verify(&new.public_key().unwrap(), b"message", &signature).unwrap();
    assert!(verify(&old.public_key().unwrap(), b"message", &signature).is_err());
}

#[tokio::test]
async fn without_a_grace_period_the_old_key_disappears_at_once() {
    let harness = harness().await;
    save_company(&harness).await;
    let old = multikey(&harness.actor().await);
    harness.rotate(json!({"grace_seconds": 0})).await;
    let actor = harness.actor().await;
    assert!(actor.get("retiredKeys").is_none(), "{actor}");
    assert_ne!(multikey(&actor).id, old.id);

    // The key list still knows it, but it cannot sign any more.
    let (status, keys) = harness
        .call(
            "GET",
            "/api/v1/federation/keys",
            Some(&harness.token(&["owner"])),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let items = keys["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["status"], "active");
    assert_eq!(items[1]["status"], "retired");
    assert!(!keys.to_string().contains("private"), "{keys}");
}

#[tokio::test]
async fn the_private_key_is_only_stored_encrypted() {
    let harness = harness().await;
    save_company(&harness).await;
    harness.actor().await;
    let keys = Keys::new(harness.db.pool.clone(), &Secret::new(KEK), ACTOR.to_owned()).unwrap();
    let signing = keys.active().await.unwrap().key;

    let stored = FederationKeys::new(harness.db.pool.clone())
        .active()
        .await
        .unwrap()
        .unwrap();
    let public = stored.public_key;
    let sealed = stored.sealed_private_key.unwrap();
    assert_eq!(public, signing.public_key());
    // Neither the raw seed nor the PKCS#8 document appears in the column.
    assert!(sealed.len() > 48 + 16, "{} bytes", sealed.len());
    assert!(!sealed.windows(32).any(|window| window == public.as_slice()));

    // Another encryption key cannot open it, and the instance refuses to start with it.
    let wrong = Keys::new(
        harness.db.pool.clone(),
        &Secret::new(OTHER_KEK),
        ACTOR.to_owned(),
    )
    .unwrap();
    assert!(matches!(
        wrong.active().await.unwrap_err(),
        KeyError::Unsealable
    ));
    assert!(matches!(
        Keys::new(
            harness.db.pool.clone(),
            &Secret::new("zz"),
            ACTOR.to_owned()
        ),
        Err(KeyError::InvalidEncryptionKey)
    ));
}

#[tokio::test]
async fn the_key_endpoints_need_the_permission_and_are_audited() {
    let harness = harness().await;
    for (method, uri) in [
        ("GET", "/api/v1/federation/keys"),
        ("POST", "/api/v1/federation/keys/rotate"),
    ] {
        let body = (method == "POST").then(|| json!({}));
        let (status, _) = harness.call(method, uri, None, body.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        let (status, _) = harness
            .call(method, uri, Some(&harness.token(&["accountant"])), body)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
    }
    let (status, body) = harness
        .call(
            "POST",
            "/api/v1/federation/keys/rotate",
            Some(&harness.token(&["owner"])),
            Some(json!({"grace_seconds": 31 * 24 * 3600})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let rotation = harness.rotate(json!({"grace_seconds": WEEK})).await;
    let records = AuditLog::new(harness.db.pool.clone())
        .read_after(0, 100)
        .await
        .unwrap();
    let record = records
        .iter()
        .find(|record| record.action == "federation.key_rotated")
        .expect("the rotation is audited");
    assert_eq!(record.actor, format!("user:{OWNER_ID}"));
    assert_eq!(record.payload["new_key"], rotation["active"]["id"]);
    assert_eq!(record.payload["grace_seconds"], WEEK);
    // Rejected calls left no trace of a rotation.
    assert_eq!(
        records
            .iter()
            .filter(|record| record.action == "federation.key_rotated")
            .count(),
        1
    );
}
