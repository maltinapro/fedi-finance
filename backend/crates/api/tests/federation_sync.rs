//! The synchronisation of master data (E05-07) between instances over real HTTP on the loopback interface: the
//! initial fetch when a link is made, `Update` activities when the company changes, the partner view of the actor
//! for signed requests, the conflict rules and the removal of the data with the link. Needs Docker (one PostgreSQL
//! per instance, started with Testcontainers).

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

/// The company as it is stored: the address is public, e-mail, VAT ID and managing directors are released to
/// partners, the phone number and the tax number stay private.
fn company_data(name: &str, email: Option<&str>) -> Value {
    json!({
        "name": name,
        "legal_form": "gmbh",
        "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München", "country": "DE"},
        "email": email,
        "phone": "+49 89 123456",
        "vat_id": "DE123456789",
        "tax_number": "143/815/08156",
        "managing_directors": ["Erika Muster"],
        "visibility": {
            "address": "public",
            "email": "partner",
            "vat_id": "partner",
            "managing_directors": "partner",
        },
    })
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
                data: company_data(name, Some("info@example.com")),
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

    /// Accepts or removes (`action`) the link to `partner`.
    async fn decide(&self, partner: &Instance, action: &str) -> (StatusCode, Value) {
        self.api(
            "POST",
            &format!("/api/v1/federation/links/{}/{action}", partner.domain),
            None,
        )
        .await
    }

    /// Makes the link between `self` (asks) and `partner` (accepts).
    async fn link(&self, partner: &Instance) {
        assert_eq!(self.request(partner).await.0, StatusCode::CREATED);
        assert_eq!(partner.decide(self, "accept").await.0, StatusCode::OK);
    }

    /// Fetches the company of `partner` and delivers the own company to it, by hand.
    async fn sync(&self, partner: &Instance) -> (StatusCode, Value) {
        self.api(
            "POST",
            &format!("/api/v1/federation/links/{}/sync", partner.domain),
            None,
        )
        .await
    }

    /// The company data that `partner` released to this instance.
    async fn company_of(&self, partner: &Instance) -> (StatusCode, Value) {
        self.api(
            "GET",
            &format!("/api/v1/federation/links/{}/company", partner.domain),
            None,
        )
        .await
    }

    /// Waits until the company of `partner` is as `done` wants it (an `Update` is delivered in the background).
    async fn company_when(&self, partner: &Instance, done: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..100 {
            let (status, company) = self.company_of(partner).await;
            if status == StatusCode::OK && done(&company) {
                return company;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the expected company data never arrived");
    }

    /// Waits until the audit log contains the expected entry (the profile can be visible first).
    async fn audit_when(&self, done: impl Fn(&[(String, Value)]) -> bool) {
        for _ in 0..100 {
            let entries = self.audited().await;
            if done(&entries) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the expected audit entry never arrived");
    }

    /// Changes the company of this instance through the API.
    async fn change_company(&self, data: Value) {
        let (status, body) = self.api("PUT", "/api/v1/company", Some(data)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    async fn audited(&self) -> Vec<(String, Value)> {
        AuditLog::new(self.db.pool.clone())
            .read_after(0, 100)
            .await
            .unwrap()
            .into_iter()
            .filter(|record| record.entity_type.as_deref() == Some("federation_partner_profile"))
            .map(|record| (record.action, record.payload))
            .collect()
    }

    /// The actor document as `self` gets it from `partner`, with a request signed by `self`.
    async fn signed_actor_of(&self, partner: &Instance) -> Result<Value, DeliveryError> {
        let body = self
            .federation
            .get_signed(&partner.actor_url(), 65536)
            .await?;
        Ok(serde_json::from_slice(&body).unwrap())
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

    fn update(&self, number: u32, object: Value) -> Value {
        json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("http://{}/activities/hand-made-{number}", self.domain),
            "type": "Update",
            "actor": self.actor_url(),
            "object": object,
        })
    }
}

/// What an `Update` of `instance` with `version` says about its company.
fn company_object(instance: &Instance, version: u32, name: &str) -> Value {
    json!({
        "id": instance.actor_url(),
        "type": ["Organization", "Company"],
        "version": version,
        "name": name,
        "legalForm": "gmbh",
    })
}

#[tokio::test]
async fn a_new_link_fetches_the_partner_view_in_both_directions() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    assert_eq!(f1.company_of(&f2).await.0, StatusCode::NOT_FOUND);

    // Asked, but not accepted: nothing is released.
    assert_eq!(f1.request(&f2).await.0, StatusCode::CREATED);
    assert_eq!(f1.company_of(&f2).await.0, StatusCode::NOT_FOUND);
    assert_eq!(f2.company_of(&f1).await.0, StatusCode::NOT_FOUND);

    assert_eq!(f2.decide(&f1, "accept").await.0, StatusCode::OK);
    for (me, partner, name) in [(&f1, &f2, "F2 GmbH"), (&f2, &f1, "F1 GmbH")] {
        let (status, company) = me.company_of(partner).await;
        assert_eq!(status, StatusCode::OK, "{company}");
        assert_eq!(company["domain"], partner.domain.as_str());
        assert_eq!(company["name"], name);
        assert_eq!(company["legal_form"], "gmbh");
        assert_eq!(company["version"], 1);
        // Released to partners (and to everybody for the address) ...
        assert_eq!(company["address"]["city"], "München");
        assert_eq!(company["email"], "info@example.com");
        assert_eq!(company["vat_id"], "DE123456789");
        assert_eq!(company["managing_directors"], json!(["Erika Muster"]));
        // ... and what stays private never leaves the instance.
        assert!(company["phone"].is_null(), "{company}");
        assert!(company["tax_number"].is_null(), "{company}");
        assert!(me.audited().await.iter().any(|(action, payload)| action
            == "federation.partner_company_stored"
            && payload["source"] == "fetch"));
    }

    // Master data is only read with a token.
    assert_eq!(
        f1.call(
            "GET",
            &format!("/api/v1/federation/links/{}/company", f2.domain),
            None,
            None
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn the_actor_shows_the_partner_view_only_to_linked_partners() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    let f3 = Instance::start("F3 GmbH", &tokens).await;

    // Without a signature everybody gets the public view, which is not shared with caches under a signature.
    let response = f2
        .app
        .clone()
        .oneshot(Request::get("/actor").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::VARY], "Signature-Input");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let public: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(public["address"]["city"], "München");
    for hidden in ["email", "vatId", "managingDirectors", "phone", "taxNumber"] {
        assert!(public.get(hidden).is_none(), "{hidden}");
    }

    // A signature of an instance that is not a partner (yet) does not open anything.
    assert!(matches!(
        f1.signed_actor_of(&f2).await,
        Err(DeliveryError::Rejected(403))
    ));
    f1.link(&f2).await;
    assert!(matches!(
        f3.signed_actor_of(&f2).await,
        Err(DeliveryError::Rejected(403))
    ));
    let partner_view = f1.signed_actor_of(&f2).await.unwrap();
    assert_eq!(partner_view["email"], "info@example.com");
    assert_eq!(partner_view["vatId"], "DE123456789");
    assert_eq!(partner_view["managingDirectors"], json!(["Erika Muster"]));
    for hidden in ["phone", "taxNumber"] {
        assert!(partner_view.get(hidden).is_none(), "{hidden}");
    }
    // The publication keys are still part of the document, so that it validates like the public view.
    assert!(partner_view.get("publicKey").is_some());

    // A broken signature is not a public request.
    let response = f2
        .app
        .clone()
        .oneshot(
            Request::get("/actor")
                .header("signature-input", "sig1=();created=1")
                .header("signature", "sig1=:AAAA:")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_change_of_the_company_arrives_at_the_partners() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    let f3 = Instance::start("F3 GmbH", &tokens).await;
    f1.link(&f2).await;
    f3.link(&f2).await;

    let mut data = company_data("F2 Holding GmbH", None);
    data["visibility"]["phone"] = json!("partner");
    f2.change_company(data).await;

    for partner in [&f1, &f3] {
        let company = partner
            .company_when(&f2, |company| company["name"] == "F2 Holding GmbH")
            .await;
        assert_eq!(company["version"], 2);
        // The new snapshot replaces the old one: the e-mail address is no longer there, the phone number is.
        assert!(company["email"].is_null(), "{company}");
        assert_eq!(company["phone"], "+49 89 123456");
        assert!(company["tax_number"].is_null(), "{company}");
        partner
            .audit_when(|entries| {
                entries.iter().any(|(action, payload)| {
                    action == "federation.partner_company_stored"
                        && payload["source"] == "update"
                        && payload["version"] == 2
                })
            })
            .await;
    }

    // A save that changes nothing creates no version and sends nothing.
    f2.change_company(company_data("F2 Holding GmbH", None))
        .await;
}

#[tokio::test]
async fn updates_follow_the_conflict_rules() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    let f3 = Instance::start("F3 GmbH", &tokens).await;
    f1.link(&f2).await;
    f2.change_company(company_data("F2 Neu GmbH", Some("neu@example.com")))
        .await;
    f1.company_when(&f2, |company| company["version"] == 2)
        .await;

    // An older version (or the same one again) changes nothing, but is acknowledged: a delivery is not repeated.
    for (number, version) in [(1, 1), (2, 2)] {
        let object = company_object(&f2, version, "Stale GmbH");
        f2.deliver(&f1, f2.update(number, object)).await.unwrap();
    }
    let (_, company) = f1.company_of(&f2).await;
    assert_eq!(company["name"], "F2 Neu GmbH");
    assert_eq!(company["email"], "neu@example.com");

    // A newer version replaces the data completely; what it leaves out is gone.
    let mut object = company_object(&f2, 7, "F2 Seven GmbH");
    object["inbox"] = json!("http://evil.example/inbox");
    f2.deliver(&f1, f2.update(3, object)).await.unwrap();
    let (_, company) = f1.company_of(&f2).await;
    assert_eq!(company["name"], "F2 Seven GmbH");
    assert_eq!(company["version"], 7);
    assert!(company["email"].is_null());

    // An Update that is not about the sender, or not a company, is refused and not stored.
    let foreign = company_object(&f3, 8, "Not F2");
    let mut without_name = company_object(&f2, 8, "x");
    without_name["name"] = json!(" ");
    let mut version_zero = company_object(&f2, 0, "x");
    version_zero["version"] = json!(0);
    let mut foreign_context = company_object(&f2, 8, "x");
    foreign_context["@context"] = json!(["https://evil.example/context"]);
    let mut too_long = company_object(&f2, 8, "x");
    too_long["name"] = json!("x".repeat(1001));
    for (number, object) in [
        (10, foreign),
        (11, without_name),
        (12, version_zero),
        (13, foreign_context),
        (14, too_long),
        (15, json!("https://f2.example/actor")),
        (16, json!(null)),
    ] {
        let result = f2.deliver(&f1, f2.update(number, object)).await;
        assert!(
            matches!(result, Err(DeliveryError::Rejected(400))),
            "{number}: {result:?}"
        );
    }
    let (_, company) = f1.company_of(&f2).await;
    assert_eq!(company["name"], "F2 Seven GmbH");

    // Only a partner may send company data.
    let result = f3
        .deliver(&f1, f3.update(1, company_object(&f3, 9, "F3 GmbH")))
        .await;
    assert!(
        matches!(result, Err(DeliveryError::Rejected(403))),
        "{result:?}"
    );
    assert_eq!(f1.company_of(&f3).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_company_data_goes_with_the_link() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    f1.link(&f2).await;
    assert_eq!(f1.company_of(&f2).await.0, StatusCode::OK);
    assert_eq!(f2.company_of(&f1).await.0, StatusCode::OK);

    // The partner that is removed can no longer send an Update, and its data is gone on the side that ended the link.
    assert_eq!(f1.decide(&f2, "remove").await.0, StatusCode::OK);
    assert_eq!(f1.company_of(&f2).await.0, StatusCode::NOT_FOUND);
    assert_eq!(f2.company_of(&f1).await.0, StatusCode::NOT_FOUND);
    let result = f2
        .deliver(&f1, f2.update(1, company_object(&f2, 5, "F2 GmbH")))
        .await;
    assert!(
        matches!(result, Err(DeliveryError::Rejected(403))),
        "{result:?}"
    );
    assert!(matches!(
        f2.signed_actor_of(&f1).await,
        Err(DeliveryError::Rejected(403))
    ));
    assert_eq!(f2.decide(&f1, "remove").await.0, StatusCode::CONFLICT);

    // A new link starts with a fresh fetch.
    f2.link(&f1).await;
    let (status, company) = f2.company_of(&f1).await;
    assert_eq!(status, StatusCode::OK, "{company}");
    assert_eq!(company["name"], "F1 GmbH");
}

#[tokio::test]
async fn a_manual_sync_repairs_what_a_lost_update_left_behind() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    assert_eq!(f1.sync(&f2).await.0, StatusCode::CONFLICT);
    f1.link(&f2).await;

    // F2 holds data of F1 that has a higher version than F1 itself (e.g. F1 was restored from a backup): an Update
    // of F1 would be ignored, a fetch is not.
    f1.deliver(&f2, f1.update(1, company_object(&f1, 40, "F1 Old GmbH")))
        .await
        .unwrap();
    assert_eq!(f2.company_of(&f1).await.1["name"], "F1 Old GmbH");

    let (status, company) = f2.sync(&f1).await;
    assert_eq!(status, StatusCode::OK, "{company}");
    assert_eq!(company["name"], "F1 GmbH");
    assert_eq!(company["version"], 1);
    assert_eq!(f2.company_of(&f1).await.1["name"], "F1 GmbH");

    // The sync also hands over the own company, and the permission is `federation.manage`.
    f2.change_company(company_data("F2 Sync GmbH", None)).await;
    f1.company_when(&f2, |company| company["name"] == "F2 Sync GmbH")
        .await;
    let reader = tokens.token(&["accountant"]);
    let (status, _) = f1
        .call(
            "POST",
            &format!("/api/v1/federation/links/{}/sync", f2.domain),
            Some(&reader),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
