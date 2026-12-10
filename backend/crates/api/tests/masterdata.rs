//! Company, partners and articles (E04-01, E04-03, E04-05, E04-10, E04-13) through the HTTP API against a real
//! PostgreSQL (Testcontainers, Docker must be running).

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

const ISSUER: &str = "https://id.example.com/realms/acme";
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
            "realm_access": {"roles": roles},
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

fn company() -> Value {
    json!({
        "name": "Acme GmbH",
        "legal_form": "gmbh",
        "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München"},
        "email": "buchhaltung@acme.example",
        "vat_id": "DE123456789",
        "register_court": "Amtsgericht München",
        "register_number": "HRB 12345",
        "managing_directors": ["Ada Acme"],
        "bank_accounts": [{"iban": "de89 3704 0044 0532 0130 00", "bic": "cobadeffxxx"}],
        "appearance": {"accent_color": "#0b57d0"},
    })
}

fn partner(name: &str) -> Value {
    json!({"customer": true, "name": name, "address": {"city": "Köln"}})
}

fn article() -> Value {
    json!({"name": "Beratung", "unit": "Std.", "unit_price": "120.00", "tax_rate": "19"})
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
    let (status, _) = h.call("GET", "/api/v1/company", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = h.call("GET", "/api/v1/partners", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let owner = h.owner();
    let (status, _) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(company()))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, created) = h
        .call(
            "POST",
            "/api/v1/partners",
            Some(&owner),
            Some(partner("Kunde")),
        )
        .await;
    let partner_uri = format!("/api/v1/partners/{}", created["id"].as_str().unwrap());
    let (_, created) = h
        .call("POST", "/api/v1/articles", Some(&owner), Some(article()))
        .await;
    let article_uri = format!("/api/v1/articles/{}", created["id"].as_str().unwrap());

    // The reader may read, but not write anything.
    let reader = h.token("reader", &["reader"]);
    for uri in ["/api/v1/company", "/api/v1/partners", "/api/v1/articles"] {
        let (status, _) = h.call("GET", uri, Some(&reader), None).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
    }
    for (method, uri, body) in [
        ("PUT", "/api/v1/company", company()),
        ("POST", "/api/v1/partners", partner("X")),
        ("PUT", partner_uri.as_str(), partner("X")),
        ("POST", "/api/v1/articles", article()),
        ("PUT", article_uri.as_str(), article()),
    ] {
        let (status, _) = h.call(method, uri, Some(&reader), Some(body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
    }

    // The clerk maintains partners and articles, but not the company.
    let clerk = h.token("clerk", &["clerk"]);
    let (status, _) = h
        .call("POST", "/api/v1/partners", Some(&clerk), Some(partner("Y")))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = h
        .call("POST", "/api/v1/articles", Some(&clerk), Some(article()))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = h
        .call("PUT", "/api/v1/company", Some(&clerk), Some(company()))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body["detail"].as_str().unwrap().contains("settings.manage"));
}

#[tokio::test]
async fn the_company_is_configured_versioned_and_audited() {
    let h = harness().await;
    let owner = h.owner();

    let (status, _) = h.call("GET", "/api/v1/company", Some(&owner), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h
        .call("GET", "/api/v1/company/history", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, first) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(company()))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["version"], 1);
    assert_eq!(first["valid_to"], Value::Null);
    assert_eq!(first["changed_by"], format!("user:{OWNER_ID}"));
    // Normalised: IBAN without spaces in upper case, BIC upper case, defaults applied.
    assert_eq!(first["bank_accounts"][0]["iban"], "DE89370400440532013000");
    assert_eq!(first["bank_accounts"][0]["bic"], "COBADEFFXXX");
    assert_eq!(first["currency"], "EUR");
    assert_eq!(first["fiscal_year_start_month"], 1);
    assert_eq!(first["address"]["country"], "DE");

    // Saving the same data again does not create a version.
    let (_, same) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(company()))
        .await;
    assert_eq!(same["version"], 1);

    let mut changed = company();
    changed["name"] = json!("Acme Holding GmbH");
    let (status, second) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(changed))
        .await;
    assert_eq!((status, &second["version"]), (StatusCode::OK, &json!(2)));

    let (_, history) = h
        .call("GET", "/api/v1/company/history", Some(&owner), None)
        .await;
    let history = history.as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0]["name"], "Acme Holding GmbH");
    assert_eq!(history[1]["name"], "Acme GmbH");
    assert_eq!(history[1]["valid_to"], history[0]["valid_from"]);

    // `as_of` returns the version that was valid at that time.
    let before_first = urlencode(first["valid_from"].as_str().unwrap(), -1);
    let (status, _) = h
        .call(
            "GET",
            &format!("/api/v1/company?as_of={before_first}"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let first_from = urlencode(first["valid_from"].as_str().unwrap(), 0);
    let (_, old) = h
        .call(
            "GET",
            &format!("/api/v1/company?as_of={first_from}"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(old["name"], "Acme GmbH");
    let (status, _) = h
        .call("GET", "/api/v1/company?as_of=yesterday", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let audit = h.audit().await;
    let actions: Vec<_> = audit.iter().map(|(_, action, _)| action.as_str()).collect();
    assert_eq!(actions, ["company.created", "company.updated"]);
    let rendered = serde_json::to_string(&audit).unwrap();
    assert!(
        !rendered.contains("Acme") && !rendered.contains("DE8937"),
        "no master data in the audit log"
    );
}

/// Percent-encodes an RFC 3339 timestamp from the API, optionally shifted by whole seconds (the API always uses
/// UTC, so only the `:` and `+` characters need care).
fn urlencode(timestamp: &str, shift_seconds: i64) -> String {
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};
    let parsed = OffsetDateTime::parse(timestamp, &Rfc3339).unwrap()
        + time::Duration::seconds(shift_seconds);
    parsed
        .format(&Rfc3339)
        .unwrap()
        .replace(':', "%3A")
        .replace('+', "%2B")
}

#[tokio::test]
async fn invalid_company_data_is_reported_field_by_field() {
    let h = harness().await;
    let owner = h.owner();
    let mut data = company();
    data["name"] = json!("  ");
    data["address"] = json!({"street": "x", "country": "Germany"});
    data["vat_id"] = json!("123");
    data["bank_accounts"] =
        json!([{"iban": "DE00 1234"}, {"iban": "DE89370400440532013000", "bic": "x"}]);
    data["fiscal_year_start_month"] = json!(13);
    data["currency"] = json!("euro");
    data["appearance"] = json!({"accent_color": "blue"});
    let (status, body) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(data))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields = field_errors(&body);
    for expected in [
        "name",
        "address.postal_code",
        "address.city",
        "address.country",
        "vat_id",
        "bank_accounts[0].iban",
        "bank_accounts[1].bic",
        "fiscal_year_start_month",
        "currency",
        "appearance.accent_color",
    ] {
        assert!(fields.contains(&expected), "{expected} in {fields:?}");
    }

    // An unknown legal form is a malformed request.
    let mut data = company();
    data["legal_form"] = json!("corporation");
    let (status, _) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(data))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(h.audit().await.is_empty());
}

#[tokio::test]
async fn the_tenant_name_is_visible_to_every_signed_in_user() {
    let h = harness().await;
    let (status, _) = h.call("GET", "/api/v1/tenant", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let auditor = h.token("auditor", &["auditor"]);
    let (status, body) = h.call("GET", "/api/v1/tenant", Some(&auditor), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["display_name"], Value::Null);

    let owner = h.owner();
    h.call("PUT", "/api/v1/company", Some(&owner), Some(company()))
        .await;
    let (_, body) = h.call("GET", "/api/v1/tenant", Some(&auditor), None).await;
    assert_eq!(body, json!({"display_name": "Acme GmbH", "logo_url": null}));
}

#[tokio::test]
async fn partners_are_created_searched_versioned_and_archived() {
    let h = harness().await;
    let clerk = h.token("clerk", &["clerk"]);

    let (status, kunde) = h
        .call(
            "POST",
            "/api/v1/partners",
            Some(&clerk),
            Some(json!({
                "customer": true, "name": " Müller Kunde GmbH ", "number": "K-1",
                "vat_id": "DE123456789", "address": {"city": "Köln"},
                "e_invoice_profile": "xrechnung", "payment_terms_days": 14,
                "contacts": [{"name": "Eva Einkauf", "email": "eva@mueller.example"}],
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(kunde["name"], "Müller Kunde GmbH");
    assert_eq!(kunde["version"], 1);
    assert_eq!(kunde["archived"], false);
    assert_eq!(kunde["supplier"], false);
    let kunde_id = kunde["id"].as_str().unwrap().to_owned();

    let (status, lieferant) = h
        .call(
            "POST",
            "/api/v1/partners",
            Some(&clerk),
            Some(json!({"supplier": true, "name": "Bürobedarf AG", "address": {"city": "Berlin"}})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let lieferant_id = lieferant["id"].as_str().unwrap().to_owned();

    // List: ordered by name, searchable, filterable by kind.
    let (_, list) = h.call("GET", "/api/v1/partners", Some(&clerk), None).await;
    assert_eq!(list["total"], 2);
    assert_eq!(list["items"][0]["name"], "Bürobedarf AG");
    for (query, expected) in [
        ("search=m%C3%9CLLER", vec![kunde_id.as_str()]),
        ("search=eva", vec![kunde_id.as_str()]),
        ("search=de1234", vec![kunde_id.as_str()]),
        ("search=berlin", vec![lieferant_id.as_str()]),
        ("kind=supplier", vec![lieferant_id.as_str()]),
        ("kind=customer", vec![kunde_id.as_str()]),
        ("search=nothing", vec![]),
        ("search=%25", vec![]),
    ] {
        let (status, list) = h
            .call(
                "GET",
                &format!("/api/v1/partners?{query}"),
                Some(&clerk),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{query}");
        let ids: Vec<_> = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, expected, "{query}");
    }
    let (status, _) = h
        .call("GET", "/api/v1/partners?kind=other", Some(&clerk), None)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, page) = h
        .call(
            "GET",
            "/api/v1/partners?per_page=1&page=2",
            Some(&clerk),
            None,
        )
        .await;
    assert_eq!(
        (
            page["total"].clone(),
            page["items"].as_array().unwrap().len()
        ),
        (json!(2), 1)
    );

    // Update creates version 2; an identical update does not.
    let uri = format!("/api/v1/partners/{kunde_id}");
    let mut changed = partner("Müller Kunde GmbH");
    changed["number"] = json!("K-1");
    changed["payment_terms_days"] = json!(30);
    let (status, updated) = h
        .call("PUT", &uri, Some(&clerk), Some(changed.clone()))
        .await;
    assert_eq!((status, &updated["version"]), (StatusCode::OK, &json!(2)));
    let (_, same) = h
        .call("PUT", &uri, Some(&clerk), Some(changed.clone()))
        .await;
    assert_eq!(same["version"], 2);

    // Archive: hidden from the list unless requested, still readable, restorable.
    changed["archived"] = json!(true);
    let (_, archived) = h
        .call("PUT", &uri, Some(&clerk), Some(changed.clone()))
        .await;
    assert_eq!(archived["version"], 3);
    assert_eq!(archived["archived"], true);
    let (_, list) = h.call("GET", "/api/v1/partners", Some(&clerk), None).await;
    assert_eq!(list["total"], 1);
    let (_, list) = h
        .call(
            "GET",
            "/api/v1/partners?include_archived=true",
            Some(&clerk),
            None,
        )
        .await;
    assert_eq!(list["total"], 2);
    let (status, _) = h.call("GET", &uri, Some(&clerk), None).await;
    assert_eq!(status, StatusCode::OK);
    changed["archived"] = json!(false);
    h.call("PUT", &uri, Some(&clerk), Some(changed)).await;

    let (_, history) = h
        .call("GET", &format!("{uri}/history"), Some(&clerk), None)
        .await;
    let versions: Vec<_> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|version| version["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [4, 3, 2, 1]);
    assert_eq!(history[3]["payment_terms_days"], 14);

    // The first version stays readable as it was.
    let first_from = urlencode(history[3]["valid_from"].as_str().unwrap(), 0);
    let (_, old) = h
        .call(
            "GET",
            &format!("{uri}?as_of={first_from}"),
            Some(&clerk),
            None,
        )
        .await;
    assert_eq!(
        (old["version"].clone(), old["payment_terms_days"].clone()),
        (json!(1), json!(14))
    );

    let audit = h.audit().await;
    let actions: Vec<_> = audit.iter().map(|(_, action, _)| action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "partner.created",
            "partner.created",
            "partner.updated",
            "partner.archived",
            "partner.restored"
        ]
    );
    let rendered = serde_json::to_string(&audit).unwrap();
    assert!(
        !rendered.contains("Müller") && !rendered.contains("eva@"),
        "no personal data in the audit log"
    );
}

#[tokio::test]
async fn invalid_partners_and_unknown_ids_are_rejected() {
    let h = harness().await;
    let clerk = h.token("clerk", &["clerk"]);

    let (status, body) = h
        .call(
            "POST",
            "/api/v1/partners",
            Some(&clerk),
            Some(json!({
                "name": "", "email": "nope", "vat_id": "XX1", "payment_terms_days": 400,
                "contacts": [{"name": "A", "email": "b"}],
            })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields = field_errors(&body);
    for expected in [
        "customer",
        "name",
        "email",
        "vat_id",
        "payment_terms_days",
        "contacts[0].email",
    ] {
        assert!(fields.contains(&expected), "{expected} in {fields:?}");
    }

    let unknown = "00000000-0000-4000-8000-000000000042";
    for uri in [
        format!("/api/v1/partners/{unknown}"),
        format!("/api/v1/partners/{unknown}/history"),
        "/api/v1/partners/not-a-uuid".to_owned(),
        format!("/api/v1/articles/{unknown}"),
        format!("/api/v1/articles/{unknown}/history"),
    ] {
        let (status, _) = h.call("GET", &uri, Some(&clerk), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
    let (status, _) = h
        .call(
            "PUT",
            &format!("/api/v1/partners/{unknown}"),
            Some(&clerk),
            Some(partner("Ghost")),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h
        .call(
            "PUT",
            &format!("/api/v1/articles/{unknown}"),
            Some(&clerk),
            Some(article()),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(h.audit().await.is_empty());
}

#[tokio::test]
async fn articles_are_created_searched_and_versioned() {
    let h = harness().await;
    let clerk = h.token("clerk", &["clerk"]);

    let (status, beratung) = h
        .call(
            "POST",
            "/api/v1/articles",
            Some(&clerk),
            Some(json!({
                "name": "Beratung", "sku": "A-1", "unit": "Std.", "unit_price": "120.00",
                "tax_rate": "19", "revenue_account": "8400",
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(beratung["unit_price"], "120.00");
    let id = beratung["id"].as_str().unwrap();
    h.call(
        "POST",
        "/api/v1/articles",
        Some(&clerk),
        Some(json!({"name": "Buch", "unit": "Stk.", "unit_price": "19.80", "tax_rate": "7"})),
    )
    .await;

    let (_, list) = h.call("GET", "/api/v1/articles", Some(&clerk), None).await;
    assert_eq!(list["total"], 2);
    assert_eq!(list["items"][0]["name"], "Beratung");
    let (_, list) = h
        .call("GET", "/api/v1/articles?search=a-1", Some(&clerk), None)
        .await;
    assert_eq!(list["total"], 1);

    let uri = format!("/api/v1/articles/{id}");
    let mut changed = article();
    changed["sku"] = json!("A-1");
    changed["revenue_account"] = json!("8400");
    changed["unit_price"] = json!("130.00");
    let (status, updated) = h.call("PUT", &uri, Some(&clerk), Some(changed)).await;
    assert_eq!((status, &updated["version"]), (StatusCode::OK, &json!(2)));
    let (_, history) = h
        .call("GET", &format!("{uri}/history"), Some(&clerk), None)
        .await;
    assert_eq!(history[0]["unit_price"], "130.00");
    assert_eq!(history[1]["unit_price"], "120.00");

    // Amounts must be exact decimal strings.
    for (field, value) in [
        ("unit_price", json!("12,5")),
        ("unit_price", json!("1.23456")),
        ("tax_rate", json!("101")),
        ("tax_rate", json!("-1")),
    ] {
        let mut invalid = article();
        invalid[field] = value;
        let (status, body) = h
            .call("POST", "/api/v1/articles", Some(&clerk), Some(invalid))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{field}");
        assert_eq!(field_errors(&body), [field]);
    }
    let mut float = article();
    float["unit_price"] = json!(12.5);
    let (status, _) = h
        .call("POST", "/api/v1/articles", Some(&clerk), Some(float))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
