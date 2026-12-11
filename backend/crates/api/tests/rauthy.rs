//! Backend against a real Rauthy (E22-12): the pre-1.0 identity provider is started from the image of the dev stack
//! with the bootstrap of `deploy/rauthy` (rendered by `render-bootstrap.sh`, provisioned by `provision.sh`) and the
//! Postgres/SMTP setup of a tenant. The token verifier, the service tokens and the admin client are exercised against
//! it, so that a Rauthy update (Renovate group `rauthy`) cannot break FediFinance unnoticed.
//!
//! Needs Docker (Testcontainers), `bash`, `curl` and `jq` (as `make dev`). Every test starts its own stack (a few seconds).

use std::{
    collections::HashSet,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use fedifinance_api::auth::{
    AuthError, Role, Verifier,
    admin::{AdminError, NewUser, RauthyAdmin},
    http::{Body, HttpClient, HttpResponse, Method, percent_encode},
    service::{AI_GATEWAY_AUDIENCE, Outbound, TokenEndpoint, TokenProvider},
};
use fedifinance_common::config::{
    AdminApiKey, AiGatewayConfig, AuthConfig, ClientCredentials, OutboundConfig, Secret,
};
use serde_json::{Value, json};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{
        ContainerAsync, GenericImage, ImageExt,
        core::{IntoContainerPort, WaitFor},
        runners::AsyncRunner,
    },
};
use uuid::Uuid;

/// The images of the dev stack (`deploy/dev/compose.yaml`, checked by `images_match_the_dev_stack`) and the lines
/// Renovate updates together with it (`renovate.json`: custom manager for `*_IMAGE` constants). Pinned by digest.
const RAUTHY_IMAGE: &str = "ghcr.io/sebadob/rauthy:0.38.3@sha256:f49977b946078400e6e112cfea020d4d242b8fa6f99661dd7e9eef63cf36f69d";
const MAILPIT_IMAGE: &str =
    "axllent/mailpit:v1.29@sha256:757f22b56c1da03570afdb3d259effe5091018008a81bbedc8158cee7e16fdbc";

const AUDIENCE: &str = "fedifinance-api";
const APP_URL: &str = "http://localhost:5173";
// Alphanumeric secrets of the length Rauthy requires (clients exactly 64, API keys at least 64 characters)
const AI_CLIENT_SECRET: &str = "aiclientsecret00000000000000000000000000000000000000000000000000";
const BACKEND_AI_CLIENT_SECRET: &str =
    "backendaiclientsecret0000000000000000000000000000000000000000000";
const BACKEND_API_KEY_SECRET: &str =
    "backendapikeysecret000000000000000000000000000000000000000000000";
const PROVISION_KEY_SECRET: &str =
    "provisionkeysecret0000000000000000000000000000000000000000000000";
const TEST_CLIENT: &str = "fedifinance-test";
const TEST_CLIENT_SECRET: &str = "testclientsecret000000000000000000000000000000000000000000000000";

fn repo_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(path)
}

/// Splits an image reference `name:tag[@digest]` into the name and the tag (with digest) as Testcontainers wants it.
fn split_image(image: &str) -> (&str, &str) {
    image.split_once(':').expect("image reference has a tag")
}

/// A free port on the host; Rauthy needs it in its public URL (`PUB_URL`) before it starts.
fn free_port() -> u16 {
    static HANDED_OUT: Mutex<Option<HashSet<u16>>> = Mutex::new(None);
    let mut handed_out = HANDED_OUT.lock().unwrap();
    let handed_out = handed_out.get_or_insert_with(HashSet::new);
    loop {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .expect("bind a free port")
            .local_addr()
            .expect("local address")
            .port();
        if handed_out.insert(port) {
            return port;
        }
    }
}

fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

/// The bootstrap files of the dev tenant as `make dev-idp` renders them, plus a client for the password grant (the
/// real clients deliberately offer none) to obtain tokens of users without a browser.
struct Bootstrap {
    files: Vec<(&'static str, Vec<u8>)>,
    /// Password of the dev users (`deploy/dev/rauthy/users.json`).
    user_password: String,
}

impl Bootstrap {
    fn render() -> Self {
        let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rauthy-{}", Uuid::new_v4()));
        let users = repo_file("deploy/dev/rauthy/users.json");
        let status = Command::new("bash")
            .arg(repo_file("deploy/rauthy/render-bootstrap.sh"))
            .args(["test", APP_URL])
            .arg(&out)
            .env("USERS_FILE", &users)
            .env("FORCE_MFA", "false")
            .env("AI_CLIENT_SECRET", AI_CLIENT_SECRET)
            .env("BACKEND_AI_CLIENT_SECRET", BACKEND_AI_CLIENT_SECRET)
            .env("BACKEND_API_KEY_SECRET", BACKEND_API_KEY_SECRET)
            .env("PROVISION_KEY_SECRET", PROVISION_KEY_SECRET)
            .status()
            .expect("run render-bootstrap.sh (needs bash and jq)");
        assert!(status.success(), "render-bootstrap.sh failed");

        let read = |name: &str| std::fs::read(out.join(name)).unwrap();
        let mut clients: Vec<Value> = serde_json::from_slice(&read("clients.json")).unwrap();
        clients.push(json!({
            "id": TEST_CLIENT,
            "name": "Integration test (password grant)",
            "secret": {"Plain": TEST_CLIENT_SECRET},
            "redirect_uris": [],
            "enabled": true,
            "flows_enabled": ["password", "refresh_token"],
            "access_token_alg": "EdDSA",
            "id_token_alg": "EdDSA",
            "auth_code_lifetime": 60,
            "access_token_lifetime": 300,
            "scopes": ["openid", "profile", "email"],
            "default_scopes": ["openid", "profile", "email"],
            "force_mfa": false,
        }));
        let files = vec![
            ("roles.json", read("roles.json")),
            ("clients.json", serde_json::to_vec(&clients).unwrap()),
            ("api_keys.json", read("api_keys.json")),
            ("users.json", read("users.json")),
        ];
        std::fs::remove_dir_all(&out).ok();

        let users: Vec<Value> = serde_json::from_slice(&std::fs::read(users).unwrap()).unwrap();
        let user_password = users[0]["password"]["Plain"].as_str().unwrap().to_owned();
        Self {
            files,
            user_password,
        }
    }
}

/// Rauthy with its Postgres and a Mailpit (Rauthy does not start without a reachable SMTP relay).
struct Stack {
    base: String,
    mailpit_api: String,
    user_password: String,
    http: HttpClient,
    rauthy: ContainerAsync<GenericImage>,
    _postgres: ContainerAsync<Postgres>,
    _mailpit: ContainerAsync<GenericImage>,
}

impl Stack {
    async fn start() -> Self {
        let bootstrap = Bootstrap::render();

        let (name, tag) = split_image(MAILPIT_IMAGE);
        let mailpit = GenericImage::new(name, tag)
            .with_exposed_port(8025.tcp())
            .with_wait_for(WaitFor::message_on_either_std("accessible via"))
            .start()
            .await
            .expect("start Mailpit (is Docker running?)");
        let mailpit_api = format!(
            "http://localhost:{}",
            mailpit.get_host_port_ipv4(8025).await.unwrap()
        );

        let postgres = Postgres::default()
            .with_user("rauthy")
            .with_password("rauthy")
            .with_db_name("rauthy")
            .with_tag("17-alpine")
            .start()
            .await
            .expect("start Postgres");

        // The containers talk over the default bridge by IP address: parallel tests would each need an own
        // user-defined network, and not every Docker host routes to several of them.
        let mailpit_host = mailpit.get_bridge_ip_address().await.unwrap().to_string();
        let postgres_host = postgres.get_bridge_ip_address().await.unwrap().to_string();

        let port = free_port();
        let (name, tag) = split_image(RAUTHY_IMAGE);
        let mut rauthy = GenericImage::new(name, tag)
            .with_wait_for(WaitFor::Nothing)
            .with_mapped_port(port, 8080.tcp())
            // Same settings as the dev stack (deploy/dev/compose.yaml) and the base configuration of the chart.
            .with_copy_to("/app/config.toml", repo_file("deploy/rauthy/config.toml"))
            .with_env_var("HIQLITE", "false")
            .with_env_var("PG_HOST", postgres_host)
            .with_env_var("PG_USER", "rauthy")
            .with_env_var("PG_PASSWORD", "rauthy")
            .with_env_var("PG_DB_NAME", "rauthy")
            .with_env_var("PG_TLS", "disable")
            .with_env_var("HQL_NODE_ID", "1")
            .with_env_var("HQL_SECRET_RAFT", "test-raft-secret-0000")
            .with_env_var("HQL_SECRET_API", "test-api-secret-0000")
            // Dummy key (base64 of "abcdefghijklmnopqrstuvwxyz012345"), only for this throw-away instance
            .with_env_var(
                "ENC_KEYS",
                "test1/YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXowMTIzNDU=", // gitleaks:allow
            )
            .with_env_var("ENC_KEY_ACTIVE", "test1")
            .with_env_var("PUB_URL", format!("localhost:{port}"))
            .with_env_var("LISTEN_SCHEME", "http")
            .with_env_var("PROXY_MODE", "false")
            .with_env_var("RP_ID", "localhost")
            .with_env_var("RP_ORIGIN", format!("http://localhost:{port}"))
            .with_env_var("BOOTSTRAP_ADMIN_EMAIL", "admin@localhost")
            .with_env_var("BOOTSTRAP_ADMIN_PASSWORD_PLAIN", "admin-test-password")
            .with_env_var("BOOTSTRAP_DIR", "/app/bootstrap")
            .with_env_var("BOOTSTRAP_RECONCILE", "true")
            .with_env_var("SMTP_URL", mailpit_host)
            .with_env_var("SMTP_PORT", "1025")
            .with_env_var("SMTP_TLS_MODE", "danger-insecure")
            .with_env_var("SMTP_FROM", "FediFinance <noreply@test.localhost>")
            // Cheap password hashing (the production cost is in config.toml): the dev users are hashed at bootstrap
            .with_env_var("ARGON2_M_COST", "8192")
            .with_env_var("ARGON2_T_COST", "1")
            .with_env_var("ARGON2_P_COST", "1")
            .with_env_var("MAX_HASH_THREADS", "1");
        for (file, content) in &bootstrap.files {
            rauthy = rauthy.with_copy_to(format!("/app/bootstrap/{file}"), content.clone());
        }
        let rauthy = rauthy.start().await.expect("start Rauthy");

        let stack = Self {
            base: format!("http://localhost:{port}/auth/v1"),
            mailpit_api,
            user_password: bootstrap.user_password,
            http: HttpClient::new(),
            rauthy,
            _postgres: postgres,
            _mailpit: mailpit,
        };
        stack.wait_until_healthy().await;
        stack.provision();
        stack.allow_resource(TEST_CLIENT, AUDIENCE).await;
        stack
    }

    async fn wait_until_healthy(&self) {
        let deadline = Instant::now() + Duration::from_secs(90);
        let url = format!("{}/health", self.base);
        let mut last = String::from("no answer");
        while Instant::now() < deadline {
            match self
                .http
                .send(Method::Get, url.clone(), None, Body::default())
                .await
            {
                Ok(response) if response.is_success() => return,
                Ok(response) => {
                    last = format!(
                        "{} {}",
                        response.status,
                        String::from_utf8_lossy(&response.body)
                    )
                }
                Err(error) => last = format!("{error:?}"),
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let logs = self.rauthy.stdout_to_vec().await.unwrap_or_default();
        panic!(
            "Rauthy did not become healthy ({last}):\n{}",
            String::from_utf8_lossy(&logs)
        );
    }

    /// The real provisioning script: audiences of the clients and the password policy.
    fn provision(&self) {
        let output = Command::new("bash")
            .arg(repo_file("deploy/rauthy/provision.sh"))
            .arg(self.base.trim_end_matches("/auth/v1"))
            .env("PROVISION_KEY_SECRET", PROVISION_KEY_SECRET)
            .output()
            .expect("run provision.sh (needs bash, curl and jq)");
        assert!(
            output.status.success(),
            "provision.sh failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// Like `provision.sh` does for the real clients: lets `client` request tokens for `audience` (`resource`).
    async fn allow_resource(&self, client: &str, audience: &str) {
        let url = format!("{}/clients/{client}", self.base);
        let key = format!("API-Key fedifinance-provision${PROVISION_KEY_SECRET}");
        let authorization = vec![("authorization".to_owned(), key)];
        let current = self
            .http
            .exchange(
                Method::Get,
                url.clone(),
                authorization.clone(),
                vec![],
                1 << 20,
            )
            .await
            .unwrap();
        assert_eq!(current.status, 200, "reading client {client}");
        let mut body: Value = serde_json::from_slice(&current.body).unwrap();
        body["allowed_resources"] = json!([audience]);
        body["default_aud"] = json!([audience]);
        let mut headers = authorization;
        headers.push(("content-type".to_owned(), "application/json".to_owned()));
        let updated = self
            .http
            .exchange(
                Method::Put,
                url,
                headers,
                body.to_string().into_bytes(),
                1 << 20,
            )
            .await
            .unwrap();
        assert!(
            updated.is_success(),
            "updating client {client}: {}",
            updated.status
        );
    }

    /// Issuer as configured at the backend (without trailing slash; Rauthy publishes it with one).
    fn auth_config(&self, audience: &str) -> AuthConfig {
        AuthConfig {
            issuer: self.base.clone(),
            audience: audience.to_owned(),
            jwks_url: None,
            service_url: self.base.clone(),
            jwks_cache: Duration::from_secs(3600),
            jwks_min_refresh: Duration::from_secs(1),
            leeway: Duration::from_secs(30),
            admin_url: self.base.clone(),
            admin_api_key: None,
            client_roles: vec![("fedifinance-ai".to_owned(), vec!["ai-service".to_owned()])],
        }
    }

    fn endpoint(&self) -> std::sync::Arc<TokenEndpoint> {
        std::sync::Arc::new(TokenEndpoint::discover(
            self.http.clone(),
            self.base.clone(),
            self.base.clone(),
        ))
    }

    fn admin(&self) -> RauthyAdmin {
        let key = AdminApiKey {
            name: "fedifinance-backend".to_owned(),
            secret: Secret::new(BACKEND_API_KEY_SECRET),
        };
        RauthyAdmin::new(self.http.clone(), self.base.clone(), &key)
    }

    /// Access token of a dev user (password grant of the test client) for the API audience.
    async fn user_token(&self, email: &str) -> Result<String, u16> {
        let form = format!(
            "grant_type=password&client_id={TEST_CLIENT}&client_secret={TEST_CLIENT_SECRET}&username={}&password={}&resource={AUDIENCE}&scope=openid+profile+email",
            percent_encode(email),
            percent_encode(&self.user_password),
        );
        let response = self
            .http
            .send(
                Method::Post,
                format!("{}/oidc/token", self.base),
                None,
                Body::form(form.into_bytes()),
            )
            .await
            .unwrap();
        if !response.is_success() {
            return Err(response.status);
        }
        let token: Value = serde_json::from_slice(&response.body).unwrap();
        Ok(token["access_token"].as_str().unwrap().to_owned())
    }

    /// Token response of the password grant of the test client for the owner (access and refresh token).
    async fn token_response(&self) -> Value {
        let form = format!(
            "grant_type=password&client_id={TEST_CLIENT}&client_secret={TEST_CLIENT_SECRET}&username=owner%40dev.localhost&password={}",
            percent_encode(&self.user_password),
        );
        let response = self.token_request(form).await;
        assert!(response.is_success(), "password grant: {}", response.status);
        serde_json::from_slice(&response.body).unwrap()
    }

    async fn token_request(&self, form: String) -> HttpResponse {
        self.http
            .send(
                Method::Post,
                format!("{}/oidc/token", self.base),
                None,
                Body::form(form.into_bytes()),
            )
            .await
            .unwrap()
    }

    /// Recipients of all mails Mailpit has received.
    async fn mail_recipients(&self) -> Vec<String> {
        let response = self
            .http
            .send(
                Method::Get,
                format!("{}/api/v1/messages", self.mailpit_api),
                None,
                Body::default(),
            )
            .await
            .unwrap();
        let messages: Value = serde_json::from_slice(&response.body).unwrap();
        messages["messages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|message| message["To"].as_array().unwrap().iter())
            .map(|to| to["Address"].as_str().unwrap().to_lowercase())
            .collect()
    }
}

/// The reference of an image (`name:tag[@digest]`) in the compose file, by repository.
fn compose_images(repository: &str) -> Vec<String> {
    let compose = std::fs::read_to_string(repo_file("deploy/dev/compose.yaml")).unwrap();
    compose
        .lines()
        .filter_map(|line| line.trim().strip_prefix("image:"))
        .map(|image| image.trim().to_owned())
        .filter(|image| image.starts_with(&format!("{repository}:")))
        .collect()
}

#[test]
fn images_match_the_dev_stack() {
    for (constant, repository) in [
        (RAUTHY_IMAGE, "ghcr.io/sebadob/rauthy"),
        (MAILPIT_IMAGE, "axllent/mailpit"),
    ] {
        let in_compose = compose_images(repository);
        assert!(
            !in_compose.is_empty(),
            "{repository} is not in compose.yaml"
        );
        assert!(
            in_compose.iter().all(|image| image == constant),
            "the test image {constant} differs from the dev stack: {in_compose:?}"
        );
        assert!(
            constant.contains("@sha256:"),
            "{constant} is not pinned by digest"
        );
    }
}

#[tokio::test]
async fn service_tokens_are_accepted_by_the_verifier() {
    let stack = Stack::start().await;
    let ai = TokenProvider::new(
        stack.http.clone(),
        stack.endpoint(),
        ClientCredentials {
            client_id: "fedifinance-ai".to_owned(),
            client_secret: Secret::new(AI_CLIENT_SECRET),
        },
        Some(AUDIENCE.to_owned()),
    );
    let token = ai.token().await.expect("client credentials token");
    let verifier = Verifier::new(&stack.auth_config(AUDIENCE));

    // Discovery, EdDSA signature, issuer and audience; the role of the service account comes from AUTH_CLIENT_ROLES
    let identity = verifier.verify(&token).await.expect("token is valid");
    assert_eq!(identity.subject, "fedifinance-ai");
    assert_eq!(identity.roles, [Role::AiService].into());

    // The token of the backend towards the AI gateway has that audience only: the API does not accept it
    let backend = Outbound::new(
        &stack.http,
        stack.endpoint(),
        &OutboundConfig {
            ai_gateway: Some(AiGatewayConfig {
                url: "http://ai-gateway.invalid".to_owned(),
                client: ClientCredentials {
                    client_id: "fedifinance-backend-ai".to_owned(),
                    client_secret: Secret::new(BACKEND_AI_CLIENT_SECRET),
                },
            }),
            ..OutboundConfig::default()
        },
    );
    let authorization = backend
        .ai_gateway
        .as_ref()
        .unwrap()
        .authorization()
        .await
        .expect("token for the AI gateway");
    let gateway_token = authorization.strip_prefix("Bearer ").unwrap();
    assert_eq!(
        verifier.verify(gateway_token).await.unwrap_err(),
        AuthError::Invalid("wrong audience")
    );
    let gateway_verifier = Verifier::new(&stack.auth_config(AI_GATEWAY_AUDIENCE));
    assert!(gateway_verifier.verify(gateway_token).await.is_ok());

    // A token of another tenant's provider (other issuer) is not accepted either
    let mut foreign = stack.auth_config(AUDIENCE);
    foreign.issuer = "https://other.example.com/auth/v1".to_owned();
    foreign.jwks_url = Some(format!("{}/oidc/certs", stack.base));
    assert_eq!(
        Verifier::new(&foreign).verify(&token).await.unwrap_err(),
        AuthError::Invalid("wrong issuer")
    );
}

#[tokio::test]
async fn user_tokens_carry_the_roles_of_rauthy() {
    let stack = Stack::start().await;
    let verifier = Verifier::new(&stack.auth_config(AUDIENCE));

    let token = stack
        .user_token("accountant@dev.localhost")
        .await
        .expect("token of the accountant");
    let identity = verifier.verify(&token).await.expect("token is valid");
    assert_eq!(identity.subject, "devuseraccountant0000000");
    assert_eq!(identity.email.as_deref(), Some("accountant@dev.localhost"));
    assert_eq!(identity.roles, [Role::Accountant].into());

    let token = stack.user_token("norole@dev.localhost").await.unwrap();
    assert!(verifier.verify(&token).await.unwrap().roles.is_empty());

    // The token is meant for the API only
    let other = Verifier::new(&stack.auth_config("fedifinance-ai-gateway"));
    assert_eq!(
        other.verify(&token).await.unwrap_err(),
        AuthError::Invalid("wrong audience")
    );

    // Roles changed through the admin client show up in the next token
    let admin = stack.admin();
    let previous = admin
        .set_roles("devuseraccountant0000000", &[Role::Auditor, Role::Reader])
        .await
        .unwrap();
    assert_eq!(previous, vec![Role::Accountant]);
    let token = stack.user_token("accountant@dev.localhost").await.unwrap();
    let roles = verifier.verify(&token).await.unwrap().roles;
    assert_eq!(roles, [Role::Auditor, Role::Reader].into());
}

#[tokio::test]
async fn admin_client_manages_users() {
    let stack = Stack::start().await;
    let admin = stack.admin();
    let expires = now() + 30 * 24 * 3600;

    let created = admin
        .create_user(&NewUser {
            email: "Tax.Auditor@Example.com".to_owned(),
            first_name: Some("Tessa".to_owned()),
            last_name: Some("Auditor".to_owned()),
            roles: vec![Role::Auditor],
            access_expires_at: Some(expires),
        })
        .await
        .expect("create a user");
    assert_eq!(created.roles, vec![Role::Auditor]);
    assert_eq!(created.access_expires_at, Some(expires));
    assert!(created.enabled);

    let duplicate = admin
        .create_user(&NewUser {
            email: "tax.auditor@example.com".to_owned(),
            first_name: None,
            last_name: None,
            roles: vec![Role::Reader],
            access_expires_at: None,
        })
        .await;
    assert!(
        matches!(duplicate, Err(AdminError::Conflict)),
        "{duplicate:?}"
    );

    let (found, total) = admin.list_users(Some("tessa"), 0, 10).await.unwrap();
    assert_eq!((found.len(), total), (1, 1));
    assert_eq!(found[0].id, created.id);
    assert_eq!(found[0].first_name.as_deref(), Some("Tessa"));
    let (everyone, total) = admin.list_users(None, 0, 100).await.unwrap();
    assert_eq!(everyone.len() as u64, total);
    assert!(total >= 8, "dev users, admin and the new user: {total}");

    let previous = admin
        .set_roles(&created.id, &[Role::TaxAdvisor])
        .await
        .unwrap();
    assert_eq!(previous, vec![Role::Auditor]);
    assert_eq!(
        admin.get_user(&created.id).await.unwrap().roles,
        vec![Role::TaxAdvisor]
    );

    // The invitation goes out as mail
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if stack
            .mail_recipients()
            .await
            .contains(&"tax.auditor@example.com".to_owned())
        {
            break;
        }
        assert!(Instant::now() < deadline, "no invitation mail arrived");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // A deactivated user can no longer sign in
    assert!(stack.user_token("reader@dev.localhost").await.is_ok());
    let reader = admin
        .list_users(Some("reader@dev.localhost"), 0, 1)
        .await
        .unwrap()
        .0
        .remove(0);
    admin.set_enabled(&reader.id, false).await.unwrap();
    assert!(!admin.get_user(&reader.id).await.unwrap().enabled);
    assert!(stack.user_token("reader@dev.localhost").await.is_err());
    admin.set_enabled(&reader.id, true).await.unwrap();
    assert!(stack.user_token("reader@dev.localhost").await.is_ok());

    assert!(matches!(
        admin.get_user("doesnotexist0000000000x").await,
        Err(AdminError::NotFound)
    ));
}

/// Claims of a JWT (payload only, the signature is not checked here).
fn jwt_claims(jwt: &str) -> Value {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let payload = jwt.split('.').nth(1).expect("JWT payload");
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap()
}

/// Since Rauthy 0.38.1 a refresh token is valid from `nbf` on only, and an earlier use invalidates the session. The
/// frontend renews 60 s before the access token expires (`ACCESS_TOKEN_RENEW_BEFORE_EXPIRY_SECONDS`), which must be
/// later than `nbf`.
#[tokio::test]
async fn refresh_tokens_are_valid_before_the_frontend_renews() {
    let stack = Stack::start().await;
    let tokens = stack.token_response().await;
    let access = jwt_claims(tokens["access_token"].as_str().unwrap());
    let refresh_token = tokens["refresh_token"].as_str().unwrap();
    let refresh = jwt_claims(refresh_token);

    let access_exp = access["exp"].as_i64().unwrap();
    let renew_at = access_exp - 60;
    let not_before = refresh["nbf"].as_i64().unwrap();
    assert!(
        not_before < renew_at,
        "refresh token valid from {not_before}, the frontend renews at {renew_at}"
    );
    // Lives beyond the access token (refresh_token_lifetime in config.toml)
    assert!(refresh["exp"].as_i64().unwrap() > access_exp);

    // Used too early: rejected
    let form = format!(
        "grant_type=refresh_token&client_id={TEST_CLIENT}&client_secret={TEST_CLIENT_SECRET}&refresh_token={}",
        percent_encode(refresh_token),
    );
    let response = stack.token_request(form).await;
    assert_eq!(response.status, 400);
}
