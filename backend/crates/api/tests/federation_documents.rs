//! The delivery of documents (E05-08) between instances over real HTTP on the loopback interface: an invoice with
//! PDF and XML arrives as a draft, the recipient reports back, attachments are checked against their checksums and
//! served only to the addressee. Needs Docker (one PostgreSQL per instance and one RustFS, started with
//! Testcontainers).

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    middleware::{self, Next},
    response::IntoResponse,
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
    federation::{DeliveryError, DeliveryPolicy, Federation},
    storage::DataStore,
};
use fedifinance_common::config::{AuthConfig, FederationConfig, HttpConfig, Secret, StorageConfig};
use fedifinance_federation::Domain;
use fedifinance_infra::{
    jobs::{JobQueue, RetryPolicy, Worker},
    masterdata::{COMPANY_ID, EntityType, MasterData, Snapshot},
    testing::{TestDb, TestS3},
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
/// Retries of a delivery in these tests (without delay) before it is given up.
const RETRIES: i32 = 3;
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

/// RustFS with the bucket `fedifinance`, shared by the instances of a test (the keys of their documents are unique).
struct S3 {
    s3: TestS3,
}

impl S3 {
    async fn start() -> Self {
        let s3 = TestS3::start().await;
        s3.create_bucket("fedifinance").await;
        Self { s3 }
    }

    fn config(&self) -> StorageConfig {
        StorageConfig {
            endpoint: self.s3.endpoint(),
            region: "us-east-1".to_owned(),
            force_path_style: true,
            data_bucket: "fedifinance".to_owned(),
            data_access_key_id: self.s3.access_key().to_owned(),
            data_secret_access_key: Secret::new(self.s3.secret_key()),
        }
    }
}

/// One instance with a real listener and the API.
struct Instance {
    domain: String,
    federation: Arc<Federation>,
    app: Router,
    _db: TestDb,
    inbox_down: Arc<AtomicBool>,
    owner: String,
}

impl Instance {
    async fn start(name: &str, tokens: &Tokens, s3: &S3) -> Self {
        let db = TestDb::start().await;
        Self::start_on(name, tokens, s3, db).await
    }

    /// While `inbox_down` is set, the instance can be found but its inbox always fails.
    async fn start_on(name: &str, tokens: &Tokens, s3: &S3, db: TestDb) -> Self {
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
            .unwrap()
            .with_delivery_policy(DeliveryPolicy {
                retry: RetryPolicy {
                    base: Duration::ZERO,
                    max: Duration::ZERO,
                },
                max_attempts: RETRIES,
            }),
        );
        let router = app(
            AppState::new(db.pool.clone())
                .with_auth(Arc::new(tokens.verifier()))
                .with_data_store(Arc::new(DataStore::new(HttpClient::new(), &s3.config())))
                .with_federation(federation.clone()),
            &http_config(),
        );
        let inbox_down = Arc::new(AtomicBool::new(false));
        let flag = inbox_down.clone();
        let served = router.clone().layer(middleware::from_fn(
            move |request: Request<Body>, next: Next| {
                let down = flag.load(Ordering::SeqCst) && request.uri().path() == "/inbox";
                async move {
                    if down {
                        StatusCode::INTERNAL_SERVER_ERROR.into_response()
                    } else {
                        next.run(request).await
                    }
                }
            },
        ));
        tokio::spawn(async move { axum::serve(listener, served).await });
        Self {
            domain,
            federation,
            app: router,
            _db: db,
            inbox_down,
            owner: tokens.token(&["owner"]),
        }
    }

    fn actor_url(&self) -> String {
        format!("http://{}/actor", self.domain)
    }

    /// Runs what is due in the delivery queue, as the worker of the server does; returns the number of attempts.
    async fn run_deliveries(&self) -> usize {
        let worker = Worker::new(
            JobQueue::new(self._db.pool.clone()),
            Duration::from_millis(10),
        );
        let worker = self.federation.register_delivery(worker);
        let mut attempts = 0;
        while worker.run_once().await.unwrap() {
            attempts += 1;
        }
        attempts
    }

    /// The monitoring page of the delivery queue.
    async fn deliveries(&self, query: &str) -> Value {
        let (status, page) = self
            .api(
                "GET",
                &format!("/api/v1/federation/deliveries{query}"),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page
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

    /// A download as `self` gets it: status, headers and the raw body.
    async fn download(&self, uri: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let request = Request::builder()
            .uri(uri)
            .header(
                header::AUTHORIZATION,
                format!("{} {}", "Bearer", self.owner),
            )
            .body(Body::empty())
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        (
            parts.status,
            parts.headers,
            body.collect().await.unwrap().to_bytes().to_vec(),
        )
    }

    /// Sends an invoice with a PDF and an XML to `partner`.
    async fn send(&self, partner: &Instance, number: &str) -> (StatusCode, Value) {
        self.api(
            "POST",
            "/api/v1/federation/documents",
            Some(json!({
                "partner_domain": partner.domain,
                "invoice": invoice(self, partner, number),
                "attachments": [
                    {"role": "pdf", "media_type": "application/pdf", "name": format!("{number}.pdf"),
                     "content_base64": STANDARD.encode(PDF)},
                    {"role": "xml", "media_type": "application/xml", "name": format!("{number}.xml"),
                     "content_base64": STANDARD.encode(XML)},
                ],
            })),
        )
        .await
    }

    /// The documents of this instance as the API lists them.
    async fn documents(&self, direction: &str) -> Vec<Value> {
        let (status, page) = self
            .api(
                "GET",
                &format!("/api/v1/federation/documents?direction={direction}"),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    async fn document(&self, id: &str) -> Value {
        let (status, document) = self
            .api("GET", &format!("/api/v1/federation/documents/{id}"), None)
            .await;
        assert_eq!(status, StatusCode::OK, "{document}");
        document
    }

    async fn report(&self, id: &str, body: Value) -> (StatusCode, Value) {
        self.api(
            "POST",
            &format!("/api/v1/federation/documents/{id}/status"),
            Some(body),
        )
        .await
    }

    /// Waits until the status of a document is `status` (reports arrive on their own request).
    async fn status_is(&self, id: &str, status: &str) -> Value {
        let mut document = Value::Null;
        for _ in 0..100 {
            document = self.document(id).await;
            if document["status"] == status {
                return document;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the status never became `{status}`: {document}");
    }

    /// `self` fetches a URL of `partner` with a signed request.
    async fn signed_get(&self, url: &str) -> Result<Vec<u8>, DeliveryError> {
        self.federation.get_signed(url, 1 << 20).await
    }

    /// Delivers a hand-made `Create` of this instance to `partner`.
    async fn deliver(&self, partner: &Instance, object: Value) -> Result<(), DeliveryError> {
        let activity = json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("http://{}/activities/hand-made-{}", self.domain, object["id"].as_str().unwrap().len()),
            "type": "Create",
            "actor": self.actor_url(),
            "object": object,
        });
        self.federation
            .deliver(
                &format!("http://{}/inbox", partner.domain),
                activity.to_string().as_bytes(),
            )
            .await
    }
}

const PDF: &[u8] = b"%PDF-1.7 the legally binding invoice";
const XML: &[u8] = b"<?xml version=\"1.0\"?><Invoice/>";

fn invoice(seller: &Instance, buyer: &Instance, number: &str) -> Value {
    json!({
        "seller": {"id": seller.actor_url(), "name": "F1 GmbH", "legalForm": "gmbh"},
        "buyer": {"id": buyer.actor_url(), "name": "F2 GmbH"},
        "invoiceNumber": number,
        "issueDate": "2026-12-15",
        "dueDate": "2026-12-29",
        "deliveryStart": "2026-11-01",
        "deliveryEnd": "2026-11-30",
        "currency": "EUR",
        "vatScheme": "regular",
        "lines": [{
            "position": 1, "description": "Beratung", "quantity": "10", "unit": "h",
            "unitPrice": "100.00", "netAmount": "1000.00", "taxCategory": "standard", "taxRate": "19",
        }],
        "taxBreakdown": [{"taxCategory": "standard", "taxRate": "19", "taxableAmount": "1000.00", "taxAmount": "190.00"}],
        "netTotal": "1000.00",
        "taxTotal": "190.00",
        "grossTotal": "1190.00",
        "amountDue": "1190.00",
    })
}

#[tokio::test]
async fn an_invoice_arrives_as_a_draft_and_the_recipient_reports_back() {
    let tokens = Tokens::new();
    let s3 = S3::start().await;
    let f1 = Instance::start("F1 GmbH", &tokens, &s3).await;
    let f2 = Instance::start("F2 GmbH", &tokens, &s3).await;
    f1.link(&f2).await;

    let (status, sent) = f1.send(&f2, "RE-2026-0042").await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    assert_eq!(sent["direction"], "outgoing");
    assert_eq!(sent["state"], "delivered");
    assert_eq!(sent["partner_domain"], f2.domain.as_str());
    assert_eq!(sent["gross_total"], "1190.00");
    assert_eq!(sent["files"].as_array().unwrap().len(), 2);
    assert_eq!(sent["files"][0]["size"], PDF.len());
    let object_id = sent["object_id"].as_str().unwrap().to_owned();
    assert!(object_id.starts_with(&format!("http://{}/invoices/", f1.domain)));

    // The recipient has a draft with both files, identical to what was sent.
    let incoming = f2.documents("incoming").await;
    assert_eq!(incoming.len(), 1);
    let draft = &incoming[0];
    assert_eq!(draft["state"], "draft");
    assert_eq!(draft["object_id"], object_id.as_str());
    assert_eq!(draft["invoice_number"], "RE-2026-0042");
    assert_eq!(draft["partner_domain"], f1.domain.as_str());
    assert!(f2.documents("outgoing").await.is_empty());
    let draft_id = draft["id"].as_str().unwrap().to_owned();
    let (status, headers, bytes) = f2
        .download(&format!("/api/v1/federation/documents/{draft_id}/files/0"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PDF);
    assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let (_, _, xml) = f2
        .download(&format!("/api/v1/federation/documents/{draft_id}/files/1"))
        .await;
    assert_eq!(xml, XML);
    assert_eq!(
        f2.download(&format!("/api/v1/federation/documents/{draft_id}/files/2"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let draft = f2.document(&draft_id).await;
    assert_eq!(draft["files"][0]["sha256"], sent["files"][0]["sha256"]);
    assert_eq!(draft["invoice"]["invoiceNumber"], "RE-2026-0042");

    // The issuer learned that the invoice arrived, and the owner of the recipient was told.
    let sent_id = sent["id"].as_str().unwrap();
    let issued = f1.status_is(sent_id, "received").await;
    assert_eq!(issued["statuses"][0]["direction"], "received");
    assert_eq!(draft["status"], "received");
    assert_eq!(draft["statuses"][0]["direction"], "sent");
    assert!(draft["statuses"][0]["delivered"].as_bool().unwrap());

    // Reports follow the rules: not `received` by hand, `paid` needs its date, and only the recipient reports.
    let (status, _) = f2.report(&draft_id, json!({"status": "received"})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = f2.report(&draft_id, json!({"status": "paid"})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = f2.report(&draft_id, json!({"status": "under_query"})).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a query needs a reason"
    );
    let (status, _) = f1.report(sent_id, json!({"status": "accepted"})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, reported) = f2
        .report(
            &draft_id,
            json!({"status": "under_query", "reason": "Which order?"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reported}");
    assert_eq!(reported["status"], "under_query");
    let issued = f1.status_is(sent_id, "under_query").await;
    assert_eq!(issued["status_reason"], "Which order?");

    let (status, reported) = f2
        .report(
            &draft_id,
            json!({"status": "paid", "payment_date": "2026-12-20", "paid_amount": "1190.00",
                   "payment_reference": "RE-2026-0042"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reported}");
    let issued = f1.status_is(sent_id, "paid").await;
    assert_eq!(issued["statuses"].as_array().unwrap().len(), 3);

    // A paid invoice is final.
    let (status, _) = f2.report(&draft_id, json!({"status": "accepted"})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(f1.documents("outgoing").await[0]["status"], "paid");
}

#[tokio::test]
async fn only_the_addressee_gets_the_invoice_and_its_attachments() {
    let tokens = Tokens::new();
    let s3 = S3::start().await;
    let f1 = Instance::start("F1 GmbH", &tokens, &s3).await;
    let f2 = Instance::start("F2 GmbH", &tokens, &s3).await;
    let f3 = Instance::start("F3 GmbH", &tokens, &s3).await;
    f1.link(&f2).await;
    f1.link(&f3).await;
    let (_, sent) = f1.send(&f2, "RE-1").await;
    let object_id = sent["object_id"].as_str().unwrap();
    let attachment = format!("{object_id}/attachments/0");

    // The addressee gets both.
    assert_eq!(f2.signed_get(&attachment).await.unwrap(), PDF);
    let object: Value = serde_json::from_slice(&f2.signed_get(object_id).await.unwrap()).unwrap();
    assert_eq!(object["invoiceNumber"], "RE-1");
    // A linked partner that was not addressed does not even learn that the invoice exists.
    for url in [attachment.as_str(), object_id] {
        assert!(matches!(
            f3.signed_get(url).await,
            Err(DeliveryError::Rejected(404))
        ));
    }
    // Without a signature nothing is served.
    for url in [attachment.as_str(), object_id] {
        let path = url.strip_prefix(&format!("http://{}", f1.domain)).unwrap();
        assert_eq!(
            f1.call("GET", path, None, None).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    // The recipient does not serve what it received, not even to the issuer.
    let draft = f2.documents("incoming").await[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(matches!(
        f1.signed_get(&format!("http://{}/invoices/{draft}", f2.domain))
            .await,
        Err(DeliveryError::Rejected(404))
    ));
}

#[tokio::test]
async fn an_attachment_that_does_not_match_its_checksum_refuses_the_invoice() {
    let tokens = Tokens::new();
    let s3 = S3::start().await;
    let f1 = Instance::start("F1 GmbH", &tokens, &s3).await;
    let f2 = Instance::start("F2 GmbH", &tokens, &s3).await;
    f1.link(&f2).await;
    let (_, sent) = f1.send(&f2, "RE-1").await;

    // A second invoice that announces the stored PDF with the wrong checksum.
    let mut forged = f2
        .document(f2.documents("incoming").await[0]["id"].as_str().unwrap())
        .await["invoice"]
        .clone();
    forged["id"] = json!(format!(
        "http://{}/invoices/{}",
        f1.domain, "6b7f6a1c-3d2e-4f0a-9c55-0a1b2c3d4e5f"
    ));
    forged["invoiceNumber"] = json!("RE-FORGED");
    forged["attachment"][0]["sha256"] = json!("0".repeat(64));
    forged["attachment"][0]["url"] = json!(format!(
        "{}/attachments/0",
        sent["object_id"].as_str().unwrap()
    ));
    forged["attachment"][1]["url"] = json!(format!(
        "{}/attachments/1",
        sent["object_id"].as_str().unwrap()
    ));
    f1.deliver(&f2, forged).await.unwrap();

    let refused = f2
        .documents("incoming")
        .await
        .into_iter()
        .find(|document| document["invoice_number"] == "RE-FORGED")
        .unwrap();
    assert_eq!(refused["state"], "rejected");
    let refused = f2.document(refused["id"].as_str().unwrap()).await;
    assert!(refused["files"].as_array().unwrap().is_empty());
    assert_eq!(refused["status"], "rejected");
    assert!(
        refused["status_reason"]
            .as_str()
            .unwrap()
            .contains("checksum")
    );
    // A refused invoice cannot be reported on any more.
    let (status, _) = f2
        .report(
            refused["id"].as_str().unwrap(),
            json!({"status": "accepted"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn documents_need_a_link_and_a_valid_request() {
    let tokens = Tokens::new();
    let s3 = S3::start().await;
    let f1 = Instance::start("F1 GmbH", &tokens, &s3).await;
    let f2 = Instance::start("F2 GmbH", &tokens, &s3).await;

    // Not linked: nothing is sent, nothing is accepted.
    assert_eq!(f1.send(&f2, "RE-1").await.0, StatusCode::CONFLICT);
    let object = json!({
        "id": format!("http://{}/invoices/6b7f6a1c-3d2e-4f0a-9c55-0a1b2c3d4e5f", f1.domain),
        "type": "Invoice",
    });
    assert!(matches!(
        f1.deliver(&f2, object).await,
        Err(DeliveryError::Rejected(403))
    ));
    assert!(f2.documents("incoming").await.is_empty());

    f1.link(&f2).await;
    let attachment = json!({"role": "pdf", "media_type": "application/pdf", "content_base64": STANDARD.encode(PDF)});
    for body in [
        json!({"partner_domain": f2.domain, "invoice": invoice(&f1, &f2, "RE-1"), "attachments": []}),
        json!({"partner_domain": f2.domain, "invoice": invoice(&f1, &f2, "RE-1"),
               "attachments": [{"role": "pdf", "media_type": "application/pdf", "content_base64": "***"}]}),
        json!({"partner_domain": f2.domain, "invoice": invoice(&f1, &f2, "RE-1"),
               "attachments": [{"role": "xml", "media_type": "application/xml", "content_base64": STANDARD.encode(XML)}]}),
        json!({"partner_domain": f2.domain, "invoice": {"invoiceNumber": "RE-1"}, "attachments": [attachment]}),
    ] {
        let (status, problem) = f1
            .api("POST", "/api/v1/federation/documents", Some(body))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    }
    assert!(f1.documents("outgoing").await.is_empty());

    // A reader may look but not send; nobody without a token does anything.
    let reader = tokens.token(&["reader"]);
    assert_eq!(
        f1.call("GET", "/api/v1/federation/documents", Some(&reader), None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        f1.call(
            "POST",
            "/api/v1/federation/documents",
            Some(&reader),
            Some(json!({"partner_domain": f2.domain, "invoice": {}, "attachments": []}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        f1.call("GET", "/api/v1/federation/documents", None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        f1.api(
            "GET",
            "/api/v1/federation/documents?direction=sideways",
            None
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

/// The failure test of E05-09: the partner is down when the invoice is sent, the invoice is kept and arrives once the
/// partner is back, exactly once.
#[tokio::test]
async fn an_invoice_survives_the_outage_of_the_partner() {
    let tokens = Tokens::new();
    let s3 = S3::start().await;
    let f1 = Instance::start("F1 GmbH", &tokens, &s3).await;
    let f2 = Instance::start("F2 GmbH", &tokens, &s3).await;
    f1.link(&f2).await;
    f2.inbox_down.store(true, Ordering::SeqCst);

    let (status, sent) = f1.send(&f2, "RE-1").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert_eq!(sent["state"], "pending");
    assert!(sent["delivery_error"].is_string());
    assert!(f2.documents("incoming").await.is_empty());
    let page = f1.deliveries("").await;
    assert_eq!(page["counts"]["queued"], 1, "{page}");
    assert_eq!(page["items"][0]["purpose"], "invoice");
    assert_eq!(page["items"][0]["partner_domain"], f2.domain);
    assert_eq!(page["items"][0]["state"], "queued");

    // The partner is still down: the retry fails and the delivery stays in the queue.
    assert_eq!(f1.run_deliveries().await, 3);
    f2.inbox_down.store(false, Ordering::SeqCst);
    let page = f1.deliveries("").await;
    assert_eq!(page["counts"]["dead"], 1, "{page}");
    let id = page["items"][0]["id"].as_str().unwrap().to_owned();
    let (status, retried) = f1
        .api(
            "POST",
            &format!("/api/v1/federation/deliveries/{id}/retry"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{retried}");
    assert_eq!(retried["state"], "queued");
    assert_eq!(
        f1.document(sent["id"].as_str().unwrap()).await["state"],
        "pending"
    );

    // The partner is back: the next attempt delivers the invoice.
    assert_eq!(f1.run_deliveries().await, 1);
    let document = f1.document(sent["id"].as_str().unwrap()).await;
    assert_eq!(document["state"], "delivered", "{document}");
    let incoming = f2.documents("incoming").await;
    assert_eq!(incoming.len(), 1);
    assert_eq!(incoming[0]["state"], "draft");
    let page = f1.deliveries("").await;
    assert_eq!(page["counts"]["delivered"], 1, "{page}");
    assert_eq!(page["counts"]["dead"], 0);
    assert_eq!(f1.run_deliveries().await, 0);
}

/// A partner that stays down: after the retries the delivery is a dead letter, the invoice `failed`, and the owner
/// notified; it is no longer tried until someone asks for it.
#[tokio::test]
async fn a_delivery_that_is_given_up_is_a_dead_letter() {
    let tokens = Tokens::new();
    let s3 = S3::start().await;
    let f1 = Instance::start("F1 GmbH", &tokens, &s3).await;
    let f2 = Instance::start("F2 GmbH", &tokens, &s3).await;
    f1.link(&f2).await;
    f2.inbox_down.store(true, Ordering::SeqCst);

    let (status, sent) = f1.send(&f2, "RE-1").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert_eq!(f1.run_deliveries().await, RETRIES as usize);
    assert_eq!(f1.run_deliveries().await, 0);

    let document = f1.document(sent["id"].as_str().unwrap()).await;
    assert_eq!(document["state"], "failed", "{document}");
    assert!(document["delivery_error"].is_string());
    let dead = f1.deliveries("?state=dead").await;
    assert_eq!(dead["total"], 1, "{dead}");
    assert_eq!(dead["counts"]["dead"], 1);
    assert_eq!(dead["items"][0]["attempts"], RETRIES);
    assert!(dead["items"][0]["last_error"].is_string());
    assert_eq!(f1.deliveries("?state=queued").await["total"], 0);
    let (status, notifications) = f1.api("GET", "/api/v1/notifications", None).await;
    assert_eq!(status, StatusCode::OK, "{notifications}");
    assert!(
        notifications["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "federation.delivery_failed")
    );

    // A retry of a delivery that is not dead is refused, and the monitoring needs the permission.
    let id = dead["items"][0]["id"].as_str().unwrap().to_owned();
    f2.inbox_down.store(false, Ordering::SeqCst);
    let (status, _) = f1
        .api(
            "POST",
            &format!("/api/v1/federation/deliveries/{id}/retry"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = f1
        .api(
            "POST",
            &format!("/api/v1/federation/deliveries/{id}/retry"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = f1
        .api(
            "POST",
            "/api/v1/federation/deliveries/00000000-0000-4000-8000-000000000001/retry",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = f1
        .call("GET", "/api/v1/federation/deliveries", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(f1.run_deliveries().await, 1);
    assert_eq!(
        f1.document(sent["id"].as_str().unwrap()).await["state"],
        "delivered"
    );
}

/// An invoice that arrived but whose answer was lost is delivered again by the queue without a second draft.
#[tokio::test]
async fn a_repeated_delivery_changes_nothing_at_the_partner() {
    let tokens = Tokens::new();
    let s3 = S3::start().await;
    let f1 = Instance::start("F1 GmbH", &tokens, &s3).await;
    let f2 = Instance::start("F2 GmbH", &tokens, &s3).await;
    f1.link(&f2).await;

    let (status, sent) = f1.send(&f2, "RE-1").await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    assert_eq!(f2.documents("incoming").await.len(), 1);
    assert_eq!(f1.deliveries("").await["counts"]["queued"], 0);

    // The same invoice once more, in activities of their own (as after a lost answer and a retry of the queue): the
    // partner keeps one draft.
    let object = f1
        .federation
        .documents
        .get(sent["id"].as_str().unwrap().parse().unwrap())
        .await
        .unwrap()
        .unwrap()
        .invoice;
    for n in 1..=2 {
        let activity = json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("http://{}/activities/again-{n}", f1.domain),
            "type": "Create",
            "actor": f1.actor_url(),
            "object": object,
        });
        f1.federation
            .deliver(
                &format!("http://{}/inbox", f2.domain),
                activity.to_string().as_bytes(),
            )
            .await
            .unwrap();
    }
    assert_eq!(f2.documents("incoming").await.len(), 1);
}
