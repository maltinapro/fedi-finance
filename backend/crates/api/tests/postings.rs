//! The journal and the classification rules (E06-02) through the HTTP API against a real PostgreSQL (Testcontainers,
//! Docker must be running).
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

fn field_errors(body: &Value) -> Vec<&str> {
    body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| error["field"].as_str().unwrap())
        .collect()
}

fn company(fiscal_year_start_month: u8, currency: &str) -> Value {
    json!({
        "name": "Acme GmbH",
        "legal_form": "gmbh",
        "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München"},
        "tax": {"tax_mode": "regular"},
        "fiscal_year_start_month": fiscal_year_start_month,
        "currency": currency,
    })
}

/// A company whose fiscal year starts in April, with the SKR03 chart.
async fn set_up(h: &Harness) {
    let (status, body) = h
        .call(
            "PUT",
            "/api/v1/company",
            Some(&h.owner()),
            Some(company(4, "EUR")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/accounts/import",
            Some(&h.owner()),
            Some(json!({"chart": "skr03"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

fn line(account: &str, side: &str, amount: &str) -> Value {
    json!({"account": account, "side": side, "amount": amount})
}

fn posting(text: &str, lines: Vec<Value>) -> Value {
    json!({
        "booking_date": "2026-03-31",
        "reference": "ER-42",
        "text": text,
        "counterparty": "Deutsche Telekom AG",
        "lines": lines,
    })
}

/// A compound entry: expense and input tax against the bank account.
fn telekom(account: &str) -> Value {
    posting(
        "Mobilfunk",
        vec![
            line(account, "debit", "100"),
            line("1576", "debit", "19.00"),
            line("1200", "credit", "119.00"),
        ],
    )
}

#[tokio::test]
async fn permissions_follow_the_role_matrix() {
    let h = harness().await;
    set_up(&h).await;
    let clerk = h.token("c", &["clerk"]);
    let (status, _) = h.call("GET", "/api/v1/postings", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for uri in [
        "/api/v1/postings",
        "/api/v1/fiscal-year",
        "/api/v1/posting-rules",
        "/api/v1/posting-rules/match?text=x",
    ] {
        let (status, body) = h.call("GET", uri, Some(&clerk), None).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    }
    let id = "00000000-0000-4000-8000-000000000001";
    for (uri, body) in [
        ("/api/v1/postings".to_owned(), Some(telekom("4920"))),
        (
            "/api/v1/posting-rules".to_owned(),
            Some(json!({"pattern": "x", "debit_account": "4920", "credit_account": "1200"})),
        ),
        (format!("/api/v1/posting-rules/{id}/approve"), None),
        (format!("/api/v1/posting-rules/{id}/reject"), None),
        (format!("/api/v1/posting-rules/{id}/retire"), None),
    ] {
        let (status, _) = h.call("POST", &uri, Some(&clerk), body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
    }
}

#[tokio::test]
async fn a_balanced_compound_entry_is_posted_and_listed() {
    let h = harness().await;
    let accountant = h.token("a", &["accountant"]);

    // Without a company there is no fiscal year and nothing can be posted.
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/postings",
            Some(&accountant),
            Some(telekom("4920")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    set_up(&h).await;
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/postings",
            Some(&accountant),
            Some(telekom("4920")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // The fiscal year starts in April: March is the last period of 2025.
    assert_eq!(body["fiscal_year"], 2025);
    assert_eq!(body["period"], 12);
    assert_eq!(body["number"], 1);
    assert_eq!(body["lines"][0]["amount"], "100.00");
    assert_eq!(body["lines"][1]["account"], "1576");
    assert_eq!(body["lines"][2]["account_name"], "Bank");
    assert_eq!(body["created_by"], "user:a");
    assert_eq!(body["rule_id"], Value::Null);

    let (status, page) = h
        .call(
            "GET",
            "/api/v1/postings?fiscal_year=2025&period=12&account=1576",
            Some(&accountant),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["id"], body["id"]);
    let (_, page) = h
        .call(
            "GET",
            "/api/v1/postings?fiscal_year=2026",
            Some(&accountant),
            None,
        )
        .await;
    assert_eq!(page["total"], 0);

    let (status, year) = h
        .call(
            "GET",
            "/api/v1/fiscal-year?year=2025",
            Some(&accountant),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(year["start"], "2025-04-01");
    assert_eq!(year["end"], "2026-03-31");
    assert_eq!(year["periods"][11]["start"], "2026-03-01");
    let (status, body) = h
        .call(
            "GET",
            "/api/v1/fiscal-year?year=999999",
            Some(&accountant),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(field_errors(&body), ["year"]);

    assert!(
        h.audit()
            .await
            .iter()
            .any(|(actor, action, _)| actor == "user:a" && action == "posting.created")
    );
}

#[tokio::test]
async fn invalid_entries_are_refused() {
    let h = harness().await;
    set_up(&h).await;
    let cases = [
        (
            posting(
                "x",
                vec![line("4920", "debit", "10"), line("1200", "credit", "9.99")],
            ),
            vec!["lines"],
        ),
        (
            posting("x", vec![line("4920", "debit", "10")]),
            vec!["lines"],
        ),
        (
            posting(
                "x",
                vec![line("4920", "debit", "1.001"), line("1200", "credit", "-1")],
            ),
            vec!["lines[0].amount", "lines[1].amount"],
        ),
        (
            posting(
                "x",
                vec![line("9999", "debit", "1"), line("1200", "credit", "1")],
            ),
            vec!["lines[0].account"],
        ),
        (
            json!({"booking_date": "31.03.2026", "reference": " ", "text": "", "lines": []}),
            vec!["reference", "text", "booking_date", "lines"],
        ),
    ];
    for (request, fields) in cases {
        let (status, body) = h
            .call(
                "POST",
                "/api/v1/postings",
                Some(&h.owner()),
                Some(request.clone()),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{request}");
        assert_eq!(field_errors(&body), fields, "{request}");
    }
    let (_, page) = h
        .call("GET", "/api/v1/postings", Some(&h.owner()), None)
        .await;
    assert_eq!(page["total"], 0);
}

#[tokio::test]
async fn proposals_need_approval_before_they_suggest_accounts() {
    let h = harness().await;
    set_up(&h).await;
    let accountant = h.token("a", &["accountant"]);
    let matching = "/api/v1/posting-rules/match?text=Rechnung&counterparty=Deutsche%20Telekom";
    for _ in 0..3 {
        let (status, body) = h
            .call(
                "POST",
                "/api/v1/postings",
                Some(&accountant),
                Some(telekom("4920")),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, page) = h
        .call(
            "GET",
            "/api/v1/posting-rules?status=proposed",
            Some(&accountant),
            None,
        )
        .await;
    assert_eq!(page["total"], 1, "{page}");
    let rule = &page["items"][0];
    assert_eq!(rule["pattern"], "deutsche telekom");
    assert_eq!(rule["debit_account"], "4920");
    assert_eq!(rule["debit_name"], "Telefon");
    assert_eq!(rule["credit_account"], "1200");
    assert_eq!(rule["origin"], "learned");
    assert_eq!(rule["created_by"], "system");
    assert_eq!(rule["support"], 3);
    let (_, found) = h.call("GET", matching, Some(&accountant), None).await;
    assert_eq!(found["rule"], Value::Null);

    let id = rule["id"].as_str().unwrap();
    let approve = format!("/api/v1/posting-rules/{id}/approve");
    let (status, approved) = h.call("POST", &approve, Some(&accountant), None).await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    assert_eq!(approved["status"], "active");
    assert_eq!(approved["decided_by"], "user:a");
    let (status, _) = h.call("POST", &approve, Some(&accountant), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, found) = h.call("GET", matching, Some(&accountant), None).await;
    assert_eq!(found["rule"]["id"], approved["id"]);

    // A rule written by hand is active at once; there is only one active rule per pattern.
    let new = json!({"pattern": "Büro-Miete", "debit_account": "4210", "credit_account": "1200"});
    let (status, created) = h
        .call(
            "POST",
            "/api/v1/posting-rules",
            Some(&accountant),
            Some(new.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["pattern"], "büro miete");
    assert_eq!(created["status"], "active");
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/posting-rules",
            Some(&accountant),
            Some(new),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/posting-rules",
            Some(&accountant),
            Some(
                json!({"pattern": "Rechnung 1", "debit_account": "1200", "credit_account": "1200"}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(field_errors(&body), ["credit_account", "pattern"]);
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/posting-rules/00000000-0000-4000-8000-000000000001/retire",
            Some(&accountant),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn postings_fix_the_fiscal_year_currency_and_account_types() {
    let h = harness().await;
    set_up(&h).await;
    // Both can change while nothing is posted.
    for body in [company(1, "CHF"), company(4, "EUR")] {
        let (status, body) = h
            .call("PUT", "/api/v1/company", Some(&h.owner()), Some(body))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/postings",
            Some(&h.owner()),
            Some(telekom("4920")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, body) = h
        .call(
            "PUT",
            "/api/v1/company",
            Some(&h.owner()),
            Some(company(1, "CHF")),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(field_errors(&body), ["fiscal_year_start_month", "currency"]);

    let (status, body) = h
        .call(
            "PUT",
            "/api/v1/accounts/4920",
            Some(&h.owner()),
            Some(json!({"name": "Telefon", "type": "asset", "active": true})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, _) = h
        .call("DELETE", "/api/v1/accounts", Some(&h.owner()), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}
