//! The domain under which an instance is found (`f1.com`), and the origin derived from it.

use crate::Error;

/// Scheme of the URLs of an instance. Production uses `https`; `http` only exists for local tests and development.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }
}

/// A DNS name with an optional port in lower case, e.g. `f1.com` or `localhost:8080`. Only plain ASCII host names
/// (internationalised names in their `xn--` form) and IPv4 addresses are accepted, so a domain can safely be put
/// into URLs and `acct:` URIs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Domain(String);

const MAX_DOMAIN_LEN: usize = 253;

/// Top-level names that never are on the public internet (RFC 2606, 6761, 6762, 7686, 8375 and common private
/// network names).
const RESERVED_SUFFIXES: &[&str] = &[
    "localhost",
    "local",
    "localdomain",
    "internal",
    "intranet",
    "private",
    "corp",
    "lan",
    "home",
    "test",
    "example",
    "invalid",
    "onion",
    "arpa",
];
/// Reserved second-level names (RFC 2606 `example.com`, `example.net`, `example.org`).
const RESERVED_NAMES: &[&str] = &["example.com", "example.net", "example.org"];

impl Domain {
    pub fn parse(input: &str) -> Result<Self, Error> {
        let domain = input.trim().to_ascii_lowercase();
        let invalid = |reason: &str| Error::InvalidDomain(format!("`{input}`: {reason}"));
        if domain.is_empty() || domain.len() > MAX_DOMAIN_LEN {
            return Err(invalid("must have 1 to 253 characters"));
        }
        let (host, port) = match domain.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (domain.as_str(), None),
        };
        let valid_port = |port: &str| {
            port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|port| port != 0)
        };
        if port.is_some_and(|port| !valid_port(port)) {
            return Err(invalid("the port must be a number from 1 to 65535"));
        }
        let valid_label = |label: &str| {
            (1..=63).contains(&label.len())
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        };
        if !host.split('.').all(valid_label) {
            return Err(invalid(
                "must be a host name of letters, digits and hyphens (no scheme, path or user)",
            ));
        }
        Ok(Self(domain))
    }

    /// The domain as `host` or `host:port`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The host name without the port.
    pub fn host(&self) -> &str {
        self.0.split_once(':').map_or(&self.0, |(host, _)| host)
    }

    /// Whether the host is an IPv4 address instead of a name.
    pub fn is_ip_literal(&self) -> bool {
        self.host().parse::<std::net::Ipv4Addr>().is_ok()
    }

    /// Whether this can be the name of a server on the public internet: not an IP address (those skip the DNS and
    /// every name-based check), a name with at least two labels, and not one of the names that are reserved for
    /// private networks and tests (`localhost`, `*.local`, `*.internal`, `*.home.arpa`, `*.test`, …). Instances run
    /// with this check unless insecure HTTP is allowed for development; the addresses the name resolves to are
    /// checked separately when connecting (`security::is_public_ip`).
    pub fn check_public(&self) -> Result<(), Error> {
        let host = self.host();
        let refuse = |reason: &str| {
            Err(Error::InvalidDomain(format!(
                "`{}`: {reason}",
                self.as_str()
            )))
        };
        if self.is_ip_literal() {
            return refuse("must be a name, not an IP address");
        }
        if !host.contains('.') {
            return refuse("must be a public domain name with at least two labels");
        }
        let last = host.rsplit('.').next().unwrap_or(host);
        let reserved = RESERVED_SUFFIXES.contains(&last)
            || RESERVED_NAMES
                .iter()
                .any(|name| host == *name || host.ends_with(&format!(".{name}")));
        if reserved {
            return refuse("is a name reserved for private networks or tests");
        }
        Ok(())
    }

    /// `scheme://domain`, the prefix of all URLs of the instance.
    pub fn origin(&self, scheme: Scheme) -> String {
        format!("{}://{}", scheme.as_str(), self.0)
    }
}

impl std::fmt::Display for Domain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether `url` lies on `origin` (`https://f1.com`): the same scheme, host and port. A prefix match on `origin/`
/// cannot be fooled by `https://f1.com.evil.example` or `https://f1.com@evil.example`.
pub fn is_on_origin(url: &str, origin: &str) -> bool {
    url.strip_prefix(origin)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_ports_in_lower_case() {
        assert_eq!(Domain::parse(" F1.Com ").unwrap().as_str(), "f1.com");
        let domain = Domain::parse("localhost:8080").unwrap();
        assert_eq!(
            (domain.host(), domain.as_str()),
            ("localhost", "localhost:8080")
        );
        assert_eq!(domain.origin(Scheme::Http), "http://localhost:8080");
        assert!(Domain::parse("127.0.0.1:1").unwrap().is_ip_literal());
        assert!(!Domain::parse("f1.com").unwrap().is_ip_literal());
    }

    #[test]
    fn only_names_of_the_public_internet_are_public() {
        for public in [
            "f1.com",
            "shop.f1.com:8443",
            "xn--mnchen-3ya.de",
            "a.b.c.d.example.co",
        ] {
            assert!(
                Domain::parse(public).unwrap().check_public().is_ok(),
                "{public}"
            );
        }
        for private in [
            "localhost",
            "localhost:8080",
            "intranet",
            "127.0.0.1",
            "10.1.2.3:8080",
            "169.254.169.254",
            "db.local",
            "api.internal",
            "printer.lan",
            "router.home.arpa",
            "x.localhost",
            "f1.test",
            "example.com",
            "a.example.org",
            "hidden.onion",
        ] {
            assert!(
                Domain::parse(private).unwrap().check_public().is_err(),
                "{private}"
            );
        }
    }

    #[test]
    fn rejects_everything_that_is_not_a_plain_domain() {
        for input in [
            "",
            " ",
            "https://f1.com",
            "f1.com/path",
            "user@f1.com",
            "f1.com:",
            "f1.com:0",
            "f1.com:65536",
            "f1.com:80a",
            "-f1.com",
            "f1-.com",
            "f1..com",
            "f1.com.",
            "f 1.com",
            "[::1]",
            "münchen.de",
            "a:b:c",
            "f1.com?x=1",
            "f1.com#x",
        ] {
            assert!(Domain::parse(input).is_err(), "{input}");
        }
        assert!(Domain::parse(&"a".repeat(64)).is_err());
    }

    #[test]
    fn origin_check_matches_only_the_exact_origin() {
        let origin = "https://f1.com";
        assert!(is_on_origin("https://f1.com/actor", origin));
        for url in [
            "https://f1.com",
            "https://f1.com.evil.example/actor",
            "https://f1.com@evil.example/actor",
            "http://f1.com/actor",
            "https://f1.com:8443/actor",
        ] {
            assert!(!is_on_origin(url, origin), "{url}");
        }
    }
}
