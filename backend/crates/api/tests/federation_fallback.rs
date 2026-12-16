//! The fallback for partners without FediFinance (E05-11): an invoice is sent as a download link by e-mail, the link
//! works until it expires or is replaced, the hint to FediFinance can be switched off and the share of federated
//! deliveries is reported. Needs Docker (PostgreSQL and RustFS, started with Testcontainers). The mail server is
//! replaced by a recorder.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use fedifinance_api::{
    AppState, app,
    auth::{
        Verifier,
        http::HttpClient,
        jwks::{BoxFuture, KeySource},
    },
    federation::Federation,
    mail::{MailError, Mailer, OutgoingMail},
    storage::DataStore,
};
use fedifinance_common::config::{AuthConfig, FederationConfig, HttpConfig, Secret, StorageConfig};
use fedifinance_federation::Domain;
use fedifinance_infra::{
    audit::AuditLog,
    masterdata::{COMPANY_ID, EntityType, MasterData, Snapshot},
    testing::{TestDb, TestS3},
};
use http_body_util::BodyExt;
use ring::{
    digest,
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::{Value, json};
use time::{Duration as Span, OffsetDateTime};
use tower::ServiceExt;

const ISSUER: &str = "https://id.example.com/auth/v1";
/// A test value for the key that encrypts the private signing keys (not a secret).
const KEK: &str = "0f0e0d0c0b0a09080706050403020100fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0";
const OWNER_ID: &str = "00000000-0000-4000-8000-00000000000a";
const PDF: &[u8] = b"%PDF-1.7 test invoice";
const XML: &[u8] = b"<Invoice/>";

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

/// Records the e-mails instead of sending them.
#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<OutgoingMail>>,
    refuse: AtomicBool,
}

impl Mailer for Recorder {
    fn send<'a>(&'a self, mail: &'a OutgoingMail) -> BoxFuture<'a, Result<(), MailError>> {
        Box::pin(async move {
            if self.refuse.load(Ordering::SeqCst) {
                return Err(MailError::Send("554 mailbox unavailable".to_owned()));
            }
            self.sent.lock().unwrap().push(mail.clone());
            Ok(())
        })
    }
}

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

struct Instance {
    app: Router,
    federation: Arc<Federation>,
    mailer: Arc<Recorder>,
    tokens: Tokens,
    _db: TestDb,
    _s3: TestS3,
}

impl Instance {
    async fn start(with_company: bool, with_mailer: bool) -> Self {
        let db = TestDb::start().await;
        if with_company {
            MasterData::new(db.pool.clone())
                .save(
                    EntityType::Company,
                    COMPANY_ID,
                    &Snapshot {
                        title: "F1 GmbH".to_owned(),
                        search: "f1 gmbh".to_owned(),
                        archived: false,
                        data: json!({
                            "name": "F1 GmbH",
                            "legal_form": "gmbh",
                            "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München", "country": "DE"},
                            "email": "info@f1.com",
                        }),
                    },
                    "test",
                    true,
                )
                .await
                .unwrap();
        }
        let s3 = TestS3::start().await;
        s3.create_bucket("fedifinance").await;
        let storage = StorageConfig {
            endpoint: s3.endpoint(),
            region: "us-east-1".to_owned(),
            force_path_style: true,
            data_bucket: "fedifinance".to_owned(),
            data_access_key_id: s3.access_key().to_owned(),
            data_secret_access_key: Secret::new(s3.secret_key()),
        };
        let mailer = Arc::new(Recorder::default());
        let mut federation = Federation::new(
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
        if with_mailer {
            federation = federation.with_mailer(mailer.clone());
        }
        let federation = Arc::new(federation);
        let tokens = Tokens::new();
        let app = app(
            AppState::new(db.pool.clone())
                .with_auth(Arc::new(tokens.verifier()))
                .with_data_store(Arc::new(DataStore::new(HttpClient::new(), &storage)))
                .with_federation(federation.clone()),
            &HttpConfig {
                bind_addr: "127.0.0.1:0".parse().unwrap(),
                cors_allowed_origins: Vec::new(),
                max_body_bytes: 65536,
                request_timeout: Duration::from_secs(10),
            },
        );
        Self {
            app,
            federation,
            mailer,
            tokens,
            _db: db,
            _s3: s3,
        }
    }

    async fn raw(
        &self,
        method: &str,
        uri: &str,
        role: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(role) = role {
            request = request.header(
                header::AUTHORIZATION,
                format!("{} {}", "Bearer", self.tokens.token(&[role])),
            );
        }
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, bytes.to_vec())
    }

    async fn call(
        &self,
        method: &str,
        uri: &str,
        role: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let (status, _, bytes) = self.raw(method, uri, role, body).await;
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// As the owner.
    async fn api(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call(method, uri, Some("owner"), body).await
    }

    async fn send(&self, extra: Value) -> (StatusCode, Value) {
        self.send_as("owner", extra).await
    }

    async fn send_as(&self, role: &str, extra: Value) -> (StatusCode, Value) {
        let mut body = json!({
            "recipient_email": "buchhaltung@example.org",
            "recipient_name": "Buyer GmbH",
            "invoice_number": "R-2026-0001",
            "issue_date": "2026-12-01",
            "currency": "EUR",
            "gross_total": "1190.00",
            "attachments": [
                {"role": "pdf", "media_type": "application/pdf", "name": "R-2026-0001.pdf",
                 "content_base64": STANDARD.encode(PDF)},
                {"role": "xml", "media_type": "application/xml", "content_base64": STANDARD.encode(XML)},
            ],
        });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        self.call(
            "POST",
            "/api/v1/federation/fallback",
            Some(role),
            Some(body),
        )
        .await
    }

    fn last_mail(&self) -> OutgoingMail {
        self.mailer.sent.lock().unwrap().last().cloned().unwrap()
    }

    fn mails(&self) -> usize {
        self.mailer.sent.lock().unwrap().len()
    }
}

/// The path of the link to file `position` in an e-mail, e.g. `/downloads/<token>/0`.
fn link_path(mail: &OutgoingMail, position: usize) -> String {
    mail.text
        .lines()
        .filter_map(|line| line.strip_prefix("https://f1.com"))
        .find(|path| path.ends_with(&format!("/{position}")))
        .unwrap_or_else(|| panic!("no link {position} in {}", mail.text))
        .to_owned()
}

#[tokio::test]
async fn an_invoice_is_sent_as_a_link_and_downloaded() {
    let f1 = Instance::start(true, true).await;
    let (status, sent) = f1.send(json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    assert_eq!(sent["state"], "sent");
    assert_eq!(sent["invite_hint"], true);
    assert_eq!(sent["files"].as_array().unwrap().len(), 2);
    assert_eq!(sent["first_downloaded_at"], Value::Null);

    let mail = f1.last_mail();
    assert_eq!(mail.to, "buchhaltung@example.org");
    assert_eq!(mail.reply_to.as_deref(), Some("info@f1.com"));
    assert_eq!(mail.from_name.as_deref(), Some("F1 GmbH"));
    assert_eq!(mail.subject, "Rechnung R-2026-0001 von F1 GmbH");
    assert!(mail.text.contains("01.12.2026"), "{}", mail.text);
    assert!(mail.text.contains("1190.00 EUR"), "{}", mail.text);
    assert!(mail.text.contains("R-2026-0001.pdf"), "{}", mail.text);
    // The files are linked, not attached; nothing is loaded from a remote server.
    assert!(!mail.text.to_lowercase().contains("<img"));

    // The recipient needs no login.
    let pdf = link_path(&mail, 0);
    let (status, headers, bytes) = f1.raw("GET", &pdf, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PDF);
    assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
    assert_eq!(headers[header::CONTENT_DISPOSITION], "attachment");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    let (status, _, bytes) = f1.raw("GET", &link_path(&mail, 1), None, None).await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, XML));

    // The sender sees that it was fetched; the token is not in the answers.
    let id = sent["id"].as_str().unwrap();
    let (_, shown) = f1
        .api("GET", &format!("/api/v1/federation/fallback/{id}"), None)
        .await;
    assert_ne!(shown["first_downloaded_at"], Value::Null, "{shown}");
    let token = pdf.split('/').nth(2).unwrap();
    assert!(!shown.to_string().contains(token));
    let (status, _, bytes) = f1
        .raw(
            "GET",
            &format!("/api/v1/federation/fallback/{id}/files/0"),
            Some("accountant"),
            None,
        )
        .await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, PDF));

    // Unknown tokens and positions look the same.
    for path in [
        "/downloads/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA/0".to_owned(),
        "/downloads/short/0".to_owned(),
        pdf.replace("/0", "/7"),
    ] {
        assert_eq!(
            f1.raw("GET", &path, None, None).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }

    let (_, listed) = f1.api("GET", "/api/v1/federation/fallback", None).await;
    assert_eq!(listed["total"], 1);
    // The e-mail address of the recipient is not written to the audit log.
    let records = AuditLog::new(f1._db.pool.clone())
        .read_after(0, 100)
        .await
        .unwrap();
    let fallback = records
        .iter()
        .filter(|record| record.action.starts_with("federation.fallback_"))
        .count();
    assert_eq!(fallback, 1, "{records:?}");
    assert!(!format!("{records:?}").contains("buchhaltung@example.org"));
}

#[tokio::test]
async fn the_hint_can_be_switched_off_per_tenant() {
    let f1 = Instance::start(true, true).await;
    let (status, settings) = f1
        .api("GET", "/api/v1/federation/fallback/settings", None)
        .await;
    assert_eq!(
        (status, settings["invite_hint"].clone()),
        (StatusCode::OK, json!(true))
    );
    f1.send(json!({})).await;
    let with = f1.last_mail().text;
    assert!(
        with.contains("Rechnungen direkt empfangen mit FediFinance"),
        "{with}"
    );

    // Only who may change settings.
    let off = json!({"invite_hint": false});
    let (status, _) = f1
        .call(
            "PUT",
            "/api/v1/federation/fallback/settings",
            Some("accountant"),
            Some(off.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, settings) = f1
        .api("PUT", "/api/v1/federation/fallback/settings", Some(off))
        .await;
    assert_eq!(
        (status, settings["invite_hint"].clone()),
        (StatusCode::OK, json!(false))
    );

    let (status, sent) = f1.send(json!({"language": "en"})).await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    assert_eq!(sent["invite_hint"], false);
    let without = f1.last_mail();
    assert!(!without.text.contains("FediFinance"), "{}", without.text);
    assert!(
        without.text.contains("download the files"),
        "{}",
        without.text
    );
    assert_eq!(without.subject, "Invoice R-2026-0001 from F1 GmbH");

    // A resend follows the current setting, and switching it on again brings the hint back.
    f1.api(
        "PUT",
        "/api/v1/federation/fallback/settings",
        Some(json!({"invite_hint": true})),
    )
    .await;
    let id = sent["id"].as_str().unwrap();
    let (status, resent) = f1
        .api(
            "POST",
            &format!("/api/v1/federation/fallback/{id}/resend"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{resent}");
    assert!(
        f1.last_mail()
            .text
            .contains("Receive invoices directly with FediFinance")
    );
}

#[tokio::test]
async fn a_resent_link_replaces_the_former_one_and_expired_links_stop_working() {
    let f1 = Instance::start(true, true).await;
    let (_, sent) = f1.send(json!({"valid_days": 7})).await;
    let id = sent["id"].as_str().unwrap().to_owned();
    let first = link_path(&f1.last_mail(), 0);
    assert_eq!(f1.raw("GET", &first, None, None).await.0, StatusCode::OK);

    let (status, _) = f1
        .api(
            "POST",
            &format!("/api/v1/federation/fallback/{id}/resend"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let second = link_path(&f1.last_mail(), 0);
    assert_ne!(first, second);
    assert_eq!(f1.mails(), 2);
    assert_eq!(
        f1.raw("GET", &first, None, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(f1.raw("GET", &second, None, None).await.0, StatusCode::OK);

    // The term ends.
    let token = second.split('/').nth(2).unwrap();
    let hash: String = digest::digest(&digest::SHA256, token.as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let past = OffsetDateTime::now_utc() - Span::hours(1);
    let uuid = id.parse().unwrap();
    assert!(
        f1.federation
            .fallback
            .renew_token(uuid, &hash, past, true)
            .await
            .unwrap()
    );
    f1.federation.fallback.set_sent(uuid, None).await.unwrap();
    assert_eq!(
        f1.raw("GET", &second, None, None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_refused_email_is_stored_and_can_be_sent_again() {
    let f1 = Instance::start(true, true).await;
    f1.mailer.refuse.store(true, Ordering::SeqCst);
    let (status, problem) = f1.send(json!({})).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{problem}");
    assert_eq!(f1.mails(), 0);
    let (_, listed) = f1.api("GET", "/api/v1/federation/fallback", None).await;
    let item = &listed["items"][0];
    assert_eq!(item["state"], "failed");
    assert!(
        item["send_error"].as_str().unwrap().contains("554"),
        "{item}"
    );

    f1.mailer.refuse.store(false, Ordering::SeqCst);
    let id = item["id"].as_str().unwrap();
    let (status, resent) = f1
        .api(
            "POST",
            &format!("/api/v1/federation/fallback/{id}/resend"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{resent}");
    assert_eq!(
        (resent["state"].as_str(), resent["send_error"].clone()),
        (Some("sent"), Value::Null)
    );
    assert_eq!(f1.mails(), 1);
}

#[tokio::test]
async fn the_share_of_federated_deliveries_is_reported() {
    let f1 = Instance::start(true, true).await;
    let (status, share) = f1
        .api("GET", "/api/v1/federation/delivery-share", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{share}");
    assert_eq!(share["total"], 0);
    assert_eq!(share["federated_share"], Value::Null);

    f1.send(json!({})).await;
    f1.send(json!({"invoice_number": "R-2"})).await;
    f1.mailer.refuse.store(true, Ordering::SeqCst);
    f1.send(json!({"invoice_number": "R-3"})).await;
    let (_, share) = f1
        .api("GET", "/api/v1/federation/delivery-share", None)
        .await;
    // Only e-mails the server accepted count.
    assert_eq!(
        (
            share["federated"].clone(),
            share["fallback"].clone(),
            share["total"].clone()
        ),
        (json!(0), json!(2), json!(2))
    );
    assert_eq!(share["federated_share"], json!(0.0));

    let (_, share) = f1
        .api(
            "GET",
            "/api/v1/federation/delivery-share?since=2999-01-01T00:00:00Z",
            None,
        )
        .await;
    assert_eq!(share["total"], 0);
    let (status, _) = f1
        .api(
            "GET",
            "/api/v1/federation/delivery-share?since=yesterday",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn requests_are_checked() {
    let f1 = Instance::start(true, true).await;
    // Without login, and without the permission to release documents.
    let (status, _) = f1
        .call("GET", "/api/v1/federation/fallback", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = f1.send_as("reader", json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = f1
        .call("GET", "/api/v1/federation/fallback", Some("reader"), None)
        .await;
    assert_eq!(status, StatusCode::OK);

    for extra in [
        json!({"recipient_email": "nonsense"}),
        json!({"recipient_email": "a@b.de\r\nBcc: x@y.de"}),
        json!({"issue_date": "2026-13-01"}),
        json!({"currency": "eur"}),
        json!({"gross_total": "12,50"}),
        json!({"language": "fr"}),
        json!({"valid_days": 0}),
        json!({"valid_days": 91}),
        json!({"attachments": []}),
        json!({"attachments": [{"role": "xml", "media_type": "application/xml", "content_base64": STANDARD.encode(XML)}]}),
        json!({"attachments": [{"role": "pdf", "media_type": "application/pdf", "content_base64": "***"}]}),
    ] {
        let (status, problem) = f1.send(extra.clone()).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{extra}: {problem}"
        );
    }
    assert_eq!(f1.mails(), 0);
    let (_, listed) = f1.api("GET", "/api/v1/federation/fallback", None).await;
    assert_eq!(listed["total"], 0);
    let (status, _) = f1
        .api(
            "GET",
            "/api/v1/federation/fallback/00000000-0000-4000-8000-000000000001",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn without_a_mail_server_or_company_nothing_is_sent() {
    let without_mail = Instance::start(true, false).await;
    let (status, problem) = without_mail.send(json!({})).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{problem}");

    let without_company = Instance::start(false, true).await;
    let (status, problem) = without_company.send(json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");
    assert_eq!(without_company.mails(), 0);
}
