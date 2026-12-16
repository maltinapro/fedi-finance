//! The partner handshake (E05-06) between two instances over real HTTP on the loopback interface: request, accept,
//! reject and remove through `/api/v1/federation/links`, the activities in the inbox of the other side, the
//! notifications for the users and the audit log. Needs Docker (one PostgreSQL per instance, started with
//! Testcontainers).

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use fedifinance_api::{
    AppState, app,
    auth::{
        Verifier,
        http::HttpClient,
        jwks::{BoxFuture, KeySource},
    },
    federation::{DeliveryError, Federation},
};
use fedifinance_common::config::{AuthConfig, FederationConfig, HttpConfig, Secret};
use fedifinance_federation::Domain;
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
use tokio::net::TcpListener;
use tower::ServiceExt;

const ISSUER: &str = "https://id.example.com/auth/v1";
/// A test value for the key that encrypts the private signing keys (not a secret).
const KEK: &str = "0f0e0d0c0b0a09080706050403020100fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0";
const OWNER_ID: &str = "00000000-0000-4000-8000-00000000000a";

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

/// The key that signs the access tokens of all instances of a test.
struct Tokens {
    pair: EcdsaKeyPair,
    rng: SystemRandom,
    jwks: Vec<u8>,
}

impl Tokens {
    fn new() -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .unwrap();
        let point = pair.public_key().as_ref().to_vec();
        let jwks = json!({"keys": [{
            "kid": "k1", "kty": "EC", "alg": "ES256", "use": "sig", "crv": "P-256",
            "x": b64(&point[1..33]), "y": b64(&point[33..65]),
        }]});
        Self {
            pair,
            rng,
            jwks: jwks.to_string().into_bytes(),
        }
    }

    fn verifier(&self) -> Verifier {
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
        Verifier::with_source(&config, Arc::new(Jwks(self.jwks.clone())))
    }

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
}

fn http_config() -> HttpConfig {
    HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: Vec::new(),
        max_body_bytes: 65536,
        request_timeout: Duration::from_secs(10),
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
                    "visibility": {"address": "public"},
                }),
            },
            "test",
            true,
        )
        .await
        .unwrap();
}

/// One instance with a real listener and the API.
struct Instance {
    domain: String,
    federation: Arc<Federation>,
    app: Router,
    db: TestDb,
    owner: String,
}

impl Instance {
    async fn start(name: &str, tokens: &Tokens) -> Self {
        Self::start_with(name, tokens, false).await
    }

    /// With `broken_inbox`, the instance can be found but its inbox always fails.
    async fn start_with(name: &str, tokens: &Tokens, broken_inbox: bool) -> Self {
        let db = TestDb::start().await;
        save_company(&db, name).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let domain = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let federation = Arc::new(
            Federation::new(
                &FederationConfig {
                    domain: Domain::parse(&domain).unwrap(),
                    allow_insecure_http: true,
                    cache: Duration::from_secs(3600),
                    key_encryption_key: Secret::new(KEK),
                },
                HttpClient::new(),
                db.pool.clone(),
            )
            .unwrap(),
        );
        let router = app(
            AppState::new(db.pool.clone())
                .with_auth(Arc::new(tokens.verifier()))
                .with_federation(federation.clone()),
            &http_config(),
        );
        let served = if broken_inbox {
            Router::new()
                .route(
                    "/inbox",
                    post(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
                )
                .fallback_service(router.clone())
        } else {
            router.clone()
        };
        tokio::spawn(async move { axum::serve(listener, served).await });
        Self {
            domain,
            federation,
            app: router,
            db,
            owner: tokens.token(&["owner"]),
        }
    }

    fn actor_url(&self) -> String {
        format!("http://{}/actor", self.domain)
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

    /// As the owner.
    async fn api(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call(method, uri, Some(&self.owner), body).await
    }

    /// Asks `partner` to link up.
    async fn request(&self, partner: &Instance) -> (StatusCode, Value) {
        self.api(
            "POST",
            "/api/v1/federation/links",
            Some(json!({"domain": partner.domain})),
        )
        .await
    }

    /// Accepts, rejects or removes (`action`) the link to `partner`.
    async fn decide(&self, partner: &Instance, action: &str) -> (StatusCode, Value) {
        self.api(
            "POST",
            &format!("/api/v1/federation/links/{}/{action}", partner.domain),
            None,
        )
        .await
    }

    /// The state of the link to `partner`, `None` if there is none.
    async fn state_of(&self, partner: &Instance) -> Option<String> {
        let (status, body) = self.api("GET", "/api/v1/federation/links", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|link| link["domain"] == partner.domain.as_str())
            .map(|link| link["state"].as_str().unwrap().to_owned())
    }

    /// The kinds of the notifications of the owner, the latest first.
    async fn notifications(&self) -> Vec<String> {
        let (status, body) = self.api("GET", "/api/v1/notifications", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["kind"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn audited(&self) -> Vec<String> {
        AuditLog::new(self.db.pool.clone())
            .read_after(0, 100)
            .await
            .unwrap()
            .into_iter()
            .filter(|record| record.entity_type.as_deref() == Some("federation_link"))
            .map(|record| record.action)
            .collect()
    }

    /// Delivers a hand-made activity of this instance to `partner`.
    async fn deliver(&self, partner: &Instance, activity: Value) -> Result<(), DeliveryError> {
        self.federation
            .deliver(
                &format!("http://{}/inbox", partner.domain),
                activity.to_string().as_bytes(),
            )
            .await
    }

    fn activity(&self, number: u32, kind: &str, object: Value) -> Value {
        json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("http://{}/activities/hand-made-{number}", self.domain),
            "type": kind,
            "actor": self.actor_url(),
            "object": object,
        })
    }
}

#[tokio::test]
async fn a_request_is_accepted_and_the_link_removed_again() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;

    let (status, link) = f1.request(&f2).await;
    assert_eq!(status, StatusCode::CREATED, "{link}");
    assert_eq!(link["domain"], f2.domain.as_str());
    assert_eq!(link["actor_url"], f2.actor_url());
    assert_eq!(link["state"], "requested");
    assert_eq!(f2.state_of(&f1).await.as_deref(), Some("received"));
    assert_eq!(f2.notifications().await, ["federation.link_requested"]);
    assert!(f1.notifications().await.is_empty());

    // Nothing but a decision makes it a link; the one who asked cannot accept its own request.
    let (status, _) = f1.decide(&f2, "accept").await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = f1.request(&f2).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, link) = f2.decide(&f1, "accept").await;
    assert_eq!(status, StatusCode::OK, "{link}");
    assert_eq!(link["state"], "linked");
    assert_eq!(f1.state_of(&f2).await.as_deref(), Some("linked"));
    assert_eq!(f1.notifications().await, ["federation.link_linked"]);
    // A link is made once.
    assert_eq!(f2.request(&f1).await.0, StatusCode::CONFLICT);
    assert_eq!(f2.decide(&f1, "accept").await.0, StatusCode::CONFLICT);

    // The one who asked ends the link with `Undo`.
    let (status, link) = f1.decide(&f2, "remove").await;
    assert_eq!(status, StatusCode::OK, "{link}");
    assert_eq!(link["state"], "removed");
    assert_eq!(f2.state_of(&f1).await.as_deref(), Some("removed"));
    assert_eq!(
        f2.notifications().await,
        ["federation.link_ended", "federation.link_requested"]
    );
    assert_eq!(f1.decide(&f2, "remove").await.0, StatusCode::CONFLICT);

    // A removed link can be asked for again, and the one who accepted can end it, too.
    assert_eq!(f1.request(&f2).await.0, StatusCode::CREATED);
    assert_eq!(f2.decide(&f1, "accept").await.0, StatusCode::OK);
    let (status, link) = f2.decide(&f1, "remove").await;
    assert_eq!(status, StatusCode::OK, "{link}");
    assert_eq!(f1.state_of(&f2).await.as_deref(), Some("removed"));
    assert_eq!(f1.notifications().await[0], "federation.link_ended");

    assert_eq!(
        f1.audited().await,
        [
            "federation.link_requested",
            "federation.link_linked",
            "federation.link_removed",
            "federation.link_requested",
            "federation.link_linked",
            "federation.link_removed",
        ]
    );
    assert!(AuditLog::new(f1.db.pool.clone()).verify().await.unwrap() >= 6);
}

#[tokio::test]
async fn a_request_can_be_rejected_and_withdrawn() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;

    assert_eq!(f1.request(&f2).await.0, StatusCode::CREATED);
    let (status, link) = f2.decide(&f1, "reject").await;
    assert_eq!(status, StatusCode::OK, "{link}");
    assert_eq!(link["state"], "rejected");
    assert_eq!(f1.state_of(&f2).await.as_deref(), Some("rejected"));
    assert_eq!(f1.notifications().await, ["federation.link_rejected"]);
    assert_eq!(f2.decide(&f1, "reject").await.0, StatusCode::CONFLICT);

    // After a rejection, the request can be repeated; it can be withdrawn while it waits.
    assert_eq!(f1.request(&f2).await.0, StatusCode::CREATED);
    assert_eq!(f2.state_of(&f1).await.as_deref(), Some("received"));
    let (status, link) = f1.decide(&f2, "remove").await;
    assert_eq!(status, StatusCode::OK, "{link}");
    assert_eq!(link["state"], "removed");
    assert_eq!(f2.state_of(&f1).await.as_deref(), Some("removed"));
    assert_eq!(f2.notifications().await[0], "federation.link_withdrawn");
    // The request is gone, so there is nothing to decide.
    assert_eq!(f2.decide(&f1, "accept").await.0, StatusCode::CONFLICT);

    let (status, requests) = f2
        .api("GET", "/api/v1/federation/links?state=received", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(requests["items"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn requests_that_cross_make_the_link() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;

    assert_eq!(f1.request(&f2).await.0, StatusCode::CREATED);
    // F2 asks F1 instead of deciding: that is an acceptance.
    let (status, link) = f2.request(&f1).await;
    assert_eq!(status, StatusCode::CREATED, "{link}");
    assert_eq!(link["state"], "linked");
    assert_eq!(f1.state_of(&f2).await.as_deref(), Some("linked"));
    assert_eq!(f2.state_of(&f1).await.as_deref(), Some("linked"));
}

#[tokio::test]
async fn a_stranger_is_not_linked_by_its_own_activities() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;

    // An answer to a request that was never made changes nothing...
    for (number, kind) in [(1, "Accept"), (2, "Reject"), (3, "Undo")] {
        let activity = f2.activity(
            number,
            kind,
            json!(format!("http://{}/activities/none", f2.domain)),
        );
        f2.deliver(&f1, activity).await.unwrap();
    }
    assert_eq!(f1.state_of(&f2).await, None);
    assert!(f1.notifications().await.is_empty());

    // ...and a request does not link on its own: a user has to decide.
    let follow = f2.activity(4, "Follow", json!(f1.actor_url()));
    f2.deliver(&f1, follow.clone()).await.unwrap();
    assert_eq!(f1.state_of(&f2).await.as_deref(), Some("received"));
    assert_eq!(f1.notifications().await, ["federation.link_requested"]);
    // Delivered again, or answered with a made-up `Accept`: nothing new.
    f2.deliver(&f1, follow).await.unwrap();
    f2.deliver(
        &f1,
        f2.activity(
            5,
            "Accept",
            json!(format!("http://{}/activities/none", f2.domain)),
        ),
    )
    .await
    .unwrap();
    assert_eq!(f1.state_of(&f2).await.as_deref(), Some("received"));
    assert_eq!(f1.notifications().await.len(), 1);
    assert_eq!(f1.audited().await, ["federation.link_received"]);
}

#[tokio::test]
async fn malformed_handshake_activities_are_refused() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;

    for object in [
        json!("https://other.example/actor"),
        json!({"id": 5}),
        Value::Null,
    ] {
        let result = f2.deliver(&f1, f2.activity(1, "Follow", object)).await;
        assert!(
            matches!(result, Err(DeliveryError::Rejected(400))),
            "{result:?}"
        );
    }
    let accept = f2.activity(2, "Accept", json!({"id": "http://x/y", "type": "Note"}));
    assert!(matches!(
        f2.deliver(&f1, accept).await,
        Err(DeliveryError::Rejected(400))
    ));
    let undo = f2.activity(3, "Undo", json!(7));
    assert!(matches!(
        f2.deliver(&f1, undo).await,
        Err(DeliveryError::Rejected(400))
    ));
    assert_eq!(f1.state_of(&f2).await, None);

    // Other activities are stored as before, they are no handshake.
    let create = f2.activity(4, "Create", json!({"type": "Note"}));
    f2.deliver(&f1, create).await.unwrap();
    assert_eq!(f1.federation.inbox.list(100).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_change_that_cannot_be_delivered_is_taken_back() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f3 = Instance::start_with("F3 GmbH", &tokens, true).await;

    let (status, problem) = f1.request(&f3).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{problem}");
    assert_eq!(f1.state_of(&f3).await, None);
    assert!(f1.audited().await.is_empty());

    // A decision that cannot be delivered leaves the request open.
    let follow = f3.activity(1, "Follow", json!(f1.actor_url()));
    f3.deliver(&f1, follow).await.unwrap();
    assert_eq!(f1.state_of(&f3).await.as_deref(), Some("received"));
    let (status, problem) = f1.decide(&f3, "accept").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{problem}");
    assert_eq!(f1.state_of(&f3).await.as_deref(), Some("received"));
}

#[tokio::test]
async fn the_api_checks_permissions_and_input() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    let uri = "/api/v1/federation/links";

    assert_eq!(
        f1.call("GET", uri, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let reader = tokens.token(&["reader"]);
    assert_eq!(
        f1.call("GET", uri, Some(&reader), None).await.0,
        StatusCode::FORBIDDEN
    );
    let body = Some(json!({"domain": f2.domain}));
    assert_eq!(
        f1.call("POST", uri, Some(&reader), body).await.0,
        StatusCode::FORBIDDEN
    );
    let path = format!("{uri}/{}/accept", f2.domain);
    assert_eq!(
        f1.call("POST", &path, Some(&reader), None).await.0,
        StatusCode::FORBIDDEN
    );

    // Not a domain, the own domain, a domain without an instance, a link that is not there.
    for domain in ["https://f2.com/", "f2.com/x", "", &f1.domain] {
        let (status, _) = f1.api("POST", uri, Some(json!({"domain": domain}))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{domain}");
    }
    let (status, _) = f1
        .api("POST", uri, Some(json!({"domain": "127.0.0.1:1"})))
        .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let (status, _) = f1.api("GET", &format!("{uri}?state=nonsense"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for action in ["accept", "reject", "remove"] {
        assert_eq!(
            f1.decide(&f2, action).await.0,
            StatusCode::NOT_FOUND,
            "{action}"
        );
    }
    assert_eq!(f1.state_of(&f2).await, None);
}

#[tokio::test]
async fn without_federation_there_are_no_links() {
    let tokens = Tokens::new();
    let db = TestDb::start().await;
    let router = app(
        AppState::new(db.pool.clone()).with_auth(Arc::new(tokens.verifier())),
        &http_config(),
    );
    let request = Request::builder()
        .uri("/api/v1/federation/links")
        .header(
            header::AUTHORIZATION,
            format!("{} {}", "Bearer", tokens.token(&["owner"])),
        )
        .body(Body::empty())
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
