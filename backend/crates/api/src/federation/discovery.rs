//! The discovery client (E05-03): finds the instance behind a domain. Given `f1.com` it asks NodeInfo whether
//! FediFinance runs there, WebFinger for the actor, and fetches and checks the actor document. The result is cached.
//!
//! Everything must come from the domain that was asked for: the links in NodeInfo and WebFinger and the actor `id`,
//! inbox and outbox have to lie on its origin. Otherwise a server could present the actor of somebody else, or send
//! this server to arbitrary addresses. Redirects are not followed (see `auth::http`).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use fedifinance_federation::{
    Actor, Domain, Error, Scheme,
    actor::MEDIA_TYPE as ACTOR_MEDIA_TYPE,
    domain::is_on_origin,
    nodeinfo::{self, NodeInfo, Software},
    webfinger::{self, Jrd},
};
use serde::de::DeserializeOwned;

use super::guard::{Guard, GuardError};
use crate::auth::http::{HttpClient, Method, percent_encode};

/// Discovery documents are small; a larger answer is not one.
const MAX_DOCUMENT_BYTES: u64 = 256 * 1024;
/// Upper bound of the cache, so that lookups of many domains cannot use up the memory.
const MAX_CACHED: usize = 1024;

#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// The domain is no valid domain, or the instance answered something that violates the specification.
    #[error(transparent)]
    Invalid(#[from] Error),
    /// The instance could not be reached, or it answered with an error status.
    #[error("{0}")]
    Unreachable(String),
    /// The domain is on the blocklist (E05-10).
    #[error("the domain `{0}` is blocked")]
    Blocked(String),
    /// Too many lookups; retry after the given number of seconds (E05-10).
    #[error("too many lookups, retry in {0} seconds")]
    RateLimited(u64),
}

impl From<GuardError> for DiscoveryError {
    fn from(error: GuardError) -> Self {
        match error {
            GuardError::Blocked { domain } => Self::Blocked(domain),
            GuardError::RateLimited(seconds) => Self::RateLimited(seconds),
            GuardError::Unavailable(reason) => Self::Unreachable(reason),
        }
    }
}

/// What discovery found out about the instance behind a domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteInstance {
    pub domain: Domain,
    pub software: Software,
    /// Version of the vocabulary the instance implements, if it says so.
    pub vocabulary_version: Option<String>,
    /// The actor of the instance with the company data released to us.
    pub actor: Actor,
}

struct Cached {
    instance: RemoteInstance,
    expires: Instant,
}

pub struct Discovery {
    http: HttpClient,
    scheme: Scheme,
    /// Accept IP addresses as domains (local tests and the dev stack only).
    allow_ip_literals: bool,
    /// Longest time an instance is cached; shorter if the instance asks for it (`Cache-Control`).
    max_age: Duration,
    cache: Mutex<HashMap<Domain, Cached>>,
    /// Blocklist and rate limits; without it everybody may be looked up (unit tests).
    guard: Option<Arc<Guard>>,
}

impl Discovery {
    pub fn new(
        http: HttpClient,
        scheme: Scheme,
        allow_ip_literals: bool,
        max_age: Duration,
    ) -> Self {
        Self {
            http,
            scheme,
            allow_ip_literals,
            max_age,
            cache: Mutex::default(),
            guard: None,
        }
    }

    /// Refuses blocked domains and limits the lookups (E05-10).
    pub fn with_guard(mut self, guard: Arc<Guard>) -> Self {
        self.guard = Some(guard);
        self
    }

    /// The instance behind `domain`, from the cache if it is still valid.
    pub async fn resolve(&self, domain: &str) -> Result<RemoteInstance, DiscoveryError> {
        let domain = self.parse(domain)?;
        self.check_blocked(&domain).await?;
        if let Some(instance) = self.cached(&domain) {
            return Ok(instance);
        }
        self.limit(&domain)?;
        self.load(domain).await
    }

    /// Like [`resolve`](Self::resolve), but always asks the instance and replaces the cached answer (e.g. after the
    /// partner reported a change).
    pub async fn refresh(&self, domain: &str) -> Result<RemoteInstance, DiscoveryError> {
        let domain = self.parse(domain)?;
        self.check_blocked(&domain).await?;
        self.limit(&domain)?;
        self.load(domain).await
    }

    /// The domain, if it can be the name of a server on the public internet. Insecure mode (local tests and the
    /// dev stack) also accepts `localhost` and IP addresses.
    fn parse(&self, domain: &str) -> Result<Domain, DiscoveryError> {
        let domain = Domain::parse(domain)?;
        if !self.allow_ip_literals {
            domain.check_public()?;
        }
        Ok(domain)
    }

    async fn check_blocked(&self, domain: &Domain) -> Result<(), DiscoveryError> {
        match &self.guard {
            Some(guard) => Ok(guard.check_blocked(domain).await?),
            None => Ok(()),
        }
    }

    fn limit(&self, domain: &Domain) -> Result<(), DiscoveryError> {
        match &self.guard {
            Some(guard) => Ok(guard.limit_discovery(domain)?),
            None => Ok(()),
        }
    }

    fn cached(&self, domain: &Domain) -> Option<RemoteInstance> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        match cache.get(domain) {
            Some(entry) if entry.expires > Instant::now() => Some(entry.instance.clone()),
            Some(_) => {
                cache.remove(domain);
                None
            }
            None => None,
        }
    }

    fn store(&self, instance: &RemoteInstance, ttl: Duration) {
        if ttl.is_zero() {
            return;
        }
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if cache.len() >= MAX_CACHED && !cache.contains_key(&instance.domain) {
            cache.retain(|_, entry| entry.expires > now);
            if cache.len() >= MAX_CACHED
                && let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, entry)| entry.expires)
                    .map(|(domain, _)| domain.clone())
            {
                cache.remove(&oldest);
            }
        }
        cache.insert(
            instance.domain.clone(),
            Cached {
                instance: instance.clone(),
                expires: now + ttl,
            },
        );
    }

    async fn load(&self, domain: Domain) -> Result<RemoteInstance, DiscoveryError> {
        let origin = domain.origin(self.scheme);

        let (links, _): (nodeinfo::Links, _) = self
            .get(
                &format!("{origin}/.well-known/nodeinfo"),
                "application/json",
            )
            .await?;
        let href = links
            .href()
            .ok_or_else(|| invalid("nodeinfo: no link to a NodeInfo document"))?;
        require_on_origin("nodeinfo", href, &origin)?;
        let (info, _): (NodeInfo, _) = self.get(href, "application/json").await?;
        if !info.is_fedifinance() {
            return Err(invalid(format!(
                "nodeinfo: {domain} does not run FediFinance (found `{}`)",
                info.software.name
            )));
        }

        let resource = webfinger::acct(&domain);
        let (jrd, _): (Jrd, _) = self
            .get(
                &format!(
                    "{origin}/.well-known/webfinger?resource={}",
                    percent_encode(&resource)
                ),
                webfinger::MEDIA_TYPE,
            )
            .await?;
        if !jrd.subject.eq_ignore_ascii_case(&resource) {
            return Err(invalid(format!(
                "webfinger: the subject must be {resource}, got {}",
                jrd.subject
            )));
        }
        let actor_url = jrd
            .actor_url()
            .ok_or_else(|| invalid("webfinger: no `self` link to an actor"))?;
        require_on_origin("webfinger", actor_url, &origin)?;

        let (actor, cache_control): (Actor, _) = self.get(actor_url, ACTOR_MEDIA_TYPE).await?;
        actor.validate(actor_url, &origin)?;

        let instance = RemoteInstance {
            domain,
            vocabulary_version: info.vocabulary_version().map(str::to_owned),
            software: info.software,
            actor,
        };
        self.store(&instance, ttl(cache_control.as_deref(), self.max_age));
        Ok(instance)
    }

    /// Fetches a JSON document; returns it and the `Cache-Control` header of the answer.
    async fn get<T: DeserializeOwned>(
        &self,
        url: &str,
        accept: &str,
    ) -> Result<(T, Option<String>), DiscoveryError> {
        let response = self
            .http
            .exchange(
                Method::Get,
                url.to_owned(),
                vec![("accept".to_owned(), accept.to_owned())],
                Vec::new(),
                MAX_DOCUMENT_BYTES,
            )
            .await
            .map_err(DiscoveryError::Unreachable)?;
        if response.status != 200 {
            return Err(DiscoveryError::Unreachable(format!(
                "{url} answered with status {}",
                response.status
            )));
        }
        let document = serde_json::from_slice(&response.body)
            .map_err(|error| invalid(format!("{url}: {error}")))?;
        Ok((document, response.cache_control))
    }
}

fn invalid(reason: impl Into<String>) -> DiscoveryError {
    Error::InvalidDocument(reason.into()).into()
}

fn require_on_origin(document: &str, url: &str, origin: &str) -> Result<(), DiscoveryError> {
    if is_on_origin(url, origin) {
        Ok(())
    } else {
        Err(invalid(format!("{document}: {url} must be on {origin}")))
    }
}

/// How long an answer may be cached: what the server allows with `Cache-Control: max-age`, at most `max`; nothing
/// if it forbids caching.
fn ttl(cache_control: Option<&str>, max: Duration) -> Duration {
    let Some(header) = cache_control else {
        return max;
    };
    let mut max_age = None;
    for directive in header.split(',').map(|d| d.trim().to_ascii_lowercase()) {
        if matches!(directive.as_str(), "no-store" | "no-cache" | "private") {
            return Duration::ZERO;
        }
        if let Some(seconds) = directive.strip_prefix("max-age=") {
            max_age = seconds
                .trim_matches('"')
                .parse()
                .ok()
                .map(Duration::from_secs);
        }
    }
    max_age.map_or(max, |max_age| max_age.min(max))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn the_ttl_follows_the_server_but_never_exceeds_the_limit() {
        assert_eq!(ttl(None, HOUR), HOUR);
        assert_eq!(
            ttl(Some("public, max-age=60"), HOUR),
            Duration::from_secs(60)
        );
        assert_eq!(ttl(Some("max-age=999999"), HOUR), HOUR);
        assert_eq!(ttl(Some("public"), HOUR), HOUR);
        assert_eq!(ttl(Some("max-age=soon"), HOUR), HOUR);
        assert_eq!(ttl(Some("max-age=0"), HOUR), Duration::ZERO);
        for forbidden in ["no-store", "no-cache, max-age=60", "private, max-age=60"] {
            assert_eq!(ttl(Some(forbidden), HOUR), Duration::ZERO, "{forbidden}");
        }
    }

    #[test]
    fn ip_addresses_are_only_domains_in_insecure_mode() {
        let strict = Discovery::new(HttpClient::new(), Scheme::Https, false, HOUR);
        assert!(strict.parse("127.0.0.1:8080").is_err());
        assert!(strict.parse("f1.com").is_ok());
        for private in ["localhost:8080", "db.internal", "intranet", "10.0.0.1"] {
            assert!(strict.parse(private).is_err(), "{private}");
        }
        let local = Discovery::new(HttpClient::new(), Scheme::Http, true, HOUR);
        assert!(local.parse("127.0.0.1:8080").is_ok());
        assert!(local.parse("localhost:8080").is_ok());
    }
}
