//! Typed 12-factor configuration (E01-03).
//!
//! All settings come from environment variables prefixed with `FEDIFINANCE_`. Secrets can alternatively be
//! provided as files by appending `_FILE` to the variable name (e.g. `FEDIFINANCE_DATABASE_URL_FILE`, as used by
//! Kubernetes secret volumes). The configuration is validated completely at startup; all problems are reported at once.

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

/// Validation of access tokens issued by the tenant's Keycloak realm (E02-03).
#[derive(Debug, Clone)]
pub struct AuthConfig {
    /// Issuer of the tenant's realm (`https://<keycloak>/realms/<tenant>`). Tokens of any other issuer, i.e. of
    /// another tenant's realm, are rejected, which binds the server to its tenant.
    pub issuer: String,
    /// Audience the access token must contain (the API client in Keycloak).
    pub audience: String,
    /// Where the signing keys are fetched from; defaults to the realm's JWKS endpoint. May point to an internal
    /// address of the Keycloak service.
    pub jwks_url: String,
    /// Maximum age of the cached signing keys.
    pub jwks_cache: Duration,
    /// Minimum time between two key fetches (protects Keycloak from tokens with unknown key ids).
    pub jwks_min_refresh: Duration,
    /// Tolerated clock difference when checking `exp` and `nbf`.
    pub leeway: Duration,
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
        let jwks_url = self
            .string("AUTH_JWKS_URL")
            .unwrap_or_else(|| format!("{issuer}/protocol/openid-connect/certs"));
        if !(jwks_url.starts_with("https://") || jwks_url.starts_with("http://")) {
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
        Some(AuthConfig {
            issuer,
            audience,
            jwks_url,
            jwks_cache: Duration::from_secs(jwks_cache_secs),
            jwks_min_refresh: Duration::from_secs(jwks_min_refresh_secs),
            leeway: Duration::from_secs(leeway_secs),
        })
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
            .with("AUTH_ISSUER", "https://id.example.com/realms/acme/");
        let auth = Config::load(&source).unwrap().auth.unwrap();
        assert_eq!(auth.issuer, "https://id.example.com/realms/acme");
        assert_eq!(auth.audience, "fedifinance-api");
        assert_eq!(
            auth.jwks_url,
            "https://id.example.com/realms/acme/protocol/openid-connect/certs"
        );
        assert_eq!(auth.jwks_cache, Duration::from_secs(3600));
        assert_eq!(auth.jwks_min_refresh, Duration::from_secs(30));
        assert_eq!(auth.leeway, Duration::from_secs(30));
    }

    #[test]
    fn auth_issuer_must_use_tls_except_on_localhost() {
        for (issuer, valid) in [
            ("https://id.example.com/realms/a", true),
            ("http://localhost:8081/realms/dev", true),
            ("http://127.0.0.1:8081/realms/dev", true),
            ("http://[::1]:8081/realms/dev", true),
            ("http://id.example.com/realms/a", false),
            ("http://localhost.evil.example/realms/a", false),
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
            .with("AUTH_ISSUER", "https://id.example.com/realms/a")
            .with("AUTH_JWKS_URL", "ftp://keys")
            .with("AUTH_JWKS_CACHE_SECS", "0")
            .with("AUTH_LEEWAY_SECS", "3600");
        let err = Config::load(&source).unwrap_err();
        assert_eq!(err.0.len(), 3, "{err}");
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
    fn debug_output_does_not_leak_the_secret() {
        let config = Config::load(&TestSource::default().with("DATABASE_URL", URL)).unwrap();
        assert!(!format!("{config:?}").contains("pw@db"));
    }
}
