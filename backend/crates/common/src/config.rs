//! Typed 12-factor configuration (E01-03).
//!
//! All settings come from environment variables prefixed with `FEDIFINANCE_`. Secrets can alternatively be
//! provided as files by appending `_FILE` to the variable name (e.g. `FEDIFINANCE_DATABASE_URL_FILE`, as used by
//! Kubernetes secret volumes). The configuration is validated completely at startup; all problems are reported at once.

use fedifinance_federation::Domain;
use std::{fmt, net::SocketAddr, path::Path, str::FromStr, time::Duration};

/// Prefix of all environment variables.
pub const ENV_PREFIX: &str = "FEDIFINANCE_";

/// Wrapper for sensitive values: never printed by `Debug`/`Display`, must be exposed explicitly.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the secret value; call only where the value is really needed (e.g. to connect).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

/// Source of configuration values (the process environment in production, a map in tests).
pub trait Source {
    /// Value of the environment variable `name`, if set.
    fn var(&self, name: &str) -> Option<String>;

    /// Contents of the file at `path` (used for `*_FILE` secrets).
    fn read_file(&self, path: &Path) -> std::io::Result<String>;
}

/// The real process environment and file system.
pub struct Env;

impl Source for Env {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn read_file(&self, path: &Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }
}

/// Configuration is invalid; contains every problem found.
#[derive(Debug, thiserror::Error)]
#[error("invalid configuration: {}", .0.join("; "))]
pub struct ConfigError(pub Vec<String>);

/// Log output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// One JSON object per line (default, for log aggregation).
    Json,
    /// Human-readable text (local development).
    Text,
}

#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    pub url: Secret,
    pub max_connections: u32,
    /// Run pending migrations when the server starts (default `false`: migrations run as a separate command/job).
    pub migrate_on_start: bool,
}

#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub bind_addr: SocketAddr,
    /// Origins allowed by CORS; empty means CORS is not enabled.
    pub cors_allowed_origins: Vec<String>,
    pub max_body_bytes: usize,
    pub request_timeout: Duration,
}

#[derive(Debug, Clone)]
pub struct JobsConfig {
    /// Run the background job worker inside the server process.
    pub worker_enabled: bool,
    pub poll_interval: Duration,
}

/// Validation of access tokens issued by the tenant's OpenID provider (E02-03, provider-neutral since E22-03).
#[derive(Debug, Clone)]
pub struct AuthConfig {
    /// Issuer of the tenant's provider (Rauthy: `https://<tenant-domain>/auth/v1`), without trailing slash. Tokens of any other issuer, i.e. of another
    /// tenant's provider, are rejected, which binds the server to its tenant.
    pub issuer: String,
    /// Audience the access token must contain (the API resource, e.g. requested as `resource` at Rauthy).
    pub audience: String,
    /// Where the signing keys are fetched from. `None` (default): found through OIDC discovery at
    /// `<service_url>/.well-known/openid-configuration`.
    pub jwks_url: Option<String>,
    /// Base URL under which the backend reaches the provider (default: the issuer; may be an internal address).
    pub service_url: String,
    /// Maximum age of the cached signing keys.
    pub jwks_cache: Duration,
    /// Minimum time between two key fetches (protects the provider from tokens with unknown key ids).
    pub jwks_min_refresh: Duration,
    /// Tolerated clock difference when checking `exp` and `nbf`.
    pub leeway: Duration,
    /// Base URL of Rauthy's admin API (`<service_url>`, i.e. `…/auth/v1`; E22-05).
    pub admin_url: String,
    /// API key of the backend with the minimal rights for user management (E22-05). `None` disables the user
    /// management endpoints (they answer 503).
    pub admin_api_key: Option<AdminApiKey>,
    /// Roles of service accounts: Rauthy's client credentials tokens carry neither `sub` nor `roles`, so a token
    /// without `sub` gets the roles configured for its client (`azp`), see E22-06. Role names are checked by the
    /// token verifier.
    pub client_roles: Vec<(String, Vec<String>)>,
}

/// API key of Rauthy's admin API (`Authorization: API-Key <name>$<secret>`).
#[derive(Debug, Clone)]
pub struct AdminApiKey {
    pub name: String,
    pub secret: Secret,
}

/// Roles for the client `fedifinance-ai` unless configured otherwise (`AUTH_CLIENT_ROLES`).
const DEFAULT_CLIENT_ROLES: &str = "fedifinance-ai=ai-service";

/// Credentials of a confidential client of the identity provider (client credentials grant).
#[derive(Debug, Clone)]
pub struct ClientCredentials {
    pub client_id: String,
    pub client_secret: Secret,
}

/// Outbound calls of the backend to other services (E02-09).
#[derive(Debug, Clone, Default)]
pub struct OutboundConfig {
    /// AI gateway of the tenant; the backend authenticates with a client-credentials token.
    pub ai_gateway: Option<AiGatewayConfig>,
    /// PDFCraft instance and its per-tenant token.
    pub pdfcraft: Option<PdfCraftConfig>,
    /// VIES REST endpoint (`…/rest-api/check-vat-number`) for VAT id checks (E04-07); the lookup is off if unset.
    pub vies_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AiGatewayConfig {
    pub url: String,
    /// Client whose tokens carry the audience of the AI gateway.
    pub client: ClientCredentials,
}

#[derive(Debug, Clone)]
pub struct PdfCraftConfig {
    pub url: String,
    /// PDFCraft API token (not a token of the identity provider), sent in the Authorization header.
    pub token: Secret,
}

/// S3 bucket `data` for current, replaceable files such as the company logo (docs/storage.md, section 2).
#[derive(Debug, Clone)]
pub struct StorageConfig {
    /// Endpoint of the S3 service, e.g. `http://s3.tenant-<id>.svc:9000` (service `s3` of the RustFS cluster in the
    /// tenant namespace, docs/epics/E23-s3-rustfs.md, topology).
    pub endpoint: String,
    pub region: String,
    /// Address buckets as `<endpoint>/<bucket>` instead of `<bucket>.<host>` (RustFS and most self-hosted S3 services:
    /// `true`).
    pub force_path_style: bool,
    pub data_bucket: String,
    pub data_access_key_id: String,
    pub data_secret_access_key: Secret,
}

/// The federation (E05): under which domain the instance is found and how long discovery documents are cached.
#[derive(Debug, Clone)]
pub struct FederationConfig {
    /// Public domain of the instance, e.g. `f1.com` (docs/federation.md, Discovery).
    pub domain: Domain,
    /// Use `http` instead of `https` for the URLs of this and of other instances. Only for local tests and the dev
    /// stack, never in production.
    pub allow_insecure_http: bool,
    /// How long other servers may cache our discovery documents (`Cache-Control: max-age`), and at most how long
    /// we cache those of other instances. `0` turns caching off.
    pub cache: Duration,
    /// Key that encrypts the private signing keys in the database (AES-256, 64 hexadecimal characters). It lives
    /// outside of the database (a Kubernetes secret), so a database dump or backup does not contain usable
    /// private keys (docs/federation.md, key management).
    pub key_encryption_key: Secret,
}

/// Decodes the key that encrypts the private signing keys: 64 hexadecimal characters, 32 bytes.
pub fn parse_key_encryption_key(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64 || !value.is_ascii() {
        return None;
    }
    let mut key = [0; 32];
    for (byte, pair) in key.iter_mut().zip(value.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(key)
}

/// How the connection to the mail server is secured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpTls {
    /// Plain SMTP without encryption; only for a local mail catcher in development.
    None,
    /// Plain connection that is upgraded with STARTTLS, which is required (default, port 587).
    StartTls,
    /// TLS from the first byte (SMTPS, port 465).
    Tls,
}

/// The mail server for the e-mails of the fallback for partners without FediFinance (E05-11).
#[derive(Debug, Clone)]
pub struct MailConfig {
    pub host: String,
    pub port: u16,
    pub tls: SmtpTls,
    /// Login at the mail server; both or neither of user name and password.
    pub credentials: Option<(String, Secret)>,
    /// Sender address of the e-mails (`From`); the display name is the name of the company.
    pub from: String,
}

#[derive(Debug, Clone)]
pub struct LogConfig {
    /// `tracing` filter directive, e.g. `info` or `fedifinance_api=debug,info`.
    pub filter: String,
    pub format: LogFormat,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub http: HttpConfig,
    pub database: DatabaseConfig,
    pub jobs: JobsConfig,
    /// Authentication; `None` if `FEDIFINANCE_AUTH_ISSUER` is not set. The server refuses to start without it.
    pub auth: Option<AuthConfig>,
    pub outbound: OutboundConfig,
    /// File storage; `None` if `FEDIFINANCE_S3_ENDPOINT` is not set (uploads then answer 503).
    pub storage: Option<StorageConfig>,
    /// Federation; `None` if `FEDIFINANCE_FEDERATION_DOMAIN` is not set (the discovery endpoints then answer 404).
    pub federation: Option<FederationConfig>,
    /// Mail server for the fallback e-mails; `None` if `FEDIFINANCE_SMTP_HOST` is not set (sending then answers 503).
    pub mail: Option<MailConfig>,
    pub log: LogConfig,
}

impl Config {
    /// Loads and validates the configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::load(&Env)
    }

    /// Loads and validates the configuration from `source`.
    pub fn load(source: &dyn Source) -> Result<Self, ConfigError> {
        let mut loader = Loader {
            source,
            errors: Vec::new(),
        };

        let database_url = loader.secret("DATABASE_URL");
        if let Some(url) = &database_url
            && !(url.expose().starts_with("postgres://")
                || url.expose().starts_with("postgresql://"))
        {
            loader.error("FEDIFINANCE_DATABASE_URL must start with postgres:// or postgresql://");
        }
        if database_url.is_none() {
            loader.error("FEDIFINANCE_DATABASE_URL (or FEDIFINANCE_DATABASE_URL_FILE) is required");
        }

        let bind_addr = loader.parsed("BIND_ADDR", "0.0.0.0:8080".parse().expect("valid default"));
        let max_connections: u32 = loader.parsed("DATABASE_MAX_CONNECTIONS", 10);
        if max_connections == 0 {
            loader.error("FEDIFINANCE_DATABASE_MAX_CONNECTIONS must be at least 1");
        }
        let migrate_on_start = loader.boolean("DATABASE_MIGRATE_ON_START", false);

        let max_body_bytes: usize = loader.parsed("MAX_BODY_BYTES", 1024 * 1024);
        if max_body_bytes == 0 {
            loader.error("FEDIFINANCE_MAX_BODY_BYTES must be at least 1");
        }
        let request_timeout_secs: u64 = loader.parsed("REQUEST_TIMEOUT_SECS", 30);
        if request_timeout_secs == 0 {
            loader.error("FEDIFINANCE_REQUEST_TIMEOUT_SECS must be at least 1");
        }
        let cors_allowed_origins = loader.origins("CORS_ALLOWED_ORIGINS");

        let worker_enabled = loader.boolean("JOBS_WORKER_ENABLED", true);
        let poll_interval_secs: u64 = loader.parsed("JOBS_POLL_INTERVAL_SECS", 5);
        if poll_interval_secs == 0 {
            loader.error("FEDIFINANCE_JOBS_POLL_INTERVAL_SECS must be at least 1");
        }

        let auth = loader.auth();
        let outbound = loader.outbound(auth.is_some());
        let storage = loader.storage();
        let federation = loader.federation();
        let mail = loader.mail();

        let filter = loader.string("LOG").unwrap_or_else(|| "info".to_owned());
        let format = match loader.string("LOG_FORMAT").as_deref() {
            None | Some("json") => LogFormat::Json,
            Some("text") => LogFormat::Text,
            Some(other) => {
                loader.error(format!(
                    "FEDIFINANCE_LOG_FORMAT must be `json` or `text`, got `{other}`"
                ));
                LogFormat::Json
            }
        };

        if !loader.errors.is_empty() {
            return Err(ConfigError(loader.errors));
        }

        Ok(Self {
            http: HttpConfig {
                bind_addr,
                cors_allowed_origins,
                max_body_bytes,
                request_timeout: Duration::from_secs(request_timeout_secs),
            },
            database: DatabaseConfig {
                url: database_url.expect("checked above"),
                max_connections,
                migrate_on_start,
            },
            jobs: JobsConfig {
                worker_enabled,
                poll_interval: Duration::from_secs(poll_interval_secs),
            },
            auth,
            outbound,
            storage,
            federation,
            mail,
            log: LogConfig { filter, format },
        })
    }
}

struct Loader<'a> {
    source: &'a dyn Source,
    errors: Vec<String>,
}

impl Loader<'_> {
    fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    fn string(&mut self, name: &str) -> Option<String> {
        self.source
            .var(&format!("{ENV_PREFIX}{name}"))
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    }

    /// Like [`Self::string`], but an empty value is kept (it means "none" where a default exists).
    fn string_allow_empty(&mut self, name: &str) -> Option<String> {
        self.source
            .var(&format!("{ENV_PREFIX}{name}"))
            .map(|value| value.trim().to_owned())
    }

    /// Reads `NAME` or, alternatively, the file named by `NAME_FILE`; both set is an error.
    fn secret(&mut self, name: &str) -> Option<Secret> {
        let direct = self.string(name);
        let file_var = format!("{ENV_PREFIX}{name}_FILE");
        let file = self.string(&format!("{name}_FILE"));
        match (direct, file) {
            (Some(_), Some(_)) => {
                self.error(format!(
                    "{ENV_PREFIX}{name} and {file_var} are mutually exclusive"
                ));
                None
            }
            (Some(value), None) => Some(Secret::new(value)),
            (None, Some(path)) => match self.source.read_file(Path::new(&path)) {
                Ok(content) if !content.trim().is_empty() => Some(Secret::new(content.trim())),
                Ok(_) => {
                    self.error(format!("{file_var}: file `{path}` is empty"));
                    None
                }
                Err(err) => {
                    self.error(format!("{file_var}: cannot read `{path}`: {err}"));
                    None
                }
            },
            (None, None) => None,
        }
    }

    fn parsed<T: FromStr>(&mut self, name: &str, default: T) -> T {
        match self.string(name) {
            None => default,
            Some(raw) => raw.parse().unwrap_or_else(|_| {
                self.error(format!("{ENV_PREFIX}{name}: invalid value `{raw}`"));
                default
            }),
        }
    }

    fn boolean(&mut self, name: &str, default: bool) -> bool {
        match self.string(name).map(|v| v.to_ascii_lowercase()).as_deref() {
            None => default,
            Some("true" | "1" | "yes") => true,
            Some("false" | "0" | "no") => false,
            Some(other) => {
                self.error(format!(
                    "{ENV_PREFIX}{name}: expected true or false, got `{other}`"
                ));
                default
            }
        }
    }

    /// Authentication settings; all `AUTH_*` variables are ignored unless `AUTH_ISSUER` is set.
    fn auth(&mut self) -> Option<AuthConfig> {
        let issuer = self.string("AUTH_ISSUER")?;
        let issuer = issuer.trim_end_matches('/').to_owned();
        if !is_secure_url(&issuer) {
            self.error(format!(
                "{ENV_PREFIX}AUTH_ISSUER must be an https:// URL (http:// is only accepted for localhost)"
            ));
        }
        let audience = self
            .string("AUTH_AUDIENCE")
            .unwrap_or_else(|| "fedifinance-api".to_owned());
        let jwks_url = self.string("AUTH_JWKS_URL");
        if let Some(url) = &jwks_url
            && !(url.starts_with("https://") || url.starts_with("http://"))
        {
            self.error(format!(
                "{ENV_PREFIX}AUTH_JWKS_URL must be an http:// or https:// URL"
            ));
        }
        let jwks_cache_secs: u64 = self.parsed("AUTH_JWKS_CACHE_SECS", 3600);
        let jwks_min_refresh_secs: u64 = self.parsed("AUTH_JWKS_MIN_REFRESH_SECS", 30);
        let leeway_secs: u64 = self.parsed("AUTH_LEEWAY_SECS", 30);
        if jwks_cache_secs == 0 {
            self.error(format!(
                "{ENV_PREFIX}AUTH_JWKS_CACHE_SECS must be at least 1"
            ));
        }
        if leeway_secs > 300 {
            self.error(format!("{ENV_PREFIX}AUTH_LEEWAY_SECS must be at most 300"));
        }
        let service_url = self
            .string("AUTH_SERVICE_URL")
            .unwrap_or_else(|| issuer.clone());
        let service_url = service_url.trim_end_matches('/').to_owned();
        if !(service_url.starts_with("https://") || service_url.starts_with("http://")) {
            self.error(format!(
                "{ENV_PREFIX}AUTH_SERVICE_URL must be an http:// or https:// URL"
            ));
        }
        let admin_url = self.string("AUTH_ADMIN_URL").map_or_else(
            || service_url.clone(),
            |url| url.trim_end_matches('/').to_owned(),
        );
        if !(admin_url.starts_with("https://") || admin_url.starts_with("http://")) {
            self.error(format!(
                "{ENV_PREFIX}AUTH_ADMIN_URL must be an http:// or https:// URL"
            ));
        }
        let admin_api_key = self.admin_api_key();
        let client_roles = self.client_roles();
        Some(AuthConfig {
            issuer,
            audience,
            jwks_url,
            service_url,
            jwks_cache: Duration::from_secs(jwks_cache_secs),
            jwks_min_refresh: Duration::from_secs(jwks_min_refresh_secs),
            leeway: Duration::from_secs(leeway_secs),
            admin_url,
            admin_api_key,
            client_roles,
        })
    }

    /// `AUTH_ADMIN_API_KEY` (or `_FILE`) as `<name>$<secret>`.
    fn admin_api_key(&mut self) -> Option<AdminApiKey> {
        let value = self.secret("AUTH_ADMIN_API_KEY")?;
        match value.expose().split_once('$') {
            Some((name, secret)) if !name.is_empty() && !secret.is_empty() => Some(AdminApiKey {
                name: name.to_owned(),
                secret: Secret::new(secret.to_owned()),
            }),
            _ => {
                self.error(format!(
                    "{ENV_PREFIX}AUTH_ADMIN_API_KEY must have the form <name>$<secret>"
                ));
                None
            }
        }
    }

    /// `AUTH_CLIENT_ROLES` as `client=role[+role],…`; an empty value means no service roles.
    fn client_roles(&mut self) -> Vec<(String, Vec<String>)> {
        let raw = self
            .string_allow_empty("AUTH_CLIENT_ROLES")
            .unwrap_or_else(|| DEFAULT_CLIENT_ROLES.to_owned());
        let mut out = Vec::new();
        for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            match entry.split_once('=') {
                Some((client, roles)) if !client.trim().is_empty() => {
                    let roles: Vec<String> = roles
                        .split('+')
                        .map(|role| role.trim().to_owned())
                        .filter(|role| !role.is_empty())
                        .collect();
                    if roles.is_empty() {
                        self.error(format!(
                            "{ENV_PREFIX}AUTH_CLIENT_ROLES: `{entry}` names no role"
                        ));
                    } else {
                        out.push((client.trim().to_owned(), roles));
                    }
                }
                _ => self.error(format!(
                    "{ENV_PREFIX}AUTH_CLIENT_ROLES: expected client=role[+role], got `{entry}`"
                )),
            }
        }
        out
    }

    /// `<prefix>_ID` and `<prefix>_SECRET` (or `_SECRET_FILE`); both or neither.
    fn client(&mut self, prefix: &str) -> Option<ClientCredentials> {
        let client_id = self.string(&format!("{prefix}_ID"));
        let client_secret = self.secret(&format!("{prefix}_SECRET"));
        match (client_id, client_secret) {
            (Some(client_id), Some(client_secret)) => Some(ClientCredentials {
                client_id,
                client_secret,
            }),
            (None, None) => None,
            _ => {
                self.error(format!(
                    "{ENV_PREFIX}{prefix}_ID and {ENV_PREFIX}{prefix}_SECRET (or _SECRET_FILE) must be set together"
                ));
                None
            }
        }
    }

    /// Settings for calls to the AI gateway and PDFCraft.
    fn outbound(&mut self, auth_configured: bool) -> OutboundConfig {
        let ai_url = self.string("AI_GATEWAY_URL");
        let ai_client = self.client("AI_GATEWAY_CLIENT");
        let ai_gateway = match (ai_url, ai_client) {
            (Some(url), Some(client)) => {
                if !auth_configured {
                    self.error(format!(
                        "{ENV_PREFIX}AI_GATEWAY_URL needs {ENV_PREFIX}AUTH_ISSUER (tokens come from the identity provider)"
                    ));
                }
                self.http_url("AI_GATEWAY_URL", &url);
                Some(AiGatewayConfig {
                    url: url.trim_end_matches('/').to_owned(),
                    client,
                })
            }
            (None, None) => None,
            _ => {
                self.error(format!(
                    "{ENV_PREFIX}AI_GATEWAY_URL and {ENV_PREFIX}AI_GATEWAY_CLIENT_ID/_SECRET must be set together"
                ));
                None
            }
        };

        let pdfcraft_url = self.string("PDFCRAFT_URL");
        let pdfcraft_token = self.secret("PDFCRAFT_TOKEN");
        let pdfcraft = match (pdfcraft_url, pdfcraft_token) {
            (Some(url), Some(token)) => {
                self.http_url("PDFCRAFT_URL", &url);
                Some(PdfCraftConfig {
                    url: url.trim_end_matches('/').to_owned(),
                    token,
                })
            }
            (None, None) => None,
            _ => {
                self.error(format!(
                    "{ENV_PREFIX}PDFCRAFT_URL and {ENV_PREFIX}PDFCRAFT_TOKEN (or _FILE) must be set together"
                ));
                None
            }
        };
        let vies_url = self.string("VIES_URL").inspect(|url| {
            self.http_url("VIES_URL", url);
        });
        OutboundConfig {
            ai_gateway,
            pdfcraft,
            vies_url,
        }
    }

    /// S3 settings; all `S3_*` variables are ignored unless `S3_ENDPOINT` is set.
    fn storage(&mut self) -> Option<StorageConfig> {
        let endpoint = self.string("S3_ENDPOINT")?;
        self.http_url("S3_ENDPOINT", &endpoint);
        let region = self
            .string("S3_REGION")
            .unwrap_or_else(|| "us-east-1".to_owned());
        let force_path_style = self.boolean("S3_FORCE_PATH_STYLE", true);
        let data_bucket = self.string("S3_DATA_BUCKET").unwrap_or_default();
        if !is_valid_bucket_name(&data_bucket) {
            self.error(format!(
                "{ENV_PREFIX}S3_DATA_BUCKET must be a valid bucket name (3 to 63 of a-z, 0-9, `.`, `-`)"
            ));
        }
        let access_key = self.string("S3_DATA_ACCESS_KEY_ID");
        let secret_key = self.secret("S3_DATA_SECRET_ACCESS_KEY");
        let (Some(data_access_key_id), Some(data_secret_access_key)) = (access_key, secret_key)
        else {
            self.error(format!(
                "{ENV_PREFIX}S3_ENDPOINT needs {ENV_PREFIX}S3_DATA_ACCESS_KEY_ID and {ENV_PREFIX}S3_DATA_SECRET_ACCESS_KEY (or _FILE)"
            ));
            return None;
        };
        Some(StorageConfig {
            endpoint: endpoint.trim_end_matches('/').to_owned(),
            region,
            force_path_style,
            data_bucket,
            data_access_key_id,
            data_secret_access_key,
        })
    }

    /// Federation settings; all `FEDERATION_*` variables are ignored unless `FEDERATION_DOMAIN` is set.
    fn federation(&mut self) -> Option<FederationConfig> {
        let raw = self.string("FEDERATION_DOMAIN")?;
        let domain = match Domain::parse(&raw) {
            Ok(domain) => domain,
            Err(error) => {
                self.error(format!("{ENV_PREFIX}FEDERATION_DOMAIN: {error}"));
                return None;
            }
        };
        let allow_insecure_http = self.boolean("FEDERATION_ALLOW_INSECURE_HTTP", false);
        let cache_secs: u64 = self.parsed("FEDERATION_CACHE_SECS", 3600);
        if cache_secs > 86_400 {
            self.error(format!(
                "{ENV_PREFIX}FEDERATION_CACHE_SECS must be at most 86400"
            ));
        }
        let key_encryption_key = self.secret("FEDERATION_KEY_ENCRYPTION_KEY");
        match &key_encryption_key {
            None => self.error(format!(
                "{ENV_PREFIX}FEDERATION_KEY_ENCRYPTION_KEY (or {ENV_PREFIX}FEDERATION_KEY_ENCRYPTION_KEY_FILE) is required if {ENV_PREFIX}FEDERATION_DOMAIN is set"
            )),
            Some(key) if parse_key_encryption_key(key.expose()).is_none() => self.error(format!(
                "{ENV_PREFIX}FEDERATION_KEY_ENCRYPTION_KEY must be 64 hexadecimal characters (e.g. `openssl rand -hex 32`)"
            )),
            Some(_) => {}
        }
        Some(FederationConfig {
            domain,
            allow_insecure_http,
            cache: Duration::from_secs(cache_secs),
            key_encryption_key: key_encryption_key?,
        })
    }

    /// Mail server settings; all `SMTP_*` variables are ignored unless `SMTP_HOST` is set.
    fn mail(&mut self) -> Option<MailConfig> {
        let host = self.string("SMTP_HOST")?;
        let tls = match self
            .string("SMTP_TLS")
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            None | Some("starttls") => SmtpTls::StartTls,
            Some("tls") => SmtpTls::Tls,
            Some("none") => SmtpTls::None,
            Some(other) => {
                self.error(format!(
                    "{ENV_PREFIX}SMTP_TLS must be `starttls`, `tls` or `none`, got `{other}`"
                ));
                SmtpTls::StartTls
            }
        };
        let default_port = match tls {
            SmtpTls::Tls => 465,
            SmtpTls::StartTls => 587,
            SmtpTls::None => 25,
        };
        let port: u16 = self.parsed("SMTP_PORT", default_port);
        let username = self.string("SMTP_USERNAME");
        let password = self.secret("SMTP_PASSWORD");
        let credentials = match (username, password) {
            (Some(username), Some(password)) => Some((username, password)),
            (None, None) => None,
            _ => {
                self.error(format!(
                    "{ENV_PREFIX}SMTP_USERNAME and {ENV_PREFIX}SMTP_PASSWORD (or _FILE) must be set together"
                ));
                None
            }
        };
        let from = self.string("SMTP_FROM").unwrap_or_default();
        if !fedifinance_domain::masterdata::is_valid_email(&from) {
            self.error(format!(
                "{ENV_PREFIX}SMTP_FROM must be an e-mail address (needed if {ENV_PREFIX}SMTP_HOST is set)"
            ));
        }
        Some(MailConfig {
            host,
            port,
            tls,
            credentials,
            from,
        })
    }

    fn http_url(&mut self, name: &str, url: &str) {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            self.error(format!(
                "{ENV_PREFIX}{name} must be an http:// or https:// URL"
            ));
        }
    }

    /// Comma-separated list of origins (`scheme://host[:port]`, no path, no wildcard).
    fn origins(&mut self, name: &str) -> Vec<String> {
        let Some(raw) = self.string(name) else {
            return Vec::new();
        };
        let mut origins = Vec::new();
        for origin in raw.split(',').map(str::trim).filter(|o| !o.is_empty()) {
            let host = origin
                .strip_prefix("https://")
                .or_else(|| origin.strip_prefix("http://"));
            match host {
                Some(host) if !host.is_empty() && !host.contains(['/', '*', ' ']) => {
                    origins.push(origin.to_owned());
                }
                _ => self.error(format!(
                    "{ENV_PREFIX}{name}: `{origin}` is not a valid origin (expected scheme://host[:port], no wildcard)"
                )),
            }
        }
        origins
    }
}

fn is_valid_bucket_name(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && !name.starts_with(['.', '-'])
        && !name.ends_with(['.', '-'])
}

/// `https://…`, or `http://` for a loopback host (local development).
fn is_secure_url(url: &str) -> bool {
    if let Some(rest) = url.strip_prefix("https://") {
        return !rest.is_empty() && !rest.starts_with('/');
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let host = if authority.starts_with('[') {
        authority
            .split_once(']')
            .map_or("", |(host, _)| host)
            .trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Default)]
    struct TestSource {
        vars: HashMap<String, String>,
        files: HashMap<String, String>,
    }

    impl TestSource {
        fn with(mut self, name: &str, value: &str) -> Self {
            self.vars
                .insert(format!("{ENV_PREFIX}{name}"), value.to_owned());
            self
        }

        fn with_file(mut self, path: &str, content: &str) -> Self {
            self.files.insert(path.to_owned(), content.to_owned());
            self
        }
    }

    impl Source for TestSource {
        fn var(&self, name: &str) -> Option<String> {
            self.vars.get(name).cloned()
        }

        fn read_file(&self, path: &Path) -> std::io::Result<String> {
            self.files
                .get(path.to_str().unwrap())
                .cloned()
                .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
        }
    }

    const URL: &str = concat!("postgres", "://fedi:pw@db/fedifinance");
    /// Bytes 0 to 31 (a test value, not a secret).
    const KEK: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

    #[test]
    fn defaults_apply_when_only_the_database_url_is_set() {
        let config = Config::load(&TestSource::default().with("DATABASE_URL", URL)).unwrap();
        assert_eq!(config.http.bind_addr, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(config.http.max_body_bytes, 1024 * 1024);
        assert_eq!(config.http.request_timeout, Duration::from_secs(30));
        assert!(config.http.cors_allowed_origins.is_empty());
        assert_eq!(config.database.max_connections, 10);
        assert!(!config.database.migrate_on_start);
        assert!(config.jobs.worker_enabled);
        assert_eq!(config.log.format, LogFormat::Json);
        assert_eq!(config.log.filter, "info");
    }

    #[test]
    fn storage_is_optional_and_complete_when_configured() {
        let base = || TestSource::default().with("DATABASE_URL", URL);
        assert!(Config::load(&base()).unwrap().storage.is_none());

        let config = Config::load(
            &base()
                .with("S3_ENDPOINT", "http://rustfs:9000/")
                .with("S3_DATA_BUCKET", "acme-data")
                .with("S3_DATA_ACCESS_KEY_ID", "key")
                .with("S3_DATA_SECRET_ACCESS_KEY", "secret"),
        )
        .unwrap();
        let storage = config.storage.unwrap();
        assert_eq!(storage.endpoint, "http://rustfs:9000");
        assert_eq!(storage.region, "us-east-1");
        assert!(storage.force_path_style);
        assert_eq!(storage.data_secret_access_key.expose(), "secret");

        let err = Config::load(
            &base()
                .with("S3_ENDPOINT", "rustfs")
                .with("S3_DATA_BUCKET", "Bad_Bucket"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("S3_ENDPOINT must be an http"), "{err}");
        assert!(err.contains("S3_DATA_BUCKET"), "{err}");
        assert!(err.contains("S3_DATA_ACCESS_KEY_ID"), "{err}");
    }

    #[test]
    fn database_url_is_required() {
        let err = Config::load(&TestSource::default()).unwrap_err();
        assert!(err.to_string().contains("FEDIFINANCE_DATABASE_URL"));
    }

    #[test]
    fn secret_can_be_read_from_a_file() {
        let source = TestSource::default()
            .with("DATABASE_URL_FILE", "/run/secrets/db")
            .with_file("/run/secrets/db", &format!("{URL}\n"));
        let config = Config::load(&source).unwrap();
        assert_eq!(config.database.url.expose(), URL);
    }

    #[test]
    fn secret_from_value_and_file_is_rejected() {
        let source = TestSource::default()
            .with("DATABASE_URL", URL)
            .with("DATABASE_URL_FILE", "/run/secrets/db");
        let err = Config::load(&source).unwrap_err();
        assert!(err.to_string().contains("mutually exclusive"));
    }

    #[test]
    fn missing_secret_file_is_reported() {
        let source = TestSource::default().with("DATABASE_URL_FILE", "/nope");
        let err = Config::load(&source).unwrap_err();
        assert!(err.to_string().contains("cannot read `/nope`"));
    }

    #[test]
    fn all_problems_are_reported_at_once() {
        let source = TestSource::default()
            .with("DATABASE_URL", "mysql://x")
            .with("BIND_ADDR", "not-an-address")
            .with("DATABASE_MAX_CONNECTIONS", "0")
            .with("MAX_BODY_BYTES", "lots")
            .with("LOG_FORMAT", "xml")
            .with("DATABASE_MIGRATE_ON_START", "maybe")
            .with(
                "CORS_ALLOWED_ORIGINS",
                "https://ok.example,*,https://a.example/path",
            );
        let err = Config::load(&source).unwrap_err();
        assert_eq!(err.0.len(), 8, "{err}");
    }

    #[test]
    fn auth_is_optional_and_off_by_default() {
        let config = Config::load(&TestSource::default().with("DATABASE_URL", URL)).unwrap();
        assert!(config.auth.is_none());
    }

    #[test]
    fn auth_defaults_derive_from_the_issuer() {
        let source = TestSource::default()
            .with("DATABASE_URL", URL)
            .with("AUTH_ISSUER", "https://id.example.com/auth/v1/");
        let auth = Config::load(&source).unwrap().auth.unwrap();
        assert_eq!(auth.issuer, "https://id.example.com/auth/v1");
        assert_eq!(auth.audience, "fedifinance-api");
        assert_eq!(auth.jwks_url, None, "keys are found through discovery");
        assert_eq!(auth.service_url, "https://id.example.com/auth/v1");
        assert_eq!(auth.jwks_cache, Duration::from_secs(3600));
        assert_eq!(auth.jwks_min_refresh, Duration::from_secs(30));
        assert_eq!(auth.leeway, Duration::from_secs(30));
    }

    #[test]
    fn auth_issuer_must_use_tls_except_on_localhost() {
        for (issuer, valid) in [
            ("https://id.example.com/auth/v1", true),
            ("http://localhost:8081/auth/v1", true),
            ("http://127.0.0.1:8081/auth/v1", true),
            ("http://[::1]:8081/auth/v1", true),
            ("http://id.example.com/auth/v1", false),
            ("http://localhost.evil.example/auth/v1", false),
            ("https://", false),
            ("id.example.com", false),
        ] {
            let source = TestSource::default()
                .with("DATABASE_URL", URL)
                .with("AUTH_ISSUER", issuer);
            assert_eq!(Config::load(&source).is_ok(), valid, "{issuer}");
        }
    }

    #[test]
    fn invalid_auth_settings_are_reported() {
        let source = TestSource::default()
            .with("DATABASE_URL", URL)
            .with("AUTH_ISSUER", "https://id.example.com/auth/v1")
            .with("AUTH_JWKS_URL", "ftp://keys")
            .with("AUTH_JWKS_CACHE_SECS", "0")
            .with("AUTH_LEEWAY_SECS", "3600");
        let err = Config::load(&source).unwrap_err();
        assert_eq!(err.0.len(), 3, "{err}");
    }

    #[test]
    fn service_url_and_admin_url_default_to_the_issuer_and_can_be_overridden() {
        let source = TestSource::default()
            .with("DATABASE_URL", URL)
            .with("AUTH_ISSUER", "https://acme.example.com/auth/v1/");
        let auth = Config::load(&source).unwrap().auth.unwrap();
        assert_eq!(auth.issuer, "https://acme.example.com/auth/v1");
        assert_eq!(auth.jwks_url, None);
        assert_eq!(auth.service_url, "https://acme.example.com/auth/v1");
        assert_eq!(auth.admin_url, "https://acme.example.com/auth/v1");

        let source = source.with("AUTH_SERVICE_URL", "http://rauthy:8080/auth/v1/");
        let auth = Config::load(&source).unwrap().auth.unwrap();
        assert_eq!(auth.service_url, "http://rauthy:8080/auth/v1");
        assert_eq!(auth.admin_url, "http://rauthy:8080/auth/v1");

        let source = source.with("AUTH_ADMIN_URL", "http://admin:8080/auth/v1");
        let auth = Config::load(&source).unwrap().auth.unwrap();
        assert_eq!(auth.admin_url, "http://admin:8080/auth/v1");

        let err = Config::load(&source.with("AUTH_ADMIN_URL", "ftp://x")).unwrap_err();
        assert!(err.to_string().contains("AUTH_ADMIN_URL"), "{err}");
    }

    fn with_issuer() -> TestSource {
        TestSource::default()
            .with("DATABASE_URL", URL)
            .with("AUTH_ISSUER", "https://id.example.com/auth/v1")
    }

    #[test]
    fn admin_api_key_is_split_into_name_and_secret_and_hidden() {
        assert!(
            Config::load(&with_issuer())
                .unwrap()
                .auth
                .unwrap()
                .admin_api_key
                .is_none()
        );

        let source = with_issuer().with("AUTH_ADMIN_API_KEY", "fedifinance-backend$s3cret");
        let key = Config::load(&source)
            .unwrap()
            .auth
            .unwrap()
            .admin_api_key
            .unwrap();
        assert_eq!(key.name, "fedifinance-backend");
        assert_eq!(key.secret.expose(), "s3cret");
        assert!(!format!("{key:?}").contains("s3cret"));

        let source = with_issuer()
            .with("AUTH_ADMIN_API_KEY_FILE", "/run/secrets/key")
            .with_file("/run/secrets/key", "name$secret\n");
        let key = Config::load(&source)
            .unwrap()
            .auth
            .unwrap()
            .admin_api_key
            .unwrap();
        assert_eq!((key.name.as_str(), key.secret.expose()), ("name", "secret"));

        for invalid in ["nosecret", "$secret", "name$"] {
            let err = Config::load(&with_issuer().with("AUTH_ADMIN_API_KEY", invalid)).unwrap_err();
            assert!(
                err.to_string().contains("<name>$<secret>"),
                "{invalid}: {err}"
            );
        }
    }

    #[test]
    fn client_roles_default_to_the_ai_service_account() {
        let auth = Config::load(&with_issuer()).unwrap().auth.unwrap();
        assert_eq!(
            auth.client_roles,
            vec![("fedifinance-ai".to_owned(), vec!["ai-service".to_owned()])]
        );

        let source = with_issuer().with("AUTH_CLIENT_ROLES", "a=reader+clerk, b=owner");
        let auth = Config::load(&source).unwrap().auth.unwrap();
        assert_eq!(
            auth.client_roles,
            vec![
                (
                    "a".to_owned(),
                    vec!["reader".to_owned(), "clerk".to_owned()]
                ),
                ("b".to_owned(), vec!["owner".to_owned()]),
            ]
        );

        let auth = Config::load(&with_issuer().with("AUTH_CLIENT_ROLES", ""))
            .unwrap()
            .auth
            .unwrap();
        assert!(auth.client_roles.is_empty(), "an empty value means none");

        for invalid in ["nope", "a=", "=reader"] {
            let err = Config::load(&with_issuer().with("AUTH_CLIENT_ROLES", invalid)).unwrap_err();
            assert!(
                err.to_string().contains("AUTH_CLIENT_ROLES"),
                "{invalid}: {err}"
            );
        }
    }

    #[test]
    fn outbound_services_are_optional_and_validated() {
        let outbound = Config::load(&with_issuer()).unwrap().outbound;
        assert!(outbound.ai_gateway.is_none() && outbound.pdfcraft.is_none());

        let source = with_issuer()
            .with("AI_GATEWAY_URL", "http://ai-gateway:8000/")
            .with("AI_GATEWAY_CLIENT_ID", "fedifinance-backend-ai")
            .with("AI_GATEWAY_CLIENT_SECRET", "x")
            .with("PDFCRAFT_URL", "http://pdfcraft:3000")
            .with("PDFCRAFT_TOKEN", "token");
        let outbound = Config::load(&source).unwrap().outbound;
        assert_eq!(outbound.ai_gateway.unwrap().url, "http://ai-gateway:8000");
        assert_eq!(outbound.pdfcraft.unwrap().token.expose(), "token");
        assert!(outbound.vies_url.is_none());

        let source = with_issuer().with("VIES_URL", "https://vies.example/check");
        let outbound = Config::load(&source).unwrap().outbound;
        assert_eq!(
            outbound.vies_url.as_deref(),
            Some("https://vies.example/check")
        );
        let err = Config::load(&with_issuer().with("VIES_URL", "ftp://x")).unwrap_err();
        assert!(err.to_string().contains("VIES_URL"), "{err}");

        let err = Config::load(
            &TestSource::default()
                .with("DATABASE_URL", URL)
                .with("PDFCRAFT_URL", "http://p"),
        )
        .unwrap_err();
        assert!(err.to_string().contains("PDFCRAFT_TOKEN"), "{err}");
        let err = Config::load(
            &TestSource::default()
                .with("DATABASE_URL", URL)
                .with("AI_GATEWAY_URL", "http://a")
                .with("AI_GATEWAY_CLIENT_ID", "c")
                .with("AI_GATEWAY_CLIENT_SECRET", "x"),
        )
        .unwrap_err();
        assert!(err.to_string().contains("AUTH_ISSUER"), "{err}");
    }

    #[test]
    fn valid_overrides_are_applied() {
        let source = TestSource::default()
            .with("DATABASE_URL", URL)
            .with("BIND_ADDR", "127.0.0.1:9090")
            .with("DATABASE_MAX_CONNECTIONS", "3")
            .with("DATABASE_MIGRATE_ON_START", "true")
            .with("LOG_FORMAT", "text")
            .with("JOBS_WORKER_ENABLED", "false")
            .with(
                "CORS_ALLOWED_ORIGINS",
                "http://localhost:5173, https://app.example.com",
            );
        let config = Config::load(&source).unwrap();
        assert_eq!(config.http.bind_addr.port(), 9090);
        assert_eq!(config.database.max_connections, 3);
        assert!(config.database.migrate_on_start);
        assert!(!config.jobs.worker_enabled);
        assert_eq!(config.log.format, LogFormat::Text);
        assert_eq!(
            config.http.cors_allowed_origins,
            ["http://localhost:5173", "https://app.example.com"]
        );
    }

    #[test]
    fn mail_is_optional_and_validated() {
        let base = || TestSource::default().with("DATABASE_URL", URL);
        assert!(Config::load(&base()).unwrap().mail.is_none());

        let source = base()
            .with("SMTP_HOST", "smtp.example.com")
            .with("SMTP_FROM", "invoices@f1.com");
        let mail = Config::load(&source).unwrap().mail.unwrap();
        assert_eq!((mail.port, mail.tls), (587, SmtpTls::StartTls));
        assert!(mail.credentials.is_none());

        let source = base()
            .with("SMTP_HOST", "smtp.example.com")
            .with("SMTP_FROM", "invoices@f1.com")
            .with("SMTP_TLS", "TLS")
            .with("SMTP_USERNAME", "user")
            .with("SMTP_PASSWORD", "secret");
        let mail = Config::load(&source).unwrap().mail.unwrap();
        assert_eq!((mail.port, mail.tls), (465, SmtpTls::Tls));
        assert_eq!(mail.credentials.unwrap().1.expose(), "secret");

        for (name, value) in [
            ("SMTP_TLS", "sometimes"),
            ("SMTP_PORT", "http"),
            ("SMTP_FROM", "not an address"),
            ("SMTP_USERNAME", "user"),
        ] {
            let source = base()
                .with("SMTP_HOST", "smtp.example.com")
                .with("SMTP_FROM", "invoices@f1.com")
                .with(name, value);
            let err = Config::load(&source).unwrap_err();
            assert!(err.to_string().contains(name), "{name}: {err}");
        }
        // The sender address is required once the host is set; without a host the settings are ignored.
        let err = Config::load(&base().with("SMTP_HOST", "smtp.example.com")).unwrap_err();
        assert!(err.to_string().contains("SMTP_FROM"), "{err}");
        assert!(
            Config::load(&base().with("SMTP_TLS", "sometimes"))
                .unwrap()
                .mail
                .is_none()
        );
    }

    #[test]
    fn federation_is_optional_and_validated() {
        let base = || TestSource::default().with("DATABASE_URL", URL);
        assert!(Config::load(&base()).unwrap().federation.is_none());

        let source = base()
            .with("FEDERATION_DOMAIN", " F1.com ")
            .with("FEDERATION_KEY_ENCRYPTION_KEY", KEK);
        let federation = Config::load(&source).unwrap().federation.unwrap();
        assert_eq!(federation.domain.as_str(), "f1.com");
        assert!(!federation.allow_insecure_http);
        assert_eq!(federation.cache, Duration::from_secs(3600));

        let source = base()
            .with("FEDERATION_DOMAIN", "localhost:8080")
            .with("FEDERATION_KEY_ENCRYPTION_KEY", KEK)
            .with("FEDERATION_ALLOW_INSECURE_HTTP", "true")
            .with("FEDERATION_CACHE_SECS", "0");
        let federation = Config::load(&source).unwrap().federation.unwrap();
        assert!(federation.allow_insecure_http);
        assert_eq!(federation.cache, Duration::ZERO);

        for (name, value) in [
            ("FEDERATION_DOMAIN", "https://f1.com"),
            ("FEDERATION_CACHE_SECS", "86401"),
            ("FEDERATION_ALLOW_INSECURE_HTTP", "maybe"),
        ] {
            let source = base()
                .with("FEDERATION_DOMAIN", "f1.com")
                .with("FEDERATION_KEY_ENCRYPTION_KEY", KEK)
                .with(name, value);
            let err = Config::load(&source).unwrap_err();
            assert!(err.to_string().contains(name), "{name}: {err}");
        }
        // The key that encrypts the private keys is required, must have 32 bytes and may come from a file.
        let domain = || base().with("FEDERATION_DOMAIN", "f1.com");
        let err = Config::load(&domain()).unwrap_err();
        assert!(
            err.to_string().contains("FEDERATION_KEY_ENCRYPTION_KEY"),
            "{err}"
        );
        for bad in ["abc", &KEK[..62], &"zz".repeat(32)] {
            let err =
                Config::load(&domain().with("FEDERATION_KEY_ENCRYPTION_KEY", bad)).unwrap_err();
            assert!(err.to_string().contains("64 hexadecimal"), "{bad}: {err}");
        }
        let source = domain()
            .with("FEDERATION_KEY_ENCRYPTION_KEY_FILE", "/run/secrets/kek")
            .with_file("/run/secrets/kek", &format!("{KEK}\n"));
        let federation = Config::load(&source).unwrap().federation.unwrap();
        assert_eq!(federation.key_encryption_key.expose(), KEK);
        assert_eq!(
            parse_key_encryption_key(KEK).unwrap()[..3],
            [0x00, 0x01, 0x02]
        );
        assert!(!format!("{federation:?}").contains(KEK));
        // Without a domain the other settings are ignored, like the S3 settings without an endpoint.
        let source = base().with("FEDERATION_CACHE_SECS", "x");
        assert!(Config::load(&source).unwrap().federation.is_none());
    }

    #[test]
    fn debug_output_does_not_leak_the_secret() {
        let config = Config::load(&TestSource::default().with("DATABASE_URL", URL)).unwrap();
        assert!(!format!("{config:?}").contains("pw@db"));
    }
}
