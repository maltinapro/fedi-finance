//! Logo and signature image of the company (E04-01, E04-13) and the images of a PDFCraft backup (E04-11) against a
//! real PostgreSQL and a real S3 service (SeaweedFS, as in the dev stack), both started with Testcontainers (Docker
//! must be running).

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
    storage::DataStore,
};
use fedifinance_common::config::{AuthConfig, HttpConfig, Secret, StorageConfig};
use fedifinance_infra::testing::TestDb;
use http_body_util::BodyExt;
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::{Value, json};
use testcontainers_modules::testcontainers::{
    ContainerAsync, GenericImage, ImageExt, core::IntoContainerPort, runners::AsyncRunner,
};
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
    _db: TestDb,
}

async fn harness_with(storage: Option<&StorageConfig>) -> Harness {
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
    if let Some(storage) = storage {
        state = state.with_data_store(Arc::new(DataStore::new(HttpClient::new(), storage)));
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
        _db: db,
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

    /// Calls with a raw body and returns status, headers and the raw response body.
    async fn raw(
        &self,
        method: &str,
        uri: &str,
        token: &str,
        extra: &[(header::HeaderName, &str)],
        body: Vec<u8>,
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("{} {token}", "Bearer"));
        for (name, value) in extra {
            request = request.header(name, *value);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, bytes.to_vec())
    }
}

/// SeaweedFS in its all-in-one mode with the bucket and key of the dev stack.
struct S3 {
    config: StorageConfig,
    _container: ContainerAsync<GenericImage>,
}

async fn s3() -> S3 {
    let container = GenericImage::new("chrislusf/seaweedfs", "4.57")
        .with_exposed_port(8333.tcp())
        .with_env_var("AWS_ACCESS_KEY_ID", "fedifinance")
        .with_env_var("AWS_SECRET_ACCESS_KEY", "test-secret")
        .with_env_var("S3_BUCKET", "fedifinance")
        .with_cmd(["mini", "-dir=/data", "-ip.bind=0.0.0.0"])
        .start()
        .await
        .expect("SeaweedFS starts (is Docker running?)");
    let port = container.get_host_port_ipv4(8333).await.unwrap();
    let config = StorageConfig {
        endpoint: format!("http://127.0.0.1:{port}"),
        region: "us-east-1".to_owned(),
        force_path_style: true,
        data_bucket: "fedifinance".to_owned(),
        data_access_key_id: "fedifinance".to_owned(),
        data_secret_access_key: Secret::new("test-secret"),
    };
    // The S3 gateway and the bucket come up a few seconds after the container.
    let store = DataStore::new(HttpClient::new(), &config);
    for attempt in 0.. {
        match store.put("probe", "text/plain", b"ok".to_vec()).await {
            Ok(()) => break,
            Err(error) if attempt < 60 => {
                let _ = error;
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("SeaweedFS is not ready: {error}"),
        }
    }
    S3 {
        config,
        _container: container,
    }
}

fn png(marker: u8) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R', marker]);
    bytes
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

#[tokio::test]
async fn logo_and_signature_are_uploaded_served_and_versioned() {
    let s3 = s3().await;
    let h = harness_with(Some(&s3.config)).await;
    let owner = h.owner();
    let reader = h.token("00000000-0000-4000-8000-00000000000b", &["reader"]);
    let png_type = [(header::CONTENT_TYPE, "image/png")];

    // without a company there is nothing to attach the image to
    let (status, _, _) = h
        .raw("PUT", "/api/v1/company/logo", &owner, &png_type, png(1))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(company()))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, tenant) = h.call("GET", "/api/v1/tenant", Some(&reader), None).await;
    assert_eq!(tenant["logo_url"], Value::Null);

    // only settings.manage uploads, only PNG/JPEG, at most 1 MiB
    let (status, _, _) = h
        .raw("PUT", "/api/v1/company/logo", &reader, &png_type, png(1))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>".to_vec();
    let (status, _, _) = h
        .raw(
            "PUT",
            "/api/v1/company/logo",
            &owner,
            &[(header::CONTENT_TYPE, "image/png")],
            svg,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut huge = png(1);
    huge.resize(1024 * 1024 + 1, 0);
    let (status, _, _) = h
        .raw("PUT", "/api/v1/company/logo", &owner, &png_type, huge)
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    let (status, _, body) = h
        .raw("PUT", "/api/v1/company/logo", &owner, &png_type, png(1))
        .await;
    assert_eq!(status, StatusCode::OK);
    let uploaded: Value = serde_json::from_slice(&body).unwrap();
    let logo = &uploaded["appearance"]["logo"];
    assert_eq!(logo["media_type"], "image/png");
    assert_eq!(logo["size"], png(1).len());
    let sha = logo["sha256"].as_str().unwrap().to_owned();
    assert_eq!(sha.len(), 64);

    // every signed-in user loads the logo through the tenant endpoint, with caching
    let (_, tenant) = h.call("GET", "/api/v1/tenant", Some(&reader), None).await;
    let url = tenant["logo_url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("/api/v1/tenant/logo?v="), "{url}");
    let (status, headers, bytes) = h.raw("GET", &url, &reader, &[], Vec::new()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, png(1));
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    let etag = headers[header::ETAG].to_str().unwrap().to_owned();
    assert_eq!(etag, format!("\"{sha}\""));
    let (status, _, bytes) = h
        .raw(
            "GET",
            &url,
            &reader,
            &[(header::IF_NONE_MATCH, &etag)],
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(bytes.is_empty());

    // saving the company form keeps the logo, even if the client sends something else
    let mut form = company();
    form["name"] = json!("Acme Software GmbH");
    form["appearance"] =
        json!({"logo": {"sha256": "0".repeat(64), "media_type": "image/png", "size": 1}});
    let (status, saved) = h
        .call("PUT", "/api/v1/company", Some(&owner), Some(form))
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["appearance"]["logo"]["sha256"], sha.as_str());

    // the signature is separate: readable with masterdata.read, never through the logo endpoint
    let (status, _, _) = h
        .raw(
            "PUT",
            "/api/v1/company/signature",
            &owner,
            &[(header::CONTENT_TYPE, "image/jpeg")],
            vec![0xff, 0xd8, 0xff, 0xe0, 7],
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers, bytes) = h
        .raw("GET", "/api/v1/company/signature", &reader, &[], Vec::new())
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(bytes, vec![0xff, 0xd8, 0xff, 0xe0, 7]);
    let nobody = h.token("00000000-0000-4000-8000-00000000000c", &[]);
    let (status, _, _) = h
        .raw("GET", "/api/v1/company/signature", &nobody, &[], Vec::new())
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, _, bytes) = h.raw("GET", &url, &nobody, &[], Vec::new()).await;
    assert_eq!(bytes, png(1), "the logo stays the logo");

    // removing creates a new version; the old version keeps its reference
    let (status, _, body) = h
        .raw("DELETE", "/api/v1/company/logo", &owner, &[], Vec::new())
        .await;
    assert_eq!(status, StatusCode::OK);
    let company: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(company["appearance"]["logo"], Value::Null);
    assert_eq!(
        company["appearance"]["signature"]["media_type"],
        "image/jpeg"
    );
    let (_, tenant) = h.call("GET", "/api/v1/tenant", Some(&reader), None).await;
    assert_eq!(tenant["logo_url"], Value::Null);
    let (status, _, _) = h.raw("GET", &url, &reader, &[], Vec::new()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, history) = h
        .call("GET", "/api/v1/company/history", Some(&owner), None)
        .await;
    let versions = history.as_array().unwrap();
    assert!(
        versions
            .iter()
            .any(|v| v["appearance"]["logo"]["sha256"] == sha.as_str())
    );
}

#[tokio::test]
async fn uploads_need_the_file_storage() {
    let h = harness_with(None).await;
    let owner = h.owner();
    h.call("PUT", "/api/v1/company", Some(&owner), Some(company()))
        .await;
    let (status, _, _) = h
        .raw(
            "PUT",
            "/api/v1/company/logo",
            &owner,
            &[(header::CONTENT_TYPE, "image/png")],
            png(1),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn pdfcraft_logo_is_taken_over_with_the_company() {
    let s3 = s3().await;
    let h = harness_with(Some(&s3.config)).await;
    let owner = h.owner();
    let backup: Value =
        serde_json::from_str(include_str!("fixtures/pdfcraft-backup-v2.json")).unwrap();
    let (status, preview) = h
        .call(
            "POST",
            "/api/v1/import/pdfcraft",
            Some(&owner),
            Some(json!({"backup": backup, "dry_run": true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["not_imported"]["images"], false);

    let (_, done) = h
        .call(
            "POST",
            "/api/v1/import/pdfcraft",
            Some(&owner),
            Some(json!({"backup": backup})),
        )
        .await;
    assert_eq!(done["company"]["outcome"], "created", "{done}");
    assert_eq!(done["not_imported"]["images"], false);
    let (_, company) = h.call("GET", "/api/v1/company", Some(&owner), None).await;
    assert_eq!(
        company["appearance"]["logo"]["media_type"], "image/png",
        "{company}"
    );
    assert_eq!(company["appearance"]["signature"], Value::Null);
    let (_, tenant) = h.call("GET", "/api/v1/tenant", Some(&owner), None).await;
    let (status, _, bytes) = h
        .raw(
            "GET",
            tenant["logo_url"].as_str().unwrap(),
            &owner,
            &[],
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let embedded = backup["config"]["settings"]["logo"]["base64"]
        .as_str()
        .unwrap();
    assert_eq!(
        bytes,
        base64::engine::general_purpose::STANDARD
            .decode(embedded)
            .unwrap()
    );

    // a skipped company (already configured) leaves the images out, and says so
    let (_, again) = h
        .call(
            "POST",
            "/api/v1/import/pdfcraft",
            Some(&owner),
            Some(json!({"backup": backup, "dry_run": true})),
        )
        .await;
    assert_eq!(again["company"]["outcome"], "skipped_existing");
    assert_eq!(again["not_imported"]["images"], true);
    // overwriting without a logo in the backup keeps the current one
    let mut without = backup.clone();
    without["config"]["settings"]["logo"] = Value::Null;
    let (_, overwritten) = h
        .call(
            "POST",
            "/api/v1/import/pdfcraft",
            Some(&owner),
            Some(json!({"backup": without, "overwrite_company": true})),
        )
        .await;
    assert_eq!(
        overwritten["company"]["outcome"], "updated",
        "{overwritten}"
    );
    let (_, company) = h.call("GET", "/api/v1/company", Some(&owner), None).await;
    assert_eq!(company["appearance"]["logo"]["media_type"], "image/png");
}
