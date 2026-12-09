//! Service-to-service tokens (E02-09) and user management through the Keycloak Admin API (E02-08), tested against
//! a fake Keycloak (HTTP) and a real PostgreSQL for the audit log (Testcontainers, Docker must be running).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, Request, Response, StatusCode, header},
    routing::{get, post, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use fedifinance_api::{
    AppState, app,
    auth::{
        Verifier,
        admin::KeycloakAdmin,
        http::HttpClient,
        jwks::{BoxFuture, KeySource},
        service::{Outbound, ServiceAuthError, TokenProvider},
    },
};
use fedifinance_common::config::{
    AiGatewayConfig, AuthConfig, ClientCredentials, HttpConfig, OutboundConfig, PdfCraftConfig,
    Secret,
};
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
const SERVICE_TOKEN_PREFIX: &str = "svc-token-";

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

// --- fake Keycloak ---

#[derive(Clone, Debug)]
struct FakeUser {
    id: String,
    username: String,
    email: String,
    enabled: bool,
    roles: Vec<String>,
    attributes: HashMap<String, Vec<String>>,
}

#[derive(Default)]
struct Keycloak {
    users: Vec<FakeUser>,
    token_requests: usize,
    token_lifetime: u64,
    /// Number of the next token the fake issues; the admin API only accepts the latest.
    valid_token: usize,
    invitations: Vec<String>,
    fail_invitations: bool,
}

type Shared = Arc<Mutex<Keycloak>>;

const REALM_ROLES: [&str; 8] = [
    "owner",
    "accountant",
    "clerk",
    "reader",
    "tax-advisor",
    "auditor",
    "ai-service",
    "default-roles-acme",
];

fn user_json(user: &FakeUser) -> Value {
    json!({
        "id": user.id, "username": user.username, "email": user.email, "enabled": user.enabled,
        "emailVerified": false, "attributes": user.attributes,
    })
}

fn authorized(keycloak: &Keycloak, headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(scheme, token)| {
            scheme == "Bearer" && token == format!("{SERVICE_TOKEN_PREFIX}{}", keycloak.valid_token)
        })
}

macro_rules! admin_guard {
    ($state:expr, $headers:expr) => {
        if !authorized(&$state.lock().unwrap(), &$headers) {
            return (StatusCode::UNAUTHORIZED, Json(json!({}))).into_response_tuple();
        }
    };
}

trait IntoTuple {
    fn into_response_tuple(self) -> (StatusCode, Json<Value>);
}
impl IntoTuple for (StatusCode, Json<Value>) {
    fn into_response_tuple(self) -> (StatusCode, Json<Value>) {
        self
    }
}

async fn token(State(state): State<Shared>, body: String) -> (StatusCode, Json<Value>) {
    let form = parse_form(&body);
    let mut keycloak = state.lock().unwrap();
    keycloak.token_requests += 1;
    let valid = form.get("grant_type").map(String::as_str) == Some("client_credentials")
        && form.get("client_id").map(String::as_str) == Some("fedifinance-backend")
        && form.get("client_secret").map(String::as_str) == Some("s3cret &=+/secret");
    if !valid {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "unauthorized_client"})),
        );
    }
    keycloak.valid_token += 1;
    (
        StatusCode::OK,
        Json(json!({
            "access_token": format!("{SERVICE_TOKEN_PREFIX}{}", keycloak.valid_token),
            "expires_in": keycloak.token_lifetime,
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

async fn list_users(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    admin_guard!(state, headers);
    let keycloak = state.lock().unwrap();
    let first: usize = query.get("first").and_then(|v| v.parse().ok()).unwrap_or(0);
    let max: usize = query.get("max").and_then(|v| v.parse().ok()).unwrap_or(100);
    let users: Vec<Value> = matching(&keycloak, &query)
        .into_iter()
        .skip(first)
        .take(max)
        .map(user_json)
        .collect();
    (StatusCode::OK, Json(Value::Array(users)))
}

fn matching<'a>(keycloak: &'a Keycloak, query: &HashMap<String, String>) -> Vec<&'a FakeUser> {
    let mut users: Vec<&FakeUser> = keycloak
        .users
        .iter()
        .filter(|user| {
            query.get("search").is_none_or(|term| {
                user.username.contains(term.as_str()) || user.email.contains(term.as_str())
            })
        })
        .collect();
    users.sort_by(|a, b| a.username.cmp(&b.username));
    users
}

async fn count_users(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    admin_guard!(state, headers);
    let keycloak = state.lock().unwrap();
    (
        StatusCode::OK,
        Json(json!(matching(&keycloak, &query).len())),
    )
}

async fn create_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response<Body> {
    use axum::response::IntoResponse;
    if !authorized(&state.lock().unwrap(), &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut keycloak = state.lock().unwrap();
    let username = body["username"].as_str().unwrap().to_owned();
    let email = body["email"].as_str().unwrap().to_owned();
    if keycloak
        .users
        .iter()
        .any(|user| user.username == username || user.email == email)
    {
        return StatusCode::CONFLICT.into_response();
    }
    let id = format!("00000000-0000-4000-8000-{:012}", keycloak.users.len() + 100);
    let attributes = body
        .get("attributes")
        .and_then(|a| serde_json::from_value(a.clone()).ok())
        .unwrap_or_default();
    keycloak.users.push(FakeUser {
        id: id.clone(),
        username,
        email,
        enabled: body["enabled"].as_bool().unwrap_or(true),
        roles: vec!["default-roles-acme".to_owned()],
        attributes,
    });
    (
        StatusCode::CREATED,
        [(
            header::LOCATION,
            format!("https://id.example.com/admin/realms/acme/users/{id}"),
        )],
    )
        .into_response()
}

async fn get_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> (StatusCode, Json<Value>) {
    admin_guard!(state, headers);
    let keycloak = state.lock().unwrap();
    match keycloak.users.iter().find(|user| user.id == id) {
        Some(user) => (StatusCode::OK, Json(user_json(user))),
        None => (StatusCode::NOT_FOUND, Json(json!({}))),
    }
}

async fn delete_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> StatusCode {
    if !authorized(&state.lock().unwrap(), &headers) {
        return StatusCode::UNAUTHORIZED;
    }
    state.lock().unwrap().users.retain(|user| user.id != id);
    StatusCode::NO_CONTENT
}

async fn update_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> StatusCode {
    if !authorized(&state.lock().unwrap(), &headers) {
        return StatusCode::UNAUTHORIZED;
    }
    let mut keycloak = state.lock().unwrap();
    match keycloak.users.iter_mut().find(|user| user.id == id) {
        Some(user) => {
            if let Some(enabled) = body["enabled"].as_bool() {
                user.enabled = enabled;
            }
            StatusCode::NO_CONTENT
        }
        None => StatusCode::NOT_FOUND,
    }
}

async fn user_roles(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> (StatusCode, Json<Value>) {
    admin_guard!(state, headers);
    let keycloak = state.lock().unwrap();
    match keycloak.users.iter().find(|user| user.id == id) {
        Some(user) => (
            StatusCode::OK,
            Json(Value::Array(
                user.roles
                    .iter()
                    .map(|name| json!({"id": format!("id-{name}"), "name": name}))
                    .collect(),
            )),
        ),
        None => (StatusCode::NOT_FOUND, Json(json!({}))),
    }
}

async fn add_roles(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Vec<Value>>,
) -> StatusCode {
    if !authorized(&state.lock().unwrap(), &headers) {
        return StatusCode::UNAUTHORIZED;
    }
    let mut keycloak = state.lock().unwrap();
    let Some(user) = keycloak.users.iter_mut().find(|user| user.id == id) else {
        return StatusCode::NOT_FOUND;
    };
    for role in body {
        user.roles.push(role["name"].as_str().unwrap().to_owned());
    }
    StatusCode::NO_CONTENT
}

async fn remove_roles(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Vec<Value>>,
) -> StatusCode {
    if !authorized(&state.lock().unwrap(), &headers) {
        return StatusCode::UNAUTHORIZED;
    }
    let mut keycloak = state.lock().unwrap();
    let Some(user) = keycloak.users.iter_mut().find(|user| user.id == id) else {
        return StatusCode::NOT_FOUND;
    };
    let names: Vec<String> = body
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .collect();
    user.roles.retain(|role| !names.contains(role));
    StatusCode::NO_CONTENT
}

async fn role(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> (StatusCode, Json<Value>) {
    admin_guard!(state, headers);
    if REALM_ROLES.contains(&name.as_str()) {
        (
            StatusCode::OK,
            Json(json!({"id": format!("id-{name}"), "name": name})),
        )
    } else {
        (StatusCode::NOT_FOUND, Json(json!({})))
    }
}

async fn invite(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(actions): Json<Vec<String>>,
) -> StatusCode {
    if !authorized(&state.lock().unwrap(), &headers) {
        return StatusCode::UNAUTHORIZED;
    }
    let mut keycloak = state.lock().unwrap();
    assert_eq!(actions, ["UPDATE_PASSWORD", "VERIFY_EMAIL"]);
    if keycloak.fail_invitations {
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    keycloak.invitations.push(id);
    StatusCode::NO_CONTENT
}

fn fake_keycloak(token_lifetime: u64) -> (String, Shared) {
    let owner = FakeUser {
        id: OWNER_ID.to_owned(),
        username: "olivia".into(),
        email: "olivia@example.com".into(),
        enabled: true,
        roles: vec!["owner".into(), "default-roles-acme".into()],
        attributes: HashMap::new(),
    };
    let state: Shared = Arc::new(Mutex::new(Keycloak {
        users: vec![owner],
        token_lifetime,
        ..Keycloak::default()
    }));
    let admin = Router::new()
        .route("/users", get(list_users).post(create_user))
        .route("/users/count", get(count_users))
        .route(
            "/users/{id}",
            get(get_user).put(update_user).delete(delete_user),
        )
        .route(
            "/users/{id}/role-mappings/realm",
            get(user_roles).post(add_roles).delete(remove_roles),
        )
        .route("/users/{id}/execute-actions-email", put(invite))
        .route("/roles/{name}", get(role));
    let router = Router::new()
        .route("/realms/acme/protocol/openid-connect/token", post(token))
        .nest("/admin/realms/acme", admin)
        .with_state(state.clone());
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

const SECRET: &str = "s3cret &=+/secret";

fn provider(base: &str, secret: &str) -> TokenProvider {
    TokenProvider::new(
        HttpClient::new(),
        format!("{base}/realms/acme/protocol/openid-connect/token"),
        credentials(secret),
    )
}

// --- service tokens (E02-09) ---

#[tokio::test]
async fn service_tokens_are_cached_until_shortly_before_expiry() {
    let (base, keycloak) = fake_keycloak(300);
    let tokens = provider(&base, SECRET);
    let first = tokens.token().await.unwrap();
    assert_eq!(first, format!("{SERVICE_TOKEN_PREFIX}1"));
    assert_eq!(tokens.token().await.unwrap(), first);
    assert_eq!(keycloak.lock().unwrap().token_requests, 1);

    tokens.invalidate().await;
    assert_eq!(
        tokens.token().await.unwrap(),
        format!("{SERVICE_TOKEN_PREFIX}2")
    );
}

#[tokio::test]
async fn service_tokens_are_renewed_before_they_expire() {
    // A lifetime within the safety margin means a fresh token on every call.
    let (base, keycloak) = fake_keycloak(20);
    let tokens = provider(&base, SECRET);
    tokens.token().await.unwrap();
    tokens.token().await.unwrap();
    assert_eq!(keycloak.lock().unwrap().token_requests, 2);
}

#[tokio::test]
async fn service_token_errors_are_reported() {
    let (base, _) = fake_keycloak(300);
    assert!(matches!(
        provider(&base, "wrong").token().await,
        Err(ServiceAuthError::Rejected(401))
    ));
    assert!(matches!(
        provider("http://127.0.0.1:1", SECRET).token().await,
        Err(ServiceAuthError::Unreachable(_))
    ));
}

#[tokio::test]
async fn outbound_access_is_built_from_the_configuration() {
    let (base, _) = fake_keycloak(300);
    let outbound = Outbound::new(
        &HttpClient::new(),
        &format!("{base}/realms/acme/protocol/openid-connect/token"),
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
    let pdfcraft = outbound.pdfcraft.unwrap();
    assert_eq!(pdfcraft.authorization(), "Bearer pdf-token");
    assert!(Outbound::default().ai_gateway.is_none());
}

// --- user management (E02-08) ---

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
    keycloak: Shared,
    db: TestDb,
}

fn auth_config(base: &str) -> AuthConfig {
    AuthConfig {
        issuer: ISSUER.to_owned(),
        audience: "fedifinance-api".to_owned(),
        jwks_url: Some(format!("{ISSUER}/protocol/openid-connect/certs")),
        service_url: ISSUER.to_owned(),
        jwks_cache: Duration::from_secs(3600),
        jwks_min_refresh: Duration::from_secs(30),
        leeway: Duration::from_secs(30),
        token_url: format!("{base}/realms/acme/protocol/openid-connect/token"),
        admin_url: Some(format!("{base}/admin/realms/acme")),
        admin_client: Some(credentials(SECRET)),
    }
}

async fn harness(with_admin: bool) -> Harness {
    let db = TestDb::start().await;
    let (base, keycloak) = fake_keycloak(300);
    let idp = Idp::new();
    let point = idp.pair.public_key().as_ref().to_vec();
    let jwks = json!({"keys": [{
        "kid": "k1", "kty": "EC", "alg": "ES256", "use": "sig", "crv": "P-256",
        "x": b64(&point[1..33]), "y": b64(&point[33..65]),
    }]});
    let config = auth_config(&base);
    let verifier = Verifier::with_source(&config, Arc::new(Keys(jwks.to_string().into_bytes())));
    let mut state = AppState::new(db.pool.clone()).with_auth(Arc::new(verifier));
    if with_admin {
        let http = HttpClient::new();
        let tokens =
            TokenProvider::new(http.clone(), config.token_url.clone(), credentials(SECRET));
        state = state.with_admin(Arc::new(KeycloakAdmin::new(
            http,
            config.admin_url.clone().unwrap(),
            tokens,
        )));
    }
    let http = HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: Vec::new(),
        max_body_bytes: 4096,
        request_timeout: Duration::from_secs(10),
    };
    Harness {
        app: app(state, &http),
        idp,
        keycloak,
        db,
    }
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
                Some(json!({"username": "x", "email": "x@example.com", "roles": ["clerk"]})),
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
async fn user_management_is_unavailable_without_an_admin_client() {
    let h = harness(false).await;
    let (status, _) = h.call("GET", "/api/v1/users", Some(&h.owner()), None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn users_are_created_listed_changed_and_audited() {
    let h = harness(true).await;
    let owner = h.owner();

    let (status, body) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({
                "username": "ada", "email": "ada@example.com", "first_name": " Ada ", "last_name": "",
                "roles": ["clerk", "clerk"], "access_expires_at": 1_900_000_000_i64
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["invitation_sent"], true);
    let user = &body["user"];
    assert_eq!(user["username"], "ada");
    assert_eq!(user["roles"], json!(["clerk"]));
    assert_eq!(user["access_expires_at"], 1_900_000_000_i64);
    let id = user["id"].as_str().unwrap().to_owned();
    assert_eq!(
        h.keycloak.lock().unwrap().invitations,
        std::slice::from_ref(&id)
    );

    let (status, body) = h
        .call("GET", "/api/v1/users?per_page=1&page=2", Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (body["total"].as_u64(), body["page"].as_u64()),
        (Some(2), Some(2))
    );
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["items"][0]["username"], "olivia");
    let (_, body) = h
        .call("GET", "/api/v1/users?search=ada", Some(&owner), None)
        .await;
    assert_eq!(body["total"], 1);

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
    // Roles that are not FediFinance's (Keycloak's own) stay untouched.
    {
        let keycloak = h.keycloak.lock().unwrap();
        let stored = keycloak.users.iter().find(|u| u.id == id).unwrap();
        assert!(stored.roles.contains(&"default-roles-acme".to_owned()));
        assert!(!stored.roles.contains(&"clerk".to_owned()));
    }

    let (status, body) = h
        .call("PATCH", &uri, Some(&owner), Some(json!({"enabled": true})))
        .await;
    assert_eq!((status, &body["enabled"]), (StatusCode::OK, &json!(true)));
    let (status, body) = h.call("GET", &uri, Some(&owner), None).await;
    assert_eq!((status, &body["username"]), (StatusCode::OK, &json!("ada")));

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
async fn invalid_requests_are_rejected() {
    let h = harness(true).await;
    let owner = h.owner();
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({"username": " ", "email": "nope", "roles": ["ai-service", "wizard"], "access_expires_at": -1})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<_> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        ["username", "email", "access_expires_at", "roles", "roles"]
    );

    let (status, _) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&owner),
            Some(json!({"username": "a", "email": "a@b.de", "roles": []})),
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
            Some(json!({"username": "olivia", "email": "other@example.com", "roles": ["reader"]})),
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
async fn a_failing_invitation_does_not_fail_the_creation() {
    let h = harness(true).await;
    h.keycloak.lock().unwrap().fail_invitations = true;
    let (status, body) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&h.owner()),
            Some(json!({"username": "bob", "email": "bob@example.com", "roles": ["reader"]})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["invitation_sent"], false);

    let (status, body) = h
        .call(
            "POST",
            "/api/v1/users",
            Some(&h.owner()),
            Some(json!({"username": "eve", "email": "eve@example.com", "roles": ["reader"], "send_invitation": false})),
        )
        .await;
    assert_eq!(
        (status, &body["invitation_sent"]),
        (StatusCode::CREATED, &json!(false))
    );
}

#[tokio::test]
async fn an_unreachable_identity_provider_is_a_bad_gateway() {
    let db = TestDb::start().await;
    let config = auth_config("http://127.0.0.1:1");
    let http = HttpClient::new();
    let tokens = TokenProvider::new(http.clone(), config.token_url.clone(), credentials(SECRET));
    let idp = Idp::new();
    let point = idp.pair.public_key().as_ref().to_vec();
    let jwks = json!({"keys": [{
        "kid": "k1", "kty": "EC", "alg": "ES256", "use": "sig", "crv": "P-256",
        "x": b64(&point[1..33]), "y": b64(&point[33..65]),
    }]});
    let verifier = Verifier::with_source(&config, Arc::new(Keys(jwks.to_string().into_bytes())));
    let state = AppState::new(db.pool.clone())
        .with_auth(Arc::new(verifier))
        .with_admin(Arc::new(KeycloakAdmin::new(
            http,
            config.admin_url.clone().unwrap(),
            tokens,
        )));
    let router = app(
        state,
        &HttpConfig {
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            cors_allowed_origins: Vec::new(),
            max_body_bytes: 4096,
            request_timeout: Duration::from_secs(10),
        },
    );
    let token = idp.token(OWNER_ID, &["owner"]);
    let response = router
        .oneshot(
            Request::get("/api/v1/users")
                .header(header::AUTHORIZATION, format!("{} {token}", "Bearer"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
}
