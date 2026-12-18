//! The chart of accounts (E06-01) through the HTTP API against a real PostgreSQL (Testcontainers, Docker must be
//! running).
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
        jwks::{BoxFuture, KeySource},
    },
};
use fedifinance_common::config::{AuthConfig, HttpConfig};
use fedifinance_infra::{audit::AuditLog, testing::TestDb};
use http_body_util::BodyExt;
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::{Value, json};
use tower::ServiceExt;

const ISSUER: &str = "https://id.example.com/auth/v1";
const OWNER_ID: &str = "00000000-0000-4000-8000-00000000000a";

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

struct Keys(Vec<u8>);

impl KeySource for Keys {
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
    let verifier = Verifier::with_source(&config, Arc::new(Keys(jwks.to_string().into_bytes())));
    let state = AppState::new(db.pool.clone()).with_auth(Arc::new(verifier));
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
    fn token(&self, subject: &str, roles: &[&str]) -> String {
        let claims = json!({
            "iss": ISSUER, "aud": ["fedifinance-api"], "sub": subject, "typ": "Bearer",
            "exp": 4_000_000_000_i64, "iat": 1_700_000_000, "preferred_username": subject,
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

    fn owner(&self) -> String {
        self.token(OWNER_ID, &["owner"])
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

    async fn audit(&self) -> Vec<(String, String, Value)> {
        AuditLog::new(self.db.pool.clone())
            .read_after(0, 100)
            .await
            .unwrap()
            .into_iter()
            .map(|record| (record.actor, record.action, record.payload))
            .collect()
    }
}

async fn put_company_with_chart(h: &Harness, chart: Option<&str>) {
    let (status, body) = h
        .call(
            "PUT",
            "/api/v1/company",
            Some(&h.owner()),
            Some(json!({
                "name": "Acme GmbH",
                "legal_form": "gmbh",
                "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München"},
                "tax": {"tax_mode": "regular", "chart_of_accounts": chart},
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

fn field_errors(body: &Value) -> Vec<&str> {
    body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| error["field"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn permissions_follow_the_role_matrix() {
    let h = harness().await;
    let clerk = h.token("c", &["clerk"]);
    let accountant = h.token("a", &["accountant"]);
    let new = json!({"number": "12000", "name": "Sparkasse", "type": "asset"});

    // Without a token nothing works.
    let (status, _) = h.call("GET", "/api/v1/accounts", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A clerk may read the chart of accounts but neither change nor import it.
    let (status, _) = h.call("GET", "/api/v1/accounts", Some(&clerk), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = h
        .call("POST", "/api/v1/accounts", Some(&clerk), Some(new.clone()))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&clerk),
            Some(json!({"chart": "skr03"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = h
        .call("POST", "/api/v1/accounts", Some(&accountant), Some(new))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = h
        .call(
            "PUT",
            "/api/v1/accounts/12000",
            Some(&clerk),
            Some(json!({"name": "x", "type": "asset", "active": true})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn accounts_are_created_read_and_changed() {
    let h = harness().await;
    let owner = h.owner();

    let (status, created) = h
        .call(
            "POST",
            "/api/v1/accounts",
            Some(&owner),
            Some(json!({"number": " 0400 ", "name": " Technische Anlagen ", "type": "asset"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["number"], "0400");
    assert_eq!(created["name"], "Technische Anlagen");
    assert_eq!(created["type"], "asset");
    assert_eq!(created["chart"], Value::Null);
    assert_eq!(created["active"], true);
    assert_eq!(created["created_by"], format!("user:{OWNER_ID}"));

    let (status, again) = h
        .call(
            "POST",
            "/api/v1/accounts",
            Some(&owner),
            Some(json!({"number": "0400", "name": "Other", "type": "expense"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");

    let (status, fetched) = h
        .call("GET", "/api/v1/accounts/0400", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["name"], "Technische Anlagen");
    let (status, _) = h
        .call("GET", "/api/v1/accounts/9999", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, updated) = h
        .call(
            "PUT",
            "/api/v1/accounts/0400",
            Some(&owner),
            Some(json!({"name": "Maschinen", "type": "asset", "active": false})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "Maschinen");
    assert_eq!(updated["active"], false);
    let (status, _) = h
        .call(
            "PUT",
            "/api/v1/accounts/9999",
            Some(&owner),
            Some(json!({"name": "x", "type": "asset", "active": true})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // There is no way to delete an account.
    let (status, _) = h
        .call("DELETE", "/api/v1/accounts/0400", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    let audit = h.audit().await;
    let actions: Vec<_> = audit.iter().map(|(_, action, _)| action.as_str()).collect();
    assert_eq!(actions, ["account.created", "account.updated"]);
    assert_eq!(audit[1].0, format!("user:{OWNER_ID}"));
}

#[tokio::test]
async fn invalid_accounts_are_rejected_with_all_errors() {
    let h = harness().await;
    let owner = h.owner();
    for number in ["120", "12a4", "123456789", ""] {
        let (status, body) = h
            .call(
                "POST",
                "/api/v1/accounts",
                Some(&owner),
                Some(json!({"number": number, "name": "  ", "type": "asset"})),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{number}: {body}");
        assert_eq!(field_errors(&body), ["name", "number"], "{number}");
    }
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/accounts",
            Some(&owner),
            Some(json!({"number": "1200", "name": "Bank", "type": "income"})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, body) = h
        .call(
            "PUT",
            "/api/v1/accounts/1200",
            Some(&owner),
            Some(json!({"name": "", "type": "asset", "active": true})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(field_errors(&body), ["name"]);
    assert!(h.audit().await.is_empty());
}

#[tokio::test]
async fn a_standard_chart_is_imported_and_listed() {
    let h = harness().await;
    let owner = h.owner();

    let (status, imported) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&owner),
            Some(json!({"chart": "skr04"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    assert_eq!(imported["chart"], "skr04");
    let added = imported["added"].as_u64().unwrap();
    assert!(added > 80);
    assert_eq!(imported["skipped"], 0);

    // Importing again adds nothing.
    let (status, repeated) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&owner),
            Some(json!({"chart": "skr04"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(repeated["added"], 0);
    assert_eq!(repeated["skipped"], added);

    // The two standard charts are not mixed.
    let (status, conflict) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&owner),
            Some(json!({"chart": "skr03"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");

    let (status, page) = h
        .call(
            "GET",
            "/api/v1/accounts?per_page=10&type=revenue&search=erl",
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["per_page"], 10);
    assert!(page["total"].as_u64().unwrap() > 0);
    for item in page["items"].as_array().unwrap() {
        assert_eq!(item["type"], "revenue");
        assert_eq!(item["chart"], "skr04");
    }

    let (_, by_number) = h
        .call("GET", "/api/v1/accounts?search=1800", Some(&owner), None)
        .await;
    assert_eq!(by_number["items"][0]["number"], "1800");
    assert_eq!(by_number["items"][0]["name"], "Bank");

    let (status, _) = h
        .call("GET", "/api/v1/accounts?per_page=0", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = h
        .call("GET", "/api/v1/accounts?type=nonsense", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Deactivated accounts are hidden unless asked for.
    let (_, total_before) = h
        .call("GET", "/api/v1/accounts?per_page=1", Some(&owner), None)
        .await;
    h.call(
        "PUT",
        "/api/v1/accounts/1800",
        Some(&owner),
        Some(json!({"name": "Bank", "type": "asset", "active": false})),
    )
    .await;
    let (_, total_after) = h
        .call("GET", "/api/v1/accounts?per_page=1", Some(&owner), None)
        .await;
    assert_eq!(
        total_after["total"].as_u64().unwrap(),
        total_before["total"].as_u64().unwrap() - 1
    );
    let (_, with_inactive) = h
        .call(
            "GET",
            "/api/v1/accounts?per_page=1&include_inactive=true",
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(with_inactive["total"], total_before["total"]);

    let audit = h.audit().await;
    let (_, action, payload) = &audit[0];
    assert_eq!(action, "account.chart_imported");
    assert_eq!(payload["chart"], "skr04");
    assert_eq!(payload["added"], added);
}

#[tokio::test]
async fn the_chart_is_reset_to_switch_to_the_other_standard_chart() {
    let h = harness().await;
    let owner = h.owner();
    let clerk = h.token("c", &["clerk"]);

    let (status, _) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&owner),
            Some(json!({"chart": "skr04"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Without bookings.write nothing is deleted.
    let (status, _) = h
        .call("DELETE", "/api/v1/accounts", Some(&clerk), None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = h.call("DELETE", "/api/v1/accounts", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, reset) = h
        .call("DELETE", "/api/v1/accounts", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{reset}");
    assert!(reset["deleted"].as_u64().unwrap() > 80);
    let (_, page) = h.call("GET", "/api/v1/accounts", Some(&owner), None).await;
    assert_eq!(page["total"], 0);

    let (status, imported) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&owner),
            Some(json!({"chart": "skr03"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");

    let audit = h.audit().await;
    assert!(
        audit
            .iter()
            .any(|(_, action, payload)| action == "account.chart_reset"
                && payload["charts"] == json!(["skr04"]))
    );
}

#[tokio::test]
async fn the_import_defaults_to_the_chart_of_the_company() {
    let h = harness().await;
    let owner = h.owner();

    // Without a company, and with a company without a chart, the chart must be named.
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&owner),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(field_errors(&body), ["chart"]);
    put_company_with_chart(&h, None).await;
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&owner),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    put_company_with_chart(&h, Some("skr03")).await;
    let (status, imported) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&owner),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    assert_eq!(imported["chart"], "skr03");
    let (_, bank) = h
        .call("GET", "/api/v1/accounts/1200", Some(&owner), None)
        .await;
    assert_eq!(bank["name"], "Bank");
    assert_eq!(bank["chart"], "skr03");
    let (_, leading_zero) = h
        .call("GET", "/api/v1/accounts/0027", Some(&owner), None)
        .await;
    assert_eq!(leading_zero["type"], "asset");
}
