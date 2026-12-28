//! Service-to-service tokens (E02-09, E22-06) and user management through Rauthy's admin API (E02-08, E22-05), tested
//! against a fake Rauthy (HTTP) and a real PostgreSQL for the audit log (Testcontainers, Docker must be running).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, Request, Response, StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use fedifinance_api::{
    AppState, app,
    auth::{
        Verifier,
        admin::RauthyAdmin,
        http::HttpClient,
        jwks::{BoxFuture, KeySource},
        service::{Outbound, ServiceAuthError, TokenEndpoint, TokenProvider},
    },
};
use fedifinance_common::config::{
    AdminApiKey, AiGatewayConfig, AuthConfig, ClientCredentials, HttpConfig, OutboundConfig,
    PdfCraftConfig, Secret,
};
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
const SERVICE_TOKEN_PREFIX: &str = "svc-token-";
const KEY_NAME: &str = "fedifinance-backend";
const SECRET: &str = "s3cret &=+/secret";

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn key_secret() -> String {
    "k".repeat(64)
}

fn api_key() -> AdminApiKey {
    AdminApiKey {
        name: KEY_NAME.to_owned(),
        secret: Secret::new(key_secret()),
    }
}

// --- fake Rauthy ---

#[derive(Clone, Debug)]
struct FakeUser {
    id: String,
    email: String,
    given_name: String,
    family_name: String,
    enabled: bool,
    roles: Vec<String>,
    expires: Option<i64>,
}

#[derive(Default)]
struct Rauthy {
    users: Vec<FakeUser>,
    token_requests: usize,
    token_lifetime: u64,
    discovery_requests: usize,
    /// The `resource` of every token request.
    token_resources: Vec<Option<String>>,
    /// Roles defined in Rauthy; unknown roles are dropped silently when a user is created or changed.
    known_roles: Vec<String>,
    /// Users per page of the list (`0`: everything at once).
    page_size: usize,
    list_requests: usize,
    mails: usize,
}

type Shared = Arc<Mutex<Rauthy>>;

fn user_json(user: &FakeUser) -> Value {
    json!({
        "id": user.id, "email": user.email, "given_name": user.given_name,
        "family_name": user.family_name, "language": "de", "roles": user.roles,
        "enabled": user.enabled, "email_verified": false, "user_expires": user.expires,
    })
}

fn authorized(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        == Some(format!("API-Key {KEY_NAME}${}", key_secret()).as_str())
}

fn unauthorized() -> Response<Body> {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "Unauthorized"})),
    )
        .into_response()
}

async fn discovery(State(state): State<Shared>) -> Json<Value> {
    state.lock().unwrap().discovery_requests += 1;
    Json(json!({
        "issuer": ISSUER,
        "token_endpoint": format!("{ISSUER}/oauth2/token"),
    }))
}

async fn token(State(state): State<Shared>, body: String) -> (StatusCode, Json<Value>) {
    let form = parse_form(&body);
    let mut rauthy = state.lock().unwrap();
    rauthy.token_requests += 1;
    rauthy.token_resources.push(form.get("resource").cloned());
    let valid = form.get("grant_type").map(String::as_str) == Some("client_credentials")
        && form.get("client_id").map(String::as_str) == Some("fedifinance-backend")
        && form.get("client_secret").map(String::as_str) == Some(SECRET);
    if !valid {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "unauthorized_client"})),
        );
    }
    (
        StatusCode::OK,
        Json(json!({
            "access_token": format!("{SERVICE_TOKEN_PREFIX}{}", rauthy.token_requests),
            "expires_in": rauthy.token_lifetime,
            "token_type": "Bearer",
        })),
    )
}

/// Parses an `application/x-www-form-urlencoded` body (percent-decoding only, no `+` handling needed here).
fn parse_form(body: &str) -> HashMap<String, String> {
    fn decode(raw: &str) -> String {
        let bytes = raw.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                out.push(u8::from_str_radix(&raw[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }
    body.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (decode(key), decode(value)))
        .collect()
}

/// Rauthy's simple list: no roles, no flags; split into pages with a continuation token if configured.
async fn list_users(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response<Body> {
    if !authorized(&headers) {
        return unauthorized();
    }
    let mut rauthy = state.lock().unwrap();
    rauthy.list_requests += 1;
    let offset: usize = query
        .get("continuation_token")
        .and_then(|token| token.strip_prefix("at-"))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let page = if rauthy.page_size == 0 {
        usize::MAX
    } else {
        rauthy.page_size
    };
    let items: Vec<Value> = rauthy
        .users
        .iter()
        .skip(offset)
        .take(page)
        .map(|user| {
            json!({"id": user.id, "email": user.email, "given_name": user.given_name,
            "family_name": user.family_name})
        })
        .collect();
    let more = rauthy.users.len() > offset.saturating_add(page);
    let mut response = (
        if more {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        },
        Json(Value::Array(items)),
    )
        .into_response();
    if more {
        response.headers_mut().insert(
            "x-continuation-token",
            HeaderValue::from_str(&format!("at-{}", offset + page)).unwrap(),
        );
    }
    response
}

async fn create_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response<Body> {
    if !authorized(&headers) {
        return unauthorized();
    }
    let mut rauthy = state.lock().unwrap();
    if body.get("language").is_none() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "BadRequest", "message": "missing field `language`"})),
        )
            .into_response();
    }
    let email = body["email"].as_str().unwrap().to_owned();
    if rauthy.users.iter().any(|user| user.email == email) {
        return (
            StatusCode::NOT_ACCEPTABLE,
            Json(json!({"error": "NotAccepted", "message": "UNIQUE constraint on: 'email'"})),
        )
            .into_response();
    }
    let roles = body["roles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|role| rauthy.known_roles.iter().any(|known| known == role))
        .map(str::to_owned)
        .collect();
    let user = FakeUser {
        id: format!("00000000-0000-4000-8000-{:012}", rauthy.users.len() + 100),
        email,
        given_name: body["given_name"].as_str().unwrap_or_default().to_owned(),
        family_name: body["family_name"].as_str().unwrap_or_default().to_owned(),
        enabled: true,
        roles,
        expires: body["user_expires"].as_i64(),
    };
    rauthy.mails += 1;
    rauthy.users.push(user.clone());
    (StatusCode::OK, Json(user_json(&user))).into_response()
}

async fn get_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response<Body> {
    if !authorized(&headers) {
        return unauthorized();
    }
    let rauthy = state.lock().unwrap();
    match rauthy.users.iter().find(|user| user.id == id) {
        Some(user) => Json(user_json(user)).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "NotFound"}))).into_response(),
    }
}

async fn patch_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response<Body> {
    if !authorized(&headers) {
        return unauthorized();
    }
    let mut rauthy = state.lock().unwrap();
    let known = rauthy.known_roles.clone();
    let Some(user) = rauthy.users.iter_mut().find(|user| user.id == id) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "NotFound"}))).into_response();
    };
    for change in body["put"].as_array().unwrap() {
        match change["key"].as_str().unwrap() {
            "enabled" => user.enabled = change["value"].as_bool().unwrap(),
            "roles" => {
                user.roles = change["value"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|role| known.iter().any(|k| k == role))
                    .map(str::to_owned)
                    .collect();
            }
            other => panic!("unexpected attribute {other}"),
        }
    }
    Json(user_json(user)).into_response()
}

fn fake_rauthy(token_lifetime: u64) -> (String, Shared) {
    let owner = FakeUser {
        id: OWNER_ID.to_owned(),
        email: "olivia@example.com".into(),
        given_name: "Olivia".into(),
        family_name: "Owner".into(),
        enabled: true,
        roles: vec!["owner".into(), "rauthy_admin".into()],
        expires: None,
    };
    let known_roles = [
        "owner",
        "accountant",
        "clerk",
        "reader",
        "tax-advisor",
        "auditor",
        "ai-service",
        "rauthy_admin",
    ];
    let state: Shared = Arc::new(Mutex::new(Rauthy {
        users: vec![owner],
        token_lifetime,
        known_roles: known_roles.iter().map(|role| (*role).to_owned()).collect(),
        ..Rauthy::default()
    }));
    let v1 = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/oauth2/token", post(token))
        .route("/users", get(list_users).post(create_user))
        .route("/users/{id}", get(get_user).patch(patch_user));
    let router = Router::new().nest("/auth/v1", v1).with_state(state.clone());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await });
    (base, state)
}

fn credentials(secret: &str) -> ClientCredentials {
    ClientCredentials {
        client_id: "fedifinance-backend".to_owned(),
        client_secret: Secret::new(secret),
    }
}

fn endpoint(base: &str) -> Arc<TokenEndpoint> {
    Arc::new(TokenEndpoint::discover(
        HttpClient::new(),
        ISSUER,
        format!("{base}/auth/v1"),
    ))
}

fn provider(base: &str, secret: &str, resource: Option<&str>) -> TokenProvider {
    TokenProvider::new(
        HttpClient::new(),
        endpoint(base),
        credentials(secret),
        resource.map(str::to_owned),
    )
}

// --- service tokens (E02-09, E22-06) ---

#[tokio::test]
async fn service_tokens_are_cached_until_shortly_before_expiry() {
    let (base, rauthy) = fake_rauthy(300);
    let tokens = provider(&base, SECRET, None);
    let first = tokens.token().await.unwrap();
    assert_eq!(first, format!("{SERVICE_TOKEN_PREFIX}1"));
    assert_eq!(tokens.token().await.unwrap(), first);
    assert_eq!(rauthy.lock().unwrap().token_requests, 1);

    tokens.invalidate().await;
    assert_eq!(
        tokens.token().await.unwrap(),
        format!("{SERVICE_TOKEN_PREFIX}2")
    );
    // The token endpoint is looked up once, not per token.
    assert_eq!(rauthy.lock().unwrap().discovery_requests, 1);
}

#[tokio::test]
async fn service_tokens_are_renewed_before_they_expire() {
    // A lifetime within the safety margin means a fresh token on every call.
    let (base, rauthy) = fake_rauthy(20);
    let tokens = provider(&base, SECRET, None);
    tokens.token().await.unwrap();
    tokens.token().await.unwrap();
    assert_eq!(rauthy.lock().unwrap().token_requests, 2);
}

#[tokio::test]
async fn service_token_errors_are_reported() {
    let (base, _) = fake_rauthy(300);
    assert!(matches!(
        provider(&base, "wrong", None).token().await,
        Err(ServiceAuthError::Rejected(401))
    ));
    assert!(matches!(
        provider("http://127.0.0.1:1", SECRET, None).token().await,
        Err(ServiceAuthError::Unreachable(_))
    ));
}

#[tokio::test]
async fn service_tokens_request_their_audience_as_resource() {
    let (base, rauthy) = fake_rauthy(300);
    provider(&base, SECRET, Some("fedifinance-ai-gateway"))
        .token()
        .await
        .unwrap();
    provider(&base, SECRET, None).token().await.unwrap();
    assert_eq!(
        rauthy.lock().unwrap().token_resources,
        [Some("fedifinance-ai-gateway".to_owned()), None]
    );
}

#[tokio::test]
async fn outbound_access_is_built_from_the_configuration() {
    let (base, rauthy) = fake_rauthy(300);
    let outbound = Outbound::new(
        &HttpClient::new(),
        endpoint(&base),
        &OutboundConfig {
            ai_gateway: Some(AiGatewayConfig {
                url: "http://ai-gateway:8000".into(),
                client: credentials(SECRET),
            }),
            pdfcraft: Some(PdfCraftConfig {
                url: "http://pdfcraft:3000".into(),
                token: Secret::new("pdf-token"),
            }),
            vies_url: None,
        },
    );
    let gateway = outbound.ai_gateway.unwrap();
    assert_eq!(gateway.base_url, "http://ai-gateway:8000");
    assert_eq!(
        gateway.authorization().await.unwrap(),
        format!("{} {SERVICE_TOKEN_PREFIX}1", "Bearer")
    );
    // Tokens for the gateway are bound to the gateway, not to the API.
    assert_eq!(
        rauthy.lock().unwrap().token_resources,
        [Some("fedifinance-ai-gateway".to_owned())]
    );
    let pdfcraft = outbound.pdfcraft.unwrap();
    assert_eq!(pdfcraft.authorization(), format!("{} pdf-token", "Bearer"));
    assert!(Outbound::default().ai_gateway.is_none());
}

// --- user management (E02-08, E22-05) ---

struct Idp {
    pair: EcdsaKeyPair,
    rng: SystemRandom,
}

impl Idp {
    fn new() -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .unwrap();
        Self { pair, rng }
    }

    fn token(&self, subject: &str, roles: &[&str]) -> String {
        let claims = json!({
            "iss": ISSUER, "aud": ["fedifinance-api"], "sub": subject, "typ": "Bearer",
            "exp": 4_000_000_000_i64, "iat": 1_700_000_000, "roles": roles,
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

    fn keys(&self) -> Arc<Keys> {
        let point = self.pair.public_key().as_ref().to_vec();
        let jwks = json!({"keys": [{
            "kid": "k1", "kty": "EC", "alg": "ES256", "use": "sig", "crv": "P-256",
            "x": b64(&point[1..33]), "y": b64(&point[33..65]),
        }]});
        Arc::new(Keys(jwks.to_string().into_bytes()))
    }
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
    idp: Idp,
    rauthy: Shared,
    db: TestDb,
}

fn auth_config(base: &str) -> AuthConfig {
    AuthConfig {
        issuer: ISSUER.to_owned(),
        audience: "fedifinance-api".to_owned(),
        jwks_url: Some(format!("{ISSUER}/oidc/certs")),
        service_url: format!("{base}/auth/v1"),
        jwks_cache: Duration::from_secs(3600),
        jwks_min_refresh: Duration::from_secs(30),
        leeway: Duration::from_secs(30),
        admin_url: format!("{base}/auth/v1"),
        admin_api_key: Some(api_key()),
        client_roles: Vec::new(),
    }
}

fn http_config() -> HttpConfig {
    HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: Vec::new(),
        max_body_bytes: 4096,
        request_timeout: Duration::from_secs(10),
    }
}

async fn harness_with(base: &str, rauthy: Shared, key: Option<AdminApiKey>) -> Harness {
    let db = TestDb::start().await;
    let idp = Idp::new();
    let config = auth_config(base);
    let verifier = Verifier::with_source(&config, idp.keys());
    let mut state = AppState::new(db.pool.clone()).with_auth(Arc::new(verifier));
    if let Some(key) = key {
        state = state.with_admin(Arc::new(RauthyAdmin::new(
            HttpClient::new(),
            config.admin_url.clone(),
            &key,
        )));
    }
    Harness {
        app: app(state, &http_config()),
        idp,
        rauthy,
        db,
    }
}

async fn harness(with_admin: bool) -> Harness {
    let (base, rauthy) = fake_rauthy(300);
    harness_with(&base, rauthy, with_admin.then(api_key)).await
}

impl Harness {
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

    fn owner(&self) -> String {
        self.idp.token(OWNER_ID, &["owner"])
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

#[tokio::test]
async fn only_owners_may_manage_users() {
    let h = harness(true).await;
    let (status, _) = h.call("GET", "/api/v1/users", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for role in ["accountant", "clerk", "reader", "tax-advisor", "auditor"] {
        let token = h.idp.token("someone", &[role]);
        let (status, body) = h.call("GET", "/api/v1/users", Some(&token), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{role}");
        assert!(body["detail"].as_str().unwrap().contains("users.manage"));
        let (status, _) = h
            .call(
                "POST",
                "/api/v1/users",
                Some(&token),
                Some(json!({"email": "x@example.com", "roles": ["clerk"]})),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{role}");
        let (status, _) = h
            .call(
                "PATCH",
                &format!("/api/v1/users/{OWNER_ID}"),
                Some(&token),
                Some(json!({"enabled": false})),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{role}");
    }
}

#[tokio::test]
async fn user_management_is_unavailable_without_an_api_key() {
    let h = harness(false).await;
    let (status, _) = h.call("GET", "/api/v1/users", Some(&h.owner()), None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn users_are_created_listed_changed_and_audited() {
    let h = harness(true).await;
    let owner = h.owner();

    let (status, user) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({
                "email": "ada@example.com", "first_name": " Ada ", "last_name": "",
                "roles": ["clerk", "clerk"], "access_expires_at": 1_900_000_000_i64
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{user}");
    assert_eq!(user["email"], "ada@example.com");
    assert_eq!(user["first_name"], "Ada");
    assert_eq!(user["roles"], json!(["clerk"]));
    assert_eq!(user["access_expires_at"], 1_900_000_000_i64);
    let id = user["id"].as_str().unwrap().to_owned();
    // Rauthy sends the invitation.
    assert_eq!(h.rauthy.lock().unwrap().mails, 1);

    let (status, body) = h
        .call("GET", "/api/v1/users?per_page=1&page=2", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (body["total"].as_u64(), body["page"].as_u64()),
        (Some(2), Some(2))
    );
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["items"][0]["email"], "olivia@example.com");
    assert_eq!(body["items"][0]["roles"], json!(["owner"]));
    let (_, body) = h
        .call("GET", "/api/v1/users?search=ADA", Some(&owner), None)
        .await;
    assert_eq!(body["total"], 1);
    assert_eq!(body["items"][0]["id"], id);
    let (_, body) = h
        .call("GET", "/api/v1/users?search=owner", Some(&owner), None)
        .await;
    assert_eq!(body["total"], 1, "the name is searched, too");

    let uri = format!("/api/v1/users/{id}");
    let (status, body) = h
        .call(
            "PATCH",
            &uri,
            Some(&owner),
            Some(json!({"roles": ["accountant", "reader"], "enabled": false})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["roles"], json!(["accountant", "reader"]));
    assert_eq!(body["enabled"], false);

    let (status, body) = h
        .call("PATCH", &uri, Some(&owner), Some(json!({"enabled": true})))
        .await;
    assert_eq!((status, &body["enabled"]), (StatusCode::OK, &json!(true)));
    let (status, body) = h.call("GET", &uri, Some(&owner), None).await;
    assert_eq!(
        (status, &body["email"]),
        (StatusCode::OK, &json!("ada@example.com"))
    );

    let audit = h.audit().await;
    let actions: Vec<_> = audit.iter().map(|(_, action, _)| action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "user.created",
            "user.roles_changed",
            "user.disabled",
            "user.enabled"
        ]
    );
    assert!(
        audit
            .iter()
            .all(|(actor, _, _)| actor == &format!("user:{OWNER_ID}"))
    );
    assert_eq!(
        audit[1].2,
        json!({"before": ["clerk"], "after": ["accountant", "reader"]})
    );
    let rendered = serde_json::to_string(&audit).unwrap();
    assert!(
        !rendered.contains("ada@example.com"),
        "no personal data in the audit log"
    );
}

#[tokio::test]
async fn foreign_roles_and_the_service_role_stay_untouched() {
    let h = harness(true).await;
    let owner = h.owner();
    let (_, user) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({"email": "ada@example.com", "roles": ["clerk"]})),
        )
        .await;
    let id = user["id"].as_str().unwrap();
    h.rauthy
        .lock()
        .unwrap()
        .users
        .iter_mut()
        .find(|u| u.id == id)
        .unwrap()
        .roles
        .extend(["rauthy_admin".to_owned(), "ai-service".to_owned()]);

    let (status, body) = h
        .call(
            "PATCH",
            &format!("/api/v1/users/{id}"),
            Some(&owner),
            Some(json!({"roles": ["reader"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["roles"], json!(["reader"]));
    let stored = h
        .rauthy
        .lock()
        .unwrap()
        .users
        .iter()
        .find(|u| u.id == id)
        .unwrap()
        .roles
        .clone();
    assert!(stored.contains(&"rauthy_admin".to_owned()));
    assert!(stored.contains(&"ai-service".to_owned()));
    assert!(stored.contains(&"reader".to_owned()) && !stored.contains(&"clerk".to_owned()));
}

#[tokio::test]
async fn long_user_lists_are_read_page_by_page() {
    let h = harness(true).await;
    let owner = h.owner();
    for name in ["ada", "bob", "cy", "dee"] {
        let (status, _) = h
            .call(
                "POST",
                "/api/v1/users",
                Some(&owner),
                Some(json!({"email": format!("{name}@example.com"), "roles": ["reader"]})),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    {
        let mut rauthy = h.rauthy.lock().unwrap();
        rauthy.page_size = 2;
        rauthy.list_requests = 0;
    }
    let (status, body) = h.call("GET", "/api/v1/users", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 5);
    let emails: Vec<_> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|user| user["email"].as_str().unwrap())
        .collect();
    assert_eq!(
        emails,
        [
            "ada@example.com",
            "bob@example.com",
            "cy@example.com",
            "dee@example.com",
            "olivia@example.com"
        ]
    );
    assert_eq!(h.rauthy.lock().unwrap().list_requests, 3);
}

#[tokio::test]
async fn invalid_requests_are_rejected() {
    let h = harness(true).await;
    let owner = h.owner();
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({"email": "nope", "roles": ["ai-service", "wizard"], "access_expires_at": -1})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<_> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["email", "access_expires_at", "roles", "roles"]);

    // Rauthy cannot expire an account before 2024-07-01.
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({"email": "a@b.de", "roles": ["reader"], "access_expires_at": 1_000_000})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "access_expires_at");

    let (status, _) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({"email": "a@b.de", "roles": []})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let uri = format!("/api/v1/users/{OWNER_ID}");
    let (status, _) = h.call("PATCH", &uri, Some(&owner), Some(json!({}))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = h
        .call("PATCH", &uri, Some(&owner), Some(json!({"roles": []})))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = h
        .call("GET", "/api/v1/users?per_page=0", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(h.audit().await.is_empty());
}

#[tokio::test]
async fn duplicates_unknown_users_and_lockouts_are_refused() {
    let h = harness(true).await;
    let owner = h.owner();
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({"email": "olivia@example.com", "roles": ["reader"]})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _) = h
        .call("GET", "/api/v1/users/does-not-exist", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h
        .call(
            "PATCH",
            "/api/v1/users/does-not-exist",
            Some(&owner),
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let own = format!("/api/v1/users/{OWNER_ID}");
    let (status, _) = h
        .call("PATCH", &own, Some(&owner), Some(json!({"enabled": false})))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = h
        .call(
            "PATCH",
            &own,
            Some(&owner),
            Some(json!({"roles": ["accountant"]})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // Keeping the owner role while adding others is fine.
    let (status, body) = h
        .call(
            "PATCH",
            &own,
            Some(&owner),
            Some(json!({"roles": ["owner", "accountant"]})),
        )
        .await;
    assert_eq!(
        (status, &body["roles"]),
        (StatusCode::OK, &json!(["owner", "accountant"]))
    );
}

#[tokio::test]
async fn roles_rauthy_does_not_know_are_a_bad_gateway() {
    let h = harness(true).await;
    h.rauthy
        .lock()
        .unwrap()
        .known_roles
        .retain(|role| role != "clerk");
    let (status, _) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&h.owner()),
            Some(json!({"email": "bob@example.com", "roles": ["clerk"]})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn a_rejected_api_key_is_a_bad_gateway() {
    let (base, rauthy) = fake_rauthy(300);
    let wrong = AdminApiKey {
        name: KEY_NAME.to_owned(),
        secret: Secret::new("x".repeat(64)),
    };
    let h = harness_with(&base, rauthy, Some(wrong)).await;
    let (status, _) = h.call("GET", "/api/v1/users", Some(&h.owner()), None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn an_unreachable_identity_provider_is_a_bad_gateway() {
    let (_, rauthy) = fake_rauthy(300);
    let h = harness_with("http://127.0.0.1:1", rauthy, Some(api_key())).await;
    let (status, _) = h.call("GET", "/api/v1/users", Some(&h.owner()), None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}
