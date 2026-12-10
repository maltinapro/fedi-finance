//! CSV and PDFCraft import, partner export, VAT checks, notifications and the company's tax profile (E04-02, E04-06,
//! E04-07, E04-08, E04-11, E04-14) through the HTTP API against a real PostgreSQL (Testcontainers, Docker must be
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
        http::HttpClient,
        jwks::{BoxFuture, KeySource},
    },
    vat::Vies,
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
    harness_with(None).await
}

async fn harness_with(vies: Option<Arc<Vies>>) -> Harness {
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
    let mut state = AppState::new(db.pool.clone()).with_auth(Arc::new(verifier));
    if let Some(vies) = vies {
        state = state.with_vies(vies);
    }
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

    /// Calls with a raw text body (CSV export) and returns the response text.
    async fn text(&self, uri: &str, token: &str) -> (StatusCode, String) {
        let request = Request::builder()
            .uri(uri)
            .header(header::AUTHORIZATION, format!("{} {token}", "Bearer"))
            .body(Body::empty())
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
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
        "register_court": "Amtsgericht München",
        "register_number": "HRB 12345",
        "managing_directors": ["Ada Acme"],
    })
}

async fn import_csv(h: &Harness, token: &str, csv: &str, dry_run: bool) -> (StatusCode, Value) {
    h.call(
        "POST",
        "/api/v1/partners/import",
        Some(token),
        Some(json!({"csv": csv, "dry_run": dry_run})),
    )
    .await
}

async fn partner_total(h: &Harness, token: &str) -> u64 {
    let (_, body) = h.call("GET", "/api/v1/partners", Some(token), None).await;
    body["total"].as_u64().unwrap()
}

#[tokio::test]
async fn csv_import_previews_then_creates_and_skips_duplicates() {
    let h = harness().await;
    let owner = h.owner();
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/partners",
            Some(&owner),
            Some(
                json!({"customer": true, "name": "Alt GmbH", "vat_id": "DE136695976",
                "address": {"city": "Köln"}}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let csv = "name;type;city;vat_id;postal_code\n\
        Neu GmbH;customer;Berlin;;10115\n\
        Anders GmbH;supplier;Hamburg;DE136695976;20095\n\
        Neu GmbH;customer;Berlin;;10115\n\
        ;customer;Berlin;;\n";
    let (status, preview) = import_csv(&h, &owner, csv, true).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["created"], 1);
    assert_eq!(preview["duplicates"], 2);
    assert_eq!(preview["errors"], 1);
    assert_eq!(preview["rows"][0]["status"], "created");
    assert_eq!(preview["rows"][1]["status"], "duplicate");
    assert_eq!(preview["rows"][2]["status"], "duplicate");
    assert_eq!(preview["rows"][2]["duplicate_of_line"], 2);
    assert_eq!(preview["rows"][3]["status"], "error");
    assert_eq!(
        partner_total(&h, &owner).await,
        1,
        "a dry run writes nothing"
    );
    assert!(
        h.audit()
            .await
            .iter()
            .all(|(_, action, _)| !action.starts_with("import."))
    );

    let (_, done) = import_csv(&h, &owner, csv, false).await;
    assert_eq!(done["created"], 1);
    assert_eq!(partner_total(&h, &owner).await, 2);
    let audit = h.audit().await;
    let entry = audit
        .iter()
        .find(|(_, action, _)| action == "import.partners_csv")
        .expect("audit entry");
    assert_eq!(entry.2["created"], 1);
    assert!(
        !entry.2.to_string().contains("Neu GmbH"),
        "no personal data in the audit log"
    );

    // importing again changes nothing
    let (_, again) = import_csv(&h, &owner, csv, false).await;
    assert_eq!(again["created"], 0);
    assert_eq!(partner_total(&h, &owner).await, 2);
}

#[tokio::test]
async fn csv_import_understands_german_headers_and_rejects_unreadable_files() {
    let h = harness().await;
    let owner = h.owner();
    let csv = "Firma,Kundennummer,PLZ,Ort\n\"Müller, Schmidt & Co\",K-1,50667,Köln\n";
    let (status, report) = import_csv(&h, &owner, csv, false).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["created"], 1, "{report}");
    let (_, list) = h
        .call("GET", "/api/v1/partners?q=Schmidt", Some(&owner), None)
        .await;
    assert_eq!(list["items"][0]["name"], "Müller, Schmidt & Co");
    assert_eq!(list["items"][0]["number"], "K-1");

    for bad in ["", "city;email\nKöln;a@b.de\n", "name\n\"unclosed\n"] {
        let (status, _) = import_csv(&h, &owner, bad, false).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}");
    }
}

#[tokio::test]
async fn csv_import_and_export_need_the_right_permissions_and_round_trip() {
    let h = harness().await;
    let owner = h.owner();
    let reader = h.token("00000000-0000-4000-8000-00000000000b", &["reader"]);
    let (status, _) = import_csv(&h, &reader, "name\nX\n", false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = h.text("/api/v1/partners/export", "invalid").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (_, created) = import_csv(
        &h,
        &owner,
        "name;type;city;notes\nAcme AG;both;Bonn;=HYPERLINK(\"http://x\")\n",
        false,
    )
    .await;
    assert_eq!(created["created"], 1);
    let (status, exported) = h.text("/api/v1/partners/export", &reader).await;
    assert_eq!(status, StatusCode::OK);
    assert!(exported.starts_with('\u{feff}'));
    assert!(exported.contains("Acme AG"));
    assert!(
        !exported.contains(";=HYPERLINK"),
        "formulas are defused: {exported}"
    );

    // the export can be imported into an empty instance
    let other = harness().await;
    let other_owner = other.owner();
    let (_, copied) = import_csv(&other, &other_owner, &exported, false).await;
    assert_eq!(copied["created"], 1, "{copied}");
    let (_, list) = other
        .call("GET", "/api/v1/partners", Some(&other_owner), None)
        .await;
    let data = &list["items"][0];
    assert_eq!(data["name"], "Acme AG");
    assert_eq!(data["customer"], true);
    assert_eq!(data["supplier"], true);
    assert_eq!(data["notes"], "=HYPERLINK(\"http://x\")");
}

fn backup() -> Value {
    json!({
        "backupVersion": 2,
        "createdAt": "2026-11-01T10:00:00Z",
        "config": {"schemaVersion": 3, "settings": {
            "sender": {
                "name": "Muster Software GmbH", "address": "Musterstr. 1", "city": "12345 Musterstadt",
                "vatId": "DE136695976", "email": "info@muster.example", "legalForm": "GmbH",
                "registerCourt": "Amtsgericht Musterstadt", "registerNumber": "HRB 1",
                "managingDirectors": "Max Muster, Erika Muster"
            },
            "bank": {"name": "Musterbank", "iban": "DE89370400440532013000", "bic": "COBADEFFXXX"},
            "accentColor": "#0b57d0"
        }},
        "documents": [{"id": "d1"}, {"id": "d2"}],
        "archive": {"entries": [{"id": "a1"}]},
        "masterData": {
            "contacts": [
                {"id": "c1", "name": "Kunde Eins", "address": "Weg 2", "city": "50667 Köln",
                 "vatId": "DE136695976", "email": "k@kunde.example"},
                {"id": "c2", "name": "Kunde Zwei", "city": "80331 München"}
            ],
            "articles": [
                {"id": "a1", "description": "Beratung", "unit": "h", "price": 120, "taxRate": 19},
                {"id": "a2", "description": "Lizenz", "unit": "pcs", "price": 49.9, "taxRate": 7}
            ]
        }
    })
}

async fn import_backup(
    h: &Harness,
    token: &str,
    backup: Value,
    dry_run: bool,
    overwrite_company: bool,
) -> (StatusCode, Value) {
    h.call(
        "POST",
        "/api/v1/import/pdfcraft",
        Some(token),
        Some(json!({"backup": backup, "dry_run": dry_run, "overwrite_company": overwrite_company})),
    )
    .await
}

#[tokio::test]
async fn pdfcraft_backup_is_previewed_and_imported() {
    let h = harness().await;
    let owner = h.owner();
    let (status, preview) = import_backup(&h, &owner, backup(), true, false).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["backup_version"], 2);
    assert_eq!(preview["company"]["outcome"], "created");
    assert_eq!(preview["partners"]["created"], 2);
    assert_eq!(preview["articles"]["created"], 2);
    assert_eq!(preview["not_imported"]["documents"], 2);
    assert_eq!(preview["not_imported"]["archive_entries"], 1);
    assert_eq!(partner_total(&h, &owner).await, 0);
    let (status, _) = h.call("GET", "/api/v1/company", Some(&owner), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, done) = import_backup(&h, &owner, backup(), false, false).await;
    assert_eq!(done["company"]["outcome"], "created", "{done}");
    let (_, company) = h.call("GET", "/api/v1/company", Some(&owner), None).await;
    assert_eq!(company["name"], "Muster Software GmbH");
    assert_eq!(company["legal_form"], "gmbh");
    assert_eq!(company["address"]["postal_code"], "12345");
    assert_eq!(company["address"]["city"], "Musterstadt");
    assert_eq!(
        company["managing_directors"],
        json!(["Max Muster", "Erika Muster"])
    );
    assert_eq!(partner_total(&h, &owner).await, 2);
    let (_, articles) = h.call("GET", "/api/v1/articles", Some(&owner), None).await;
    assert_eq!(articles["total"], 2);
    assert!(
        h.audit()
            .await
            .iter()
            .any(|(_, action, _)| action == "import.pdfcraft")
    );

    // a second import keeps everything and leaves the company alone
    let (_, again) = import_backup(&h, &owner, backup(), false, false).await;
    assert_eq!(again["company"]["outcome"], "skipped_existing");
    assert_eq!(again["partners"]["created"], 0);
    assert_eq!(again["articles"]["created"], 0);
    assert_eq!(partner_total(&h, &owner).await, 2);

    let mut changed = backup();
    changed["config"]["settings"]["sender"]["name"] = json!("Neu Software GmbH");
    let (_, overwritten) = import_backup(&h, &owner, changed, false, true).await;
    assert_eq!(overwritten["company"]["outcome"], "updated");
    let (_, history) = h
        .call("GET", "/api/v1/company/history", Some(&owner), None)
        .await;
    assert_eq!(
        history
            .as_array()
            .map(Vec::len)
            .or(history["items"].as_array().map(Vec::len)),
        Some(2)
    );
}

#[tokio::test]
async fn pdfcraft_backup_edge_cases() {
    let h = harness().await;
    let owner = h.owner();

    let mut v1 = backup();
    v1["backupVersion"] = json!(1);
    v1.as_object_mut().unwrap().remove("masterData");
    let (status, report) = import_backup(&h, &owner, v1, false, false).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["partners"]["created"], 0);
    assert_eq!(report["company"]["outcome"], "created");

    let mut future = backup();
    future["backupVersion"] = json!(3);
    let (status, _) = import_backup(&h, &owner, future, false, false).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = import_backup(&h, &owner, json!({"hello": "world"}), false, false).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let h = harness().await;
    let owner = h.owner();
    let mut odd = backup();
    odd["config"]["settings"]["sender"]["legalForm"] = json!("Fantasie-Form");
    let (_, report) = import_backup(&h, &owner, odd, false, false).await;
    assert_eq!(report["company"]["outcome"], "skipped_invalid");
    assert_eq!(report["company"]["errors"][0]["field"], "legal_form");
    assert_eq!(
        report["partners"]["created"], 2,
        "partners are imported nevertheless"
    );

    // an accountant may import master data but not touch the company
    let h = harness().await;
    let accountant = h.token("00000000-0000-4000-8000-00000000000c", &["accountant"]);
    let (status, report) = import_backup(&h, &accountant, backup(), false, false).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["company"]["outcome"], "skipped_forbidden");
    assert_eq!(report["partners"]["created"], 2);

    let reader = h.token("00000000-0000-4000-8000-00000000000b", &["reader"]);
    let (status, _) = import_backup(&h, &reader, backup(), false, false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn company_tax_profile_visibility_and_features() {
    let h = harness().await;
    let owner = h.owner();
    let (status, created) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(company()))
        .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["tax"]["tax_mode"], "regular");
    assert_eq!(created["visibility"]["bank_accounts"], "private");
    assert_eq!(created["features"]["bookkeeping"], "double_entry");
    assert_eq!(created["features"]["charges_vat"], true);

    let mut small = company();
    small["tax"] = json!({"tax_mode": "small_business", "chart_of_accounts": "skr04",
        "onboarding_completed": true});
    small["visibility"] = json!({"address": "public", "vat_id": "partner"});
    let (status, updated) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(small))
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["tax"]["chart_of_accounts"], "skr04");
    assert_eq!(updated["features"]["charges_vat"], false);
    assert_eq!(updated["visibility"]["address"], "public");
    assert_eq!(updated["visibility"]["email"], "private");

    let mut invalid = company();
    invalid["tax"] = json!({"tax_mode": "small_business", "vat_period": "monthly"});
    let (status, body) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(invalid))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body["errors"].to_string().contains("vat_period"));
}

async fn spawn_vies(answer: &'static str) -> String {
    let router = Router::new().route(
        "/check-vat-number",
        axum::routing::post(move || async move {
            ([(header::CONTENT_TYPE, "application/json")], answer)
        }),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/check-vat-number", listener.local_addr().unwrap());
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await });
    url
}

async fn check_vat(h: &Harness, token: &str, body: Value) -> (StatusCode, Value) {
    h.call("POST", "/api/v1/vat-checks", Some(token), Some(body))
        .await
}

#[tokio::test]
async fn vat_checks_without_vies_are_plausibility_checks() {
    let h = harness().await;
    let owner = h.owner();
    let (status, ok) = check_vat(&h, &owner, json!({"vat_id": " de 136 695 976 "})).await;
    assert_eq!(status, StatusCode::CREATED, "{ok}");
    assert_eq!(ok["vat_id"], "DE136695976");
    assert_eq!(ok["format_valid"], true);
    assert_eq!(ok["checksum_valid"], true);
    assert_eq!(ok["outcome"], "unconfirmed");
    assert!(ok["vies_status"].is_null());

    let (_, wrong_digit) = check_vat(&h, &owner, json!({"vat_id": "DE136695977"})).await;
    assert_eq!(wrong_digit["checksum_valid"], false);
    assert_eq!(wrong_digit["outcome"], "invalid");
    let (_, malformed) = check_vat(&h, &owner, json!({"vat_id": "XX1"})).await;
    assert_eq!(malformed["format_valid"], false);
    assert_eq!(malformed["outcome"], "invalid");
    let (status, _) = check_vat(&h, &owner, json!({"vat_id": "  "})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = check_vat(
        &h,
        &owner,
        json!({"vat_id": "DE136695976", "partner_id": "00000000-0000-4000-8000-0000000000ff"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let reader = h.token("00000000-0000-4000-8000-00000000000b", &["reader"]);
    let (status, _) = check_vat(&h, &reader, json!({"vat_id": "DE136695976"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, log) = h
        .call(
            "GET",
            "/api/v1/vat-checks?vat_id=DE136695976",
            Some(&reader),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.as_array().unwrap().len(), 1);
    let (status, _) = h
        .call("GET", "/api/v1/vat-checks", Some(&reader), None)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn vies_answers_decide_the_outcome_and_invalid_numbers_notify() {
    let url = spawn_vies(r#"{"valid":false,"userError":"INVALID"}"#).await;
    let h = harness_with(Some(Arc::new(Vies::new(HttpClient::new(), url)))).await;
    let owner = h.owner();
    let (_, partner) = h
        .call(
            "POST",
            "/api/v1/partners",
            Some(&owner),
            Some(
                json!({"customer": true, "name": "Kunde", "vat_id": "DE136695976",
                "address": {"city": "Köln"}}),
            ),
        )
        .await;
    let partner_id = partner["id"].as_str().unwrap();
    let (_, result) = check_vat(
        &h,
        &owner,
        json!({"vat_id": "DE136695976", "partner_id": partner_id}),
    )
    .await;
    assert_eq!(result["vies_status"], "invalid");
    assert_eq!(result["outcome"], "invalid");

    let (_, list) = h
        .call("GET", "/api/v1/notifications", Some(&owner), None)
        .await;
    assert_eq!(list["unread"], 1);
    assert_eq!(list["items"][0]["kind"], "vat_check.invalid");
    assert_eq!(list["items"][0]["entity_id"], partner_id);

    let url = spawn_vies(r#"{"valid":true,"userError":"VALID"}"#).await;
    let h = harness_with(Some(Arc::new(Vies::new(HttpClient::new(), url)))).await;
    let owner = h.owner();
    let (_, valid) = check_vat(&h, &owner, json!({"vat_id": "DE136695976"})).await;
    assert_eq!(valid["outcome"], "valid");
    let (_, skipped) = check_vat(
        &h,
        &owner,
        json!({"vat_id": "DE136695976", "use_vies": false}),
    )
    .await;
    assert_eq!(skipped["outcome"], "unconfirmed");

    let url = spawn_vies(r#"{"valid":false,"userError":"MS_UNAVAILABLE"}"#).await;
    let h = harness_with(Some(Arc::new(Vies::new(HttpClient::new(), url)))).await;
    let (_, unavailable) = check_vat(&h, &h.owner(), json!({"vat_id": "DE136695976"})).await;
    assert_eq!(unavailable["vies_status"], "unavailable");
    assert_eq!(unavailable["outcome"], "unconfirmed");
}

#[tokio::test]
async fn notifications_are_read_per_user_and_filtered_by_role() {
    let h = harness().await;
    let owner = h.owner();
    let reader = h.token("00000000-0000-4000-8000-00000000000b", &["reader"]);
    let (status, _) = h.call("GET", "/api/v1/notifications", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let notifications = fedifinance_infra::notifications::Notifications::new(h.db.pool.clone());
    use fedifinance_infra::notifications::NewNotification;
    let everyone = notifications
        .create(&NewNotification::new("test.all", "For everyone"))
        .await
        .unwrap();
    notifications
        .create(&NewNotification::new("test.owner", "For owners").for_role("owner"))
        .await
        .unwrap();

    let (_, for_owner) = h
        .call("GET", "/api/v1/notifications", Some(&owner), None)
        .await;
    assert_eq!(for_owner["total"], 2);
    assert_eq!(for_owner["unread"], 2);
    let (_, for_reader) = h
        .call("GET", "/api/v1/notifications", Some(&reader), None)
        .await;
    assert_eq!(for_reader["total"], 1);

    let (status, _) = h
        .call(
            "POST",
            &format!("/api/v1/notifications/{everyone}/read"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, for_owner) = h
        .call("GET", "/api/v1/notifications", Some(&owner), None)
        .await;
    assert_eq!(for_owner["unread"], 1);
    let (_, for_reader) = h
        .call("GET", "/api/v1/notifications", Some(&reader), None)
        .await;
    assert_eq!(for_reader["unread"], 1, "read state is per user");

    let (status, _) = h
        .call(
            "POST",
            "/api/v1/notifications/not-a-uuid/read",
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, all) = h
        .call("POST", "/api/v1/notifications/read-all", Some(&owner), None)
        .await;
    assert_eq!(all["updated"], 1);
    let (_, for_owner) = h
        .call("GET", "/api/v1/notifications", Some(&owner), None)
        .await;
    assert_eq!(for_owner["unread"], 0);
}

/// A backup written by PDFCraft 0.34.0 itself ("Sicherung herunterladen"); see `tests/fixtures/`.
fn real_backup() -> Value {
    serde_json::from_str(include_str!("fixtures/pdfcraft-backup-v2.json")).unwrap()
}

#[tokio::test]
async fn real_pdfcraft_backup_is_imported() {
    let h = harness().await;
    let owner = h.owner();
    let (status, preview) = import_backup(&h, &owner, real_backup(), true, false).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["backup_version"], 2);
    assert_eq!(preview["company"]["outcome"], "created", "{preview}");
    assert_eq!(preview["partners"]["created"], 2, "{preview}");
    assert_eq!(preview["articles"]["created"], 2, "{preview}");
    // five drafts (credit note, offer, order, delivery note, letter), no archive entries
    assert_eq!(preview["not_imported"]["documents"], 5);
    assert_eq!(preview["not_imported"]["archive_entries"], 0);
    // the logo needs the file storage, which this harness does not configure
    assert_eq!(preview["not_imported"]["images"], true);

    let (_, done) = import_backup(&h, &owner, real_backup(), false, false).await;
    assert_eq!(done["company"]["outcome"], "created", "{done}");
    let (_, company) = h.call("GET", "/api/v1/company", Some(&owner), None).await;
    assert_eq!(company["name"], "Muster Software GmbH");
    assert_eq!(company["legal_form"], "gmbh");
    assert_eq!(company["vat_id"], "DE123456789");
    assert_eq!(company["address"]["postal_code"], "80331");
    assert_eq!(company["appearance"]["accent_color"], "#0f766e");
    assert_eq!(company["appearance"]["logo"], Value::Null);
    assert_eq!(
        company["bank_accounts"][0]["bank_name"], "Commerzbank",
        "{company}"
    );
    let (_, partners) = h
        .call(
            "GET",
            "/api/v1/partners?search=Beispiel",
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(partners["items"][0]["vat_id"], "DE987654321", "{partners}");
    assert_eq!(partners["items"][0]["buyer_reference"], "04011000-12345-67");
    let (_, articles) = h
        .call(
            "GET",
            "/api/v1/articles?search=Fachbuch",
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(articles["items"][0]["unit_price"], "39.90", "{articles}");
    assert_eq!(articles["items"][0]["tax_rate"], "7");
}
