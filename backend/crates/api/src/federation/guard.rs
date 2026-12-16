//! What protects this instance from the instances it talks to (E05-10): the blocklist and the rate limits. The rules
//! themselves are in `fedifinance_federation::security`; the guard applies them with the stored blocklist. One guard is
//! shared by the discovery client, the inbox and the outbound requests, so every way to or from a partner passes it.
//!
//! The limits are kept in memory, per replica. They bound what a single partner (or somebody who pretends to be one)
//! can make this instance do; flooding from the network is a matter for the ingress (`docs/federation.md`).

use std::time::Duration;

use fedifinance_federation::{
    Domain,
    security::{RateLimit, RateLimiter, block_candidates},
};
use fedifinance_infra::federation_blocks::FederationBlocks;

/// Number of different keys one limiter remembers.
const MAX_KEYS: usize = 4096;

/// The limits of the federation. The defaults suit an instance with some hundred partners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Verified requests per sender domain to `POST /inbox` and the signed `GET`s.
    pub inbound: RateLimit,
    /// Requests per partner domain this instance sends (deliveries, signed fetches).
    pub outbound: RateLimit,
    /// Discovery lookups (several requests each) per domain; a cached answer costs nothing.
    pub discovery: RateLimit,
    /// Discovery lookups of all domains together.
    pub discovery_total: RateLimit,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            inbound: RateLimit::per_minute(120),
            outbound: RateLimit::per_minute(120),
            discovery: RateLimit::per_minute(10),
            discovery_total: RateLimit::per_minute(300),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum GuardError {
    /// The domain is on the blocklist.
    #[error("the domain `{domain}` is blocked")]
    Blocked { domain: String },
    /// A limit is used up; retry after the given number of seconds.
    #[error("rate limit exceeded, retry in {0} seconds")]
    RateLimited(u64),
    /// The blocklist could not be read. The guard fails closed.
    #[error("the blocklist is not available: {0}")]
    Unavailable(String),
}

pub struct Guard {
    blocks: FederationBlocks,
    inbound: RateLimiter,
    outbound: RateLimiter,
    discovery: RateLimiter,
    discovery_total: RateLimiter,
}

impl Guard {
    pub fn new(blocks: FederationBlocks, limits: Limits) -> Self {
        Self {
            blocks,
            inbound: RateLimiter::new(limits.inbound, MAX_KEYS),
            outbound: RateLimiter::new(limits.outbound, MAX_KEYS),
            discovery: RateLimiter::new(limits.discovery, MAX_KEYS),
            discovery_total: RateLimiter::new(limits.discovery_total, 1),
        }
    }

    /// Fails if `domain` or one of its parent domains is blocked.
    pub async fn check_blocked(&self, domain: &Domain) -> Result<(), GuardError> {
        match self.blocks.find(&block_candidates(domain)).await {
            Ok(None) => Ok(()),
            Ok(Some(block)) => {
                tracing::warn!(%domain, block = %block.domain, "federation: the domain is blocked");
                Err(GuardError::Blocked {
                    domain: block.domain,
                })
            }
            Err(error) => Err(GuardError::Unavailable(error.to_string())),
        }
    }

    /// Counts a request that `domain` made to this instance.
    pub fn limit_inbound(&self, domain: &Domain) -> Result<(), GuardError> {
        limited(&self.inbound, domain.as_str())
    }

    /// Counts a request that this instance makes to `domain`.
    pub fn limit_outbound(&self, domain: &Domain) -> Result<(), GuardError> {
        limited(&self.outbound, domain.as_str())
    }

    /// Counts a discovery lookup of `domain`, for the domain and for all domains together.
    pub fn limit_discovery(&self, domain: &Domain) -> Result<(), GuardError> {
        limited(&self.discovery, domain.as_str())?;
        limited(&self.discovery_total, "")
    }
}

fn limited(limiter: &RateLimiter, key: &str) -> Result<(), GuardError> {
    limiter
        .check(key)
        .map_err(|wait| GuardError::RateLimited(seconds(wait)))
}

/// The wait rounded up to whole seconds, as `Retry-After` has them.
fn seconds(wait: Duration) -> u64 {
    wait.as_secs() + u64::from(wait.subsec_nanos() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_is_rounded_up() {
        assert_eq!(seconds(Duration::from_millis(1)), 1);
        assert_eq!(seconds(Duration::from_secs(20)), 20);
        assert_eq!(seconds(Duration::from_millis(20_001)), 21);
    }
}
