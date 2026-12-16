//! Security of the federation (E05-10): the blocklist, the rate limits, the size limits and the protection against
//! requests to internal addresses (SSRF). Two or three instances talk over real HTTP on the loopback interface; the
//! admin endpoints are called through the router. Needs Docker (one PostgreSQL per instance, Testcontainers).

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
        http::{HttpClient, Method},
        jwks::{BoxFuture, KeySource},
    },
    federation::{DeliveryError, DiscoveryError, Federation, Limits},
};
use fedifinance_common::config::{AuthConfig, FederationConfig, HttpConfig, Secret};
use fedifinance_federation::{
    Domain,
    security::RateLimit,
    signature::{self, SigningParams},
};
use fedifinance_infra::{
    audit::AuditLog,
    masterdata::{COMPANY_ID, EntityType, MasterData, Snapshot},
    testing::TestDb,
};
use http_body_util::BodyExt;
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::net::TcpListener;
use tower::ServiceExt;

/// A test value for the key that encrypts the private signing keys (not a secret).
const KEK: &str = "fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0efeeedecebeae9e8e7e6e5e4e3e2e1e0";
const HOUR: Duration = Duration::from_secs(3600);
const ISSUER: &str = "https://id.example.com/auth/v1";
const OWNER_ID: &str = "00000000-0000-4000-8000-00000000000a";

fn http_config() -> HttpConfig {
    HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: Vec::new(),
        max_body_bytes: 65536,
        request_timeout: Duration::from_secs(10),
    }
}

fn config(domain: &str, insecure: bool) -> FederationConfig {
    FederationConfig {
        domain: Domain::parse(domain).unwrap(),
        allow_insecure_http: insecure,
        cache: HOUR,
        key_encryption_key: Secret::new(KEK),
    }
}

/// Limits that no test comes near, except for the one it sets.
fn generous() -> Limits {
    let plenty = RateLimit {
        burst: 10_000,
        window: HOUR,
    };
    Limits {
        inbound: plenty,
        outbound: plenty,
        discovery: plenty,
        discovery_total: plenty,
    }
}

fn once_per_hour(burst: u32) -> RateLimit {
    RateLimit {
        burst,
        window: HOUR,
    }
}

async fn save_company(db: &TestDb, name: &str) {
    MasterData::new(db.pool.clone())
        .save(
            EntityType::Company,
            COMPANY_ID,
            &Snapshot {
                title: name.to_owned(),
                search: name.to_lowercase(),
                archived: false,
                data: json!({
                    "name": name,
                    "legal_form": "gmbh",
                    "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München", "country": "DE"},
                    "email": "info@acme.example",
                    "visibility": {"email": "public", "address": "public"},
                }),
            },
            "test",
            true,
        )
        .await
        .unwrap();
}

/// One instance with a real listener.
struct Instance {
    domain: String,
    federation: Arc<Federation>,
    _db: TestDb,
}

impl Instance {
    async fn start(name: &str, limits: Limits) -> Self {
        let db = TestDb::start().await;
        save_company(&db, name).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let domain = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let federation = Arc::new(
            Federation::with_limits(
                &config(&domain, true),
                HttpClient::new(),
                db.pool.clone(),
                limits,
            )
            .unwrap(),
        );
        let router = app(
            AppState::new(db.pool.clone()).with_federation(federation.clone()),
            &http_config(),
        );
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self {
            domain,
            federation,
            _db: db,
        }
    }

    fn inbox_url(&self) -> String {
        format!("http://{}/inbox", self.domain)
    }

    fn actor_url(&self) -> String {
        format!("http://{}/actor", self.domain)
    }

    fn activity(&self, number: u32) -> Vec<u8> {
        json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("http://{}/activities/{number}", self.domain),
            "type": "Create",
            "actor": self.actor_url(),
        })
        .to_string()
        .into_bytes()
    }

    async fn stored(&self) -> usize {
        self.federation.inbox.list(100).await.unwrap().len()
    }
}

async fn post(url: &str, headers: Vec<(String, String)>, body: &[u8]) -> (u16, Value) {
    let response = HttpClient::new()
        .exchange(Method::Post, url.to_owned(), headers, body.to_vec(), 65536)
        .await
        .unwrap();
    let problem = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
    (response.status, problem)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_domain_is_refused_in_both_directions() {
    let acme = Instance::start("Acme GmbH", generous()).await;
    let beta = Instance::start("Beta AG", generous()).await;
    acme.federation
        .deliver(&beta.inbox_url(), &acme.activity(1))
        .await
        .unwrap();
    assert_eq!(beta.stored().await, 1);
    // Acme is in the cache of beta now, which makes no difference to the block.
    assert!(
        beta.federation
            .discovery
            .resolve(&acme.domain)
            .await
            .is_ok()
    );

    beta.federation
        .blocks
        .add(&acme.domain, "spam", "test")
        .await
        .unwrap();

    // Beta refuses what acme delivers, and nothing is stored.
    assert!(matches!(
        acme.federation
            .deliver(&beta.inbox_url(), &acme.activity(2))
            .await,
        Err(DeliveryError::Rejected(403))
    ));
    assert_eq!(beta.stored().await, 1);
    // Beta does not look acme up and sends nothing to it.
    assert!(matches!(
        beta.federation.discovery.resolve(&acme.domain).await,
        Err(DiscoveryError::Blocked(_))
    ));
    assert!(matches!(
        beta.federation.discovery.refresh(&acme.domain).await,
        Err(DiscoveryError::Blocked(_))
    ));
    assert!(matches!(
        beta.federation
            .deliver(&acme.inbox_url(), &beta.activity(1))
            .await,
        Err(DeliveryError::Blocked(_))
    ));
    // Acme itself is not blocked and could still be reached by others.
    assert_eq!(acme.stored().await, 0);

    // Lifting the block restores the exchange.
    assert!(beta.federation.blocks.remove(&acme.domain).await.unwrap());
    acme.federation
        .deliver(&beta.inbox_url(), &acme.activity(2))
        .await
        .unwrap();
    beta.federation
        .deliver(&acme.inbox_url(), &beta.activity(1))
        .await
        .unwrap();
    assert_eq!((beta.stored().await, acme.stored().await), (2, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_block_of_a_host_covers_all_its_ports() {
    let acme = Instance::start("Acme GmbH", generous()).await;
    let beta = Instance::start("Beta AG", generous()).await;
    beta.federation
        .blocks
        .add("127.0.0.1", "", "test")
        .await
        .unwrap();
    assert!(matches!(
        acme.federation
            .deliver(&beta.inbox_url(), &acme.activity(1))
            .await,
        Err(DeliveryError::Rejected(403))
    ));
    assert!(matches!(
        beta.federation
            .deliver(&acme.inbox_url(), &beta.activity(1))
            .await,
        Err(DeliveryError::Blocked(_))
    ));
    assert_eq!((beta.stored().await, acme.stored().await), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sender_that_asks_too_often_is_slowed_down_alone() {
    let limits = Limits {
        inbound: once_per_hour(2),
        ..generous()
    };
    let acme = Instance::start("Acme GmbH", generous()).await;
    let gamma = Instance::start("Gamma KG", generous()).await;
    let beta = Instance::start("Beta AG", limits).await;

    // Requests that do not carry a valid signature do not count against the sender they name.
    let key = acme.federation.keys.active().await.unwrap();
    let body = acme.activity(1);
    let signed = signature::sign(
        &key.key,
        &SigningParams {
            key_id: &key.key_id,
            method: "POST",
            target_uri: &beta.inbox_url(),
            body: Some(&body),
            created: OffsetDateTime::now_utc().unix_timestamp(),
            nonce: &signature::new_nonce().unwrap(),
        },
    )
    .unwrap();
    for _ in 0..5 {
        let headers = vec![
            (
                "content-type".to_owned(),
                "application/activity+json".to_owned(),
            ),
            (
                "content-digest".to_owned(),
                signed.content_digest.clone().unwrap(),
            ),
            ("signature-input".to_owned(), signed.signature_input.clone()),
            ("signature".to_owned(), "sig=:AAAA:".to_owned()),
        ];
        let (status, _) = post(&beta.inbox_url(), headers, &body).await;
        assert_eq!(status, 401);
    }

    for number in 1..=2 {
        acme.federation
            .deliver(&beta.inbox_url(), &acme.activity(number))
            .await
            .unwrap();
    }
    assert!(matches!(
        acme.federation
            .deliver(&beta.inbox_url(), &acme.activity(3))
            .await,
        Err(DeliveryError::Rejected(429))
    ));
    assert_eq!(beta.stored().await, 2);
    // Other senders have their own budget.
    gamma
        .federation
        .deliver(&beta.inbox_url(), &gamma.activity(1))
        .await
        .unwrap();
    assert_eq!(beta.stored().await, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_to_one_partner_are_limited() {
    let limits = Limits {
        outbound: once_per_hour(1),
        ..generous()
    };
    let acme = Instance::start("Acme GmbH", limits).await;
    let beta = Instance::start("Beta AG", generous()).await;
    let gamma = Instance::start("Gamma KG", generous()).await;

    acme.federation
        .deliver(&beta.inbox_url(), &acme.activity(1))
        .await
        .unwrap();
    assert!(matches!(
        acme.federation
            .deliver(&beta.inbox_url(), &acme.activity(2))
            .await,
        Err(DeliveryError::RateLimited(seconds)) if seconds > 0
    ));
    assert_eq!(beta.stored().await, 1);
    // Another partner is not affected.
    acme.federation
        .deliver(&gamma.inbox_url(), &acme.activity(1))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn discovery_lookups_are_limited_per_domain_and_in_total() {
    let per_domain = Limits {
        discovery: once_per_hour(1),
        ..generous()
    };
    let acme = Instance::start("Acme GmbH", per_domain).await;
    let beta = Instance::start("Beta AG", generous()).await;
    let gamma = Instance::start("Gamma KG", generous()).await;

    acme.federation
        .discovery
        .refresh(&beta.domain)
        .await
        .unwrap();
    assert!(matches!(
        acme.federation.discovery.refresh(&beta.domain).await,
        Err(DiscoveryError::RateLimited(seconds)) if seconds > 0
    ));
    // The answer is cached, which costs nothing.
    assert!(
        acme.federation
            .discovery
            .resolve(&beta.domain)
            .await
            .is_ok()
    );
    // Another domain has its own budget.
    acme.federation
        .discovery
        .refresh(&gamma.domain)
        .await
        .unwrap();

    let in_total = Limits {
        discovery_total: once_per_hour(1),
        ..generous()
    };
    let delta = Instance::start("Delta GmbH", in_total).await;
    delta
        .federation
        .discovery
        .refresh(&beta.domain)
        .await
        .unwrap();
    assert!(matches!(
        delta.federation.discovery.refresh(&gamma.domain).await,
        Err(DiscoveryError::RateLimited(_))
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_requests_are_refused() {
    let acme = Instance::start("Acme GmbH", generous()).await;
    let beta = Instance::start("Beta AG", generous()).await;
    let key = acme.federation.keys.active().await.unwrap();

    // A body over the limit of the inbox (1 MiB).
    let mut huge = acme.activity(1);
    huge.extend(std::iter::repeat_n(b' ', 1024 * 1024));
    let signed = signature::sign(
        &key.key,
        &SigningParams {
            key_id: &key.key_id,
            method: "POST",
            target_uri: &beta.inbox_url(),
            body: Some(&huge),
            created: OffsetDateTime::now_utc().unix_timestamp(),
            nonce: &signature::new_nonce().unwrap(),
        },
    )
    .unwrap();
    let headers = |signature_input: String| {
        vec![
            (
                "content-type".to_owned(),
                "application/activity+json".to_owned(),
            ),
            (
                "content-digest".to_owned(),
                signed.content_digest.clone().unwrap(),
            ),
            ("signature-input".to_owned(), signature_input),
            ("signature".to_owned(), signed.signature.clone()),
        ]
    };
    let (status, _) = post(
        &beta.inbox_url(),
        headers(signed.signature_input.clone()),
        &huge,
    )
    .await;
    assert_eq!(status, 413);

    // Signature headers of absurd length are not even parsed.
    let long = format!("{};x=\"{}\"", signed.signature_input, "a".repeat(4096));
    let (status, _) = post(&beta.inbox_url(), headers(long), &acme.activity(1)).await;
    assert_eq!(status, 401);
    assert_eq!(beta.stored().await, 0);
}

#[tokio::test]
async fn a_public_instance_never_talks_to_internal_addresses() {
    let db = TestDb::start().await;
    let federation =
        Federation::new(&config("f1.com", false), HttpClient::new(), db.pool.clone()).unwrap();
    let activity = b"{}";
    for url in [
        "https://127.0.0.1/inbox",
        "https://127.0.0.1:8080/inbox",
        "https://localhost/inbox",
        "https://localhost:8443/inbox",
        "https://10.0.0.5/inbox",
        "https://169.254.169.254/latest/meta-data/",
        "https://metadata/computeMetadata/v1/",
        "https://db.internal/inbox",
        "https://printer.local/inbox",
        "https://router.home.arpa/inbox",
        "https://f2.test/inbox",
        "https://f1.com@evil.com/inbox",
        "https://user:secret@f2.com/inbox",
        "https://[::1]/inbox",
        "https://evil.com\\@f2.com/inbox",
        "http://f2.com/inbox",
    ] {
        assert!(
            matches!(
                federation.deliver(url, activity).await,
                Err(DeliveryError::InvalidTarget(_))
            ),
            "deliver {url}"
        );
        assert!(
            matches!(
                federation.get_signed(url, 1024).await,
                Err(DeliveryError::InvalidTarget(_))
            ),
            "fetch {url}"
        );
    }
    for domain in [
        "127.0.0.1",
        "localhost:8080",
        "10.0.0.5",
        "169.254.169.254",
        "db.internal",
        "metadata",
        "f2.test",
    ] {
        assert!(
            matches!(
                federation.discovery.resolve(domain).await,
                Err(DiscoveryError::Invalid(_))
            ),
            "resolve {domain}"
        );
    }
}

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

/// An instance behind the router with logins, to call the admin endpoints.
struct Admin {
    app: Router,
    pair: EcdsaKeyPair,
    rng: SystemRandom,
    db: TestDb,
}

async fn admin() -> Admin {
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
    let auth = AuthConfig {
        issuer: ISSUER.to_owned(),
        audience: "fedifinance-api".to_owned(),
        jwks_url: Some(format!("{ISSUER}/protocol/openid-connect/certs")),
        service_url: ISSUER.to_owned(),
        jwks_cache: HOUR,
        jwks_min_refresh: Duration::from_secs(30),
        leeway: Duration::from_secs(30),
        admin_url: String::new(),
        admin_api_key: None,
        client_roles: Vec::new(),
    };
    let verifier = Verifier::with_source(&auth, Arc::new(Jwks(jwks.to_string().into_bytes())));
    let federation = Federation::with_limits(
        &config("f1.com", false),
        HttpClient::new(),
        db.pool.clone(),
        generous(),
    )
    .unwrap();
    let state = AppState::new(db.pool.clone())
        .with_auth(Arc::new(verifier))
        .with_federation(Arc::new(federation));
    Admin {
        app: app(state, &http_config()),
        pair,
        rng,
        db,
    }
}

impl Admin {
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

    async fn as_owner(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call(method, uri, Some(&self.token(&["owner"])), body)
            .await
    }
}

#[tokio::test]
async fn the_blocklist_endpoints_need_the_permission_and_are_audited() {
    let admin = admin().await;
    for (method, uri, body) in [
        ("GET", "/api/v1/federation/blocks", None),
        (
            "POST",
            "/api/v1/federation/blocks",
            Some(json!({"domain": "evil.com"})),
        ),
        ("DELETE", "/api/v1/federation/blocks/evil.com", None),
    ] {
        let (status, _) = admin.call(method, uri, None, body.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        let (status, _) = admin
            .call(method, uri, Some(&admin.token(&["accountant"])), body)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
    }
    let (status, list) = admin
        .as_owner("GET", "/api/v1/federation/blocks", None)
        .await;
    assert_eq!((status, &list["items"]), (StatusCode::OK, &json!([])));

    let (status, block) = admin
        .as_owner(
            "POST",
            "/api/v1/federation/blocks",
            Some(json!({"domain": " Evil.COM ", "reason": "spam"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{block}");
    assert_eq!(block["domain"], "evil.com");
    assert_eq!(block["reason"], "spam");
    assert_eq!(block["created_by"], format!("user:{OWNER_ID}"));
    let (status, problem) = admin
        .as_owner(
            "POST",
            "/api/v1/federation/blocks",
            Some(json!({"domain": "evil.com"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    for (body, why) in [
        (json!({"domain": "https://evil.com"}), "not a domain"),
        (json!({"domain": "f1.com"}), "own domain"),
        (json!({"domain": "f1.com:8443"}), "own host"),
        (
            json!({"domain": "a.com", "reason": "x".repeat(501)}),
            "reason",
        ),
    ] {
        let (status, problem) = admin
            .as_owner("POST", "/api/v1/federation/blocks", Some(body))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{why}: {problem}");
    }
    let (_, list) = admin
        .as_owner("GET", "/api/v1/federation/blocks", None)
        .await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);

    // A link to a blocked partner is not requested.
    let (status, problem) = admin
        .as_owner(
            "POST",
            "/api/v1/federation/links",
            Some(json!({"domain": "shop.evil.com"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");

    let (status, _) = admin
        .as_owner("DELETE", "/api/v1/federation/blocks/Evil.com", None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for uri in [
        "/api/v1/federation/blocks/evil.com",
        "/api/v1/federation/blocks/not%20a%20domain",
    ] {
        let (status, _) = admin.as_owner("DELETE", uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }

    let records = AuditLog::new(admin.db.pool.clone())
        .read_after(0, 100)
        .await
        .unwrap();
    let actions: Vec<_> = records
        .iter()
        .filter(|record| record.action.starts_with("federation.domain_"))
        .map(|record| (record.action.as_str(), record.payload["domain"].clone()))
        .collect();
    assert_eq!(
        actions,
        [
            ("federation.domain_blocked", json!("evil.com")),
            ("federation.domain_unblocked", json!("evil.com")),
        ]
    );
}
