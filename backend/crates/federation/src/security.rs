//! Rules that protect an instance from the instances it talks to (E05-10): which network addresses it may connect to
//! (SSRF), which blocked domains it refuses, and rate limits. The module does no I/O; the backend applies the rules
//! when it resolves names, accepts requests and sends them (docs/federation.md, "Sicherheit").

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::Domain;

/// Whether `ip` is an address on the public internet. Everything else (loopback, private networks, link-local
/// addresses like the cloud metadata service `169.254.169.254`, carrier-grade NAT, documentation and benchmarking
/// ranges, multicast, unique-local IPv6, …) is where a server in a cluster must never be sent by a partner.
/// IPv4 addresses embedded in IPv6 (`::ffff:a.b.c.d`, NAT64, 6to4) are judged by the IPv4 address they carry.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        // "this network", 0.0.0.0/8
        || a == 0
        // shared address space (carrier-grade NAT), 100.64.0.0/10
        || (a == 100 && b & 0xc0 == 64)
        // IETF protocol assignments, 192.0.0.0/24
        || (a == 192 && b == 0 && c == 0)
        // deprecated 6to4 relay anycast, 192.88.99.0/24
        || (a == 192 && b == 88 && c == 99)
        // benchmarking, 198.18.0.0/15
        || (a == 198 && b & 0xfe == 18)
        // reserved, 240.0.0.0/4
        || a >= 240)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(embedded) = ip.to_ipv4_mapped() {
        return is_public_v4(embedded);
    }
    let [s0, s1, s2, s3, s4, s5, s6, s7] = ip.segments();
    let embedded = |high: u16, low: u16| Ipv4Addr::from(u32::from(high) << 16 | u32::from(low));
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
        return false;
    }
    // NAT64 (RFC 6052): the server behind it is the IPv4 address in the last 32 bits.
    if (s0, s1, s2, s3, s4, s5) == (0x64, 0xff9b, 0, 0, 0, 0) {
        return is_public_v4(embedded(s6, s7));
    }
    // 6to4 (RFC 3056): the IPv4 address follows the prefix.
    if s0 == 0x2002 {
        return is_public_v4(embedded(s1, s2));
    }
    // Only global unicast (2000::/3) is the internet; this excludes the unspecified/compatible ::/96, discard
    // 100::/64, unique-local fc00::/7, link-local fe80::/10 and site-local fec0::/10 at once.
    if s0 & 0xe000 != 0x2000 {
        return false;
    }
    !(
        // IETF protocol assignments 2001::/23 (Teredo, benchmarking, ORCHID, …)
        (s0 == 0x2001 && s1 < 0x0200)
        // documentation 2001:db8::/32 and 3fff::/20
        || (s0 == 0x2001 && s1 == 0x0db8)
        || (s0 == 0x3fff && s1 < 0x1000)
    )
}

/// Keeps the addresses on the public internet.
pub fn public_addresses<I: IntoIterator<Item = std::net::SocketAddr>>(
    addresses: I,
) -> Vec<std::net::SocketAddr> {
    addresses
        .into_iter()
        .filter(|address| is_public_ip(address.ip()))
        .collect()
}

/// The entries of a blocklist that block `domain`: the domain itself (with and without port) and all its parent
/// domains, so that blocking `evil.example` also blocks `shop.evil.example`.
pub fn block_candidates(domain: &Domain) -> Vec<String> {
    let mut candidates = vec![domain.as_str().to_owned()];
    if domain.host() != domain.as_str() {
        candidates.push(domain.host().to_owned());
    }
    if !domain.is_ip_literal() {
        let mut rest = domain.host();
        while let Some((_, parent)) = rest.split_once('.') {
            candidates.push(parent.to_owned());
            rest = parent;
        }
    }
    candidates
}

/// How many requests are allowed: `burst` at once, and `burst` per `window` in the long run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    pub burst: u32,
    pub window: Duration,
}

impl RateLimit {
    pub const fn per_minute(requests: u32) -> Self {
        Self {
            burst: requests,
            window: Duration::from_secs(60),
        }
    }
}

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    updated: Instant,
}

/// A token bucket per key (e.g. a domain), kept in memory (each replica counts for itself). The number of keys is
/// bounded, so that requests with many different keys cannot use up the memory; the least recently used keys go
/// first.
#[derive(Debug)]
pub struct RateLimiter {
    limit: RateLimit,
    max_keys: usize,
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl RateLimiter {
    pub fn new(limit: RateLimit, max_keys: usize) -> Self {
        Self {
            limit: RateLimit {
                burst: limit.burst.max(1),
                window: limit.window.max(Duration::from_millis(1)),
            },
            max_keys: max_keys.max(1),
            buckets: Mutex::default(),
        }
    }

    /// Takes one request of `key` at time `now`. If the limit is used up, the error says how long to wait.
    pub fn check_at(&self, key: &str, now: Instant) -> Result<(), Duration> {
        let capacity = f64::from(self.limit.burst);
        let rate = capacity / self.limit.window.as_secs_f64();
        let refilled = |bucket: &Bucket| {
            let elapsed = now.saturating_duration_since(bucket.updated).as_secs_f64();
            (bucket.tokens + elapsed * rate).min(capacity)
        };
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if !buckets.contains_key(key) && buckets.len() >= self.max_keys {
            // Buckets that are full again hold no information; if there are none, the least recently used goes.
            buckets.retain(|_, bucket| refilled(bucket) < capacity);
            if buckets.len() >= self.max_keys
                && let Some(oldest) = buckets
                    .iter()
                    .min_by_key(|(_, bucket)| bucket.updated)
                    .map(|(key, _)| key.clone())
            {
                buckets.remove(&oldest);
            }
        }
        let bucket = buckets.entry(key.to_owned()).or_insert(Bucket {
            tokens: capacity,
            updated: now,
        });
        let tokens = refilled(bucket);
        bucket.updated = now.max(bucket.updated);
        if tokens >= 1.0 {
            bucket.tokens = tokens - 1.0;
            Ok(())
        } else {
            bucket.tokens = tokens;
            Err(Duration::from_secs_f64((1.0 - tokens) / rate))
        }
    }

    /// [`check_at`](Self::check_at) now.
    pub fn check(&self, key: &str) -> Result<(), Duration> {
        self.check_at(key, Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn public_addresses_are_the_internet() {
        for public in [
            "8.8.8.8",
            "1.1.1.1",
            "93.184.216.34",
            "100.63.255.255",
            "100.128.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "198.17.0.1",
            "198.20.0.1",
            "223.255.255.255",
            "2606:4700:4700::1111",
            "2a00:1450:4001:81b::200e",
            "2001:4860:4860::8888",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "2002:808:808::1",
        ] {
            assert!(is_public_ip(ip(public)), "{public}");
        }
    }

    #[test]
    fn internal_addresses_are_never_a_target() {
        for internal in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "10.255.255.255",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "127.255.255.254",
            "169.254.169.254",
            "169.254.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "239.255.255.255",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::2",
            "::1.2.3.4",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "64:ff9b::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "64:ff9b:1::1",
            "100::1",
            "2001::1",
            "2001:db8::1",
            "2001:10::1",
            "2002:7f00:1::1",
            "2002:a00:1::1",
            "3fff::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "febf::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!is_public_ip(ip(internal)), "{internal}");
        }
    }

    #[test]
    fn only_public_socket_addresses_are_kept() {
        let kept = public_addresses([
            "127.0.0.1:443".parse().unwrap(),
            "8.8.8.8:443".parse().unwrap(),
            "[::1]:443".parse().unwrap(),
            "[2606:4700::1]:443".parse().unwrap(),
            "10.0.0.5:443".parse().unwrap(),
        ]);
        assert_eq!(
            kept,
            [
                "8.8.8.8:443".parse().unwrap(),
                "[2606:4700::1]:443".parse().unwrap()
            ]
        );
    }

    #[test]
    fn a_domain_is_blocked_by_itself_and_by_its_parents() {
        let candidates = |domain: &str| block_candidates(&Domain::parse(domain).unwrap());
        assert_eq!(candidates("f1.com"), ["f1.com", "com"]);
        assert_eq!(
            candidates("shop.evil.example:8443"),
            [
                "shop.evil.example:8443",
                "shop.evil.example",
                "evil.example",
                "example"
            ]
        );
        assert_eq!(
            candidates("127.0.0.1:8080"),
            ["127.0.0.1:8080", "127.0.0.1"]
        );
    }

    #[test]
    fn the_limit_is_a_burst_that_refills_over_the_window() {
        let limiter = RateLimiter::new(RateLimit::per_minute(3), 10);
        let start = Instant::now();
        for _ in 0..3 {
            assert!(limiter.check_at("f1.com", start).is_ok());
        }
        let wait = limiter.check_at("f1.com", start).unwrap_err();
        assert_eq!(wait, Duration::from_secs(20));
        // Other keys have their own budget.
        assert!(limiter.check_at("f2.com", start).is_ok());
        // Half the wait is not enough, the full wait is.
        assert!(
            limiter
                .check_at("f1.com", start + Duration::from_secs(10))
                .is_err()
        );
        assert!(
            limiter
                .check_at("f1.com", start + Duration::from_secs(20))
                .is_ok()
        );
        assert!(
            limiter
                .check_at("f1.com", start + Duration::from_secs(20))
                .is_err()
        );
        // After a long pause the burst is back, but not more than the burst.
        let later = start + Duration::from_secs(3600);
        for _ in 0..3 {
            assert!(limiter.check_at("f1.com", later).is_ok());
        }
        assert!(limiter.check_at("f1.com", later).is_err());
    }

    #[test]
    fn the_number_of_keys_is_bounded() {
        let limiter = RateLimiter::new(RateLimit::per_minute(1), 2);
        let start = Instant::now();
        assert!(limiter.check_at("a", start).is_ok());
        assert!(
            limiter
                .check_at("b", start + Duration::from_secs(1))
                .is_ok()
        );
        assert!(
            limiter
                .check_at("c", start + Duration::from_secs(2))
                .is_ok()
        );
        let keys = limiter.buckets.lock().unwrap().len();
        assert_eq!(keys, 2);
        // `a` was the least recently used and has been forgotten, so it starts with a full budget again.
        assert!(
            limiter
                .check_at("a", start + Duration::from_secs(3))
                .is_ok()
        );
        // A limit of zero is raised to one request, never a division by zero.
        let strict = RateLimiter::new(
            RateLimit {
                burst: 0,
                window: Duration::ZERO,
            },
            0,
        );
        assert!(strict.check_at("a", start).is_ok());
        assert!(strict.check_at("a", start).is_err());
    }
}
