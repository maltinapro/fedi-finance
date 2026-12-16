//! Adding a business partner by the domain of its instance (E04-04) over real HTTP on the loopback interface:
//! discovery, the request to link up, the partner saved with the source `federated`, and the refresh of the partner
//! when the data it releases changes. Needs Docker (one PostgreSQL per instance, started with Testcontainers).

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
    federation::Federation,
};
use fedifinance_common::config::{AuthConfig, FederationConfig, HttpConfig, Secret};
use fedifinance_federation::Domain;
use fedifinance_infra::{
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
    app: Router,
    _db: TestDb,
    owner: String,
}

impl Instance {
    async fn start(name: &str, tokens: &Tokens) -> Self {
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
        let served = router.clone();
        tokio::spawn(async move { axum::serve(listener, served).await });
        Self {
            domain,
            app: router,
            _db: db,
            owner: tokens.token(&["owner"]),
        }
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

    /// Adds `partner` as a business partner by its domain.
    async fn add(&self, partner: &Instance, body: Value) -> (StatusCode, Value) {
        let mut body = body;
        body["domain"] = json!(partner.domain);
        self.api("POST", "/api/v1/partners/federated", Some(body))
            .await
    }

    async fn partners(&self, query: &str) -> Value {
        let (status, page) = self
            .api("GET", &format!("/api/v1/partners{query}"), None)
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page
    }

    /// Waits until the (only) federated partner is as `done` wants it (an `Update` is delivered in the background).
    async fn partner_when(&self, done: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..100 {
            let page = self.partners("?source=federated").await;
            if let Some(partner) = page["items"].get(0)
                && done(partner)
            {
                return partner.clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the expected partner data never arrived");
    }
}

/// Changes the company of `instance`: the e-mail address is released to partners, the phone number is private.
async fn change_email(instance: &Instance, email: &str) {
    let (status, body) = instance
        .api(
            "PUT",
            "/api/v1/company",
            Some(company_data("F2 GmbH", Some(email))),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_partner_is_added_by_its_domain_and_marked_as_federated() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;

    let (status, added) = f1.add(&f2, json!({"customer": true})).await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    let partner = &added["partner"];
    assert_eq!(partner["source"], "federated");
    assert_eq!(partner["federation_domain"], f2.domain.as_str());
    assert_eq!(partner["name"], "F2 GmbH");
    assert_eq!(partner["customer"], true);
    assert_eq!(partner["supplier"], false);
    // Until the partner accepts, only its public data is known.
    assert_eq!(partner["address"]["city"], "München");
    assert!(partner["email"].is_null(), "{partner}");
    assert!(partner["vat_id"].is_null(), "{partner}");
    assert_eq!(added["link"]["state"], "requested");
    assert_eq!(added["link"]["domain"], f2.domain.as_str());

    // The partner was asked and sees the request.
    let (_, links) = f2
        .api("GET", "/api/v1/federation/links?state=received", None)
        .await;
    assert_eq!(links["items"][0]["domain"], f1.domain.as_str());

    // It is listed with the source, also in the filtered list; local partners are not.
    let (status, local) = f1
        .api(
            "POST",
            "/api/v1/partners",
            Some(json!({"name": "Local AG", "customer": true, "source": "federated", "federation_domain": "x.example"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{local}");
    assert_eq!(local["source"], "local");
    assert!(local["federation_domain"].is_null(), "{local}");
    let all = f1.partners("").await;
    assert_eq!(all["total"], 2);
    let federated = f1.partners("?source=federated").await;
    assert_eq!(federated["total"], 1);
    assert_eq!(federated["items"][0]["id"], partner["id"]);
    // The domain can be searched.
    assert_eq!(
        f1.partners(&format!("?search={}", f2.domain.replace(':', "%3A")))
            .await["total"],
        1
    );

    // Once the partner accepts, the data it releases to partners completes the record.
    assert_eq!(f2.decide(&f1, "accept").await.0, StatusCode::OK);
    let refreshed = f1
        .partner_when(|partner| partner["email"] == "info@example.com")
        .await;
    assert_eq!(refreshed["vat_id"], "DE123456789");
    assert_eq!(refreshed["version"], 2);
    assert_eq!(refreshed["source"], "federated");
    assert!(refreshed["phone"].is_null(), "{refreshed}");
}

#[tokio::test]
async fn a_federated_partner_keeps_the_local_data_and_follows_the_partner() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    let (_, added) = f1.add(&f2, json!({"supplier": true})).await;
    assert_eq!(f2.decide(&f1, "accept").await.0, StatusCode::OK);
    let partner = f1
        .partner_when(|partner| partner["email"] == "info@example.com")
        .await;
    let id = partner["id"].as_str().unwrap();
    assert_eq!(added["partner"]["id"], partner["id"]);

    // Users enrich the record; its source and domain cannot be changed.
    let mut data = partner.clone();
    for key in ["id", "version", "valid_from", "valid_to", "changed_by"] {
        data.as_object_mut().unwrap().remove(key);
    }
    data["number"] = json!("L-100");
    data["notes"] = json!("pays late");
    data["source"] = json!("local");
    data["federation_domain"] = json!("evil.example");
    let (status, saved) = f1
        .api("PUT", &format!("/api/v1/partners/{id}"), Some(data))
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["source"], "federated");
    assert_eq!(saved["federation_domain"], f2.domain.as_str());
    assert_eq!(saved["number"], "L-100");

    // A change at the partner is taken over, what only this instance knows stays.
    change_email(&f2, "new@example.com").await;
    let updated = f1
        .partner_when(|partner| partner["email"] == "new@example.com")
        .await;
    assert_eq!(updated["number"], "L-100");
    assert_eq!(updated["notes"], "pays late");
    assert_eq!(updated["supplier"], true);
    assert_eq!(updated["version"], 4);
}

#[tokio::test]
async fn a_request_of_the_partner_is_accepted_when_it_is_added() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    assert_eq!(f2.request(&f1).await.0, StatusCode::CREATED);

    let (status, added) = f1.add(&f2, json!({"customer": true})).await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    assert_eq!(added["link"]["state"], "linked");
    // The partner is linked already, so the first version has what it releases to partners.
    assert_eq!(added["partner"]["email"], "info@example.com");
    assert_eq!(added["partner"]["vat_id"], "DE123456789");
}

#[tokio::test]
async fn adding_a_partner_is_checked() {
    let tokens = Tokens::new();
    let f1 = Instance::start("F1 GmbH", &tokens).await;
    let f2 = Instance::start("F2 GmbH", &tokens).await;
    let accountant = tokens.token(&["accountant"]);
    let body = json!({"domain": f2.domain, "customer": true});
    let add = |token: Option<String>, body: Value| {
        let f1 = &f1;
        async move {
            f1.call(
                "POST",
                "/api/v1/partners/federated",
                token.as_deref(),
                Some(body),
            )
            .await
        }
    };

    assert_eq!(add(None, body.clone()).await.0, StatusCode::UNAUTHORIZED);
    // Adding asks the partner to link up, which needs the permission for the federation as well.
    assert_eq!(
        add(Some(accountant.clone()), body.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let owner = f1.owner.clone();
    for (invalid, field) in [
        (json!({"domain": f2.domain}), "customer"),
        (json!({"domain": "no domain", "customer": true}), "domain"),
        (json!({"domain": f1.domain, "customer": true}), "domain"),
    ] {
        let (status, problem) = add(Some(owner.clone()), invalid).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["errors"][0]["field"], field, "{problem}");
    }
    // Nothing is saved if the instance cannot be found.
    let (status, problem) = add(
        Some(owner.clone()),
        json!({"domain": "127.0.0.1:1", "customer": true}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{problem}");
    assert_eq!(f1.partners("").await["total"], 0);

    assert_eq!(
        add(Some(owner.clone()), body.clone()).await.0,
        StatusCode::CREATED
    );
    let (status, problem) = add(Some(owner.clone()), body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    assert_eq!(f1.partners("").await["total"], 1);

    let (status, _) = f1.api("GET", "/api/v1/partners?source=local", None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
