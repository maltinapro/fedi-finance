//! WebFinger (RFC 7033): how a domain is resolved to the actor of its instance.
//!
//! An instance has exactly one actor, the company. Following the instance actor of Mastodon, its account is named
//! after the domain: `acct:f1.com@f1.com`. A client that only knows the domain asks for this resource and finds the
//! actor URL in the `self` link.

use serde::{Deserialize, Serialize};

use crate::{Domain, actor::MEDIA_TYPE as ACTOR_MEDIA_TYPE};

/// Media type of a JSON Resource Descriptor.
pub const MEDIA_TYPE: &str = "application/jrd+json";

/// Relation of the link to the actor.
pub const REL_SELF: &str = "self";

/// A JSON Resource Descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jrd {
    pub subject: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub rel: String,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

/// The `acct:` URI of the actor of `domain`.
pub fn acct(domain: &Domain) -> String {
    format!("acct:{domain}@{domain}")
}

/// Whether `resource` (the `resource` query parameter) names the actor of `domain` with the URL `actor_url`: either
/// its `acct:` URI (host and user case-insensitive) or the actor URL itself.
pub fn names_actor(resource: &str, domain: &Domain, actor_url: &str) -> bool {
    resource == actor_url || resource.eq_ignore_ascii_case(&acct(domain))
}

impl Jrd {
    /// The answer of the instance of `domain` for its actor.
    pub fn for_actor(domain: &Domain, actor_url: &str) -> Self {
        Self {
            subject: acct(domain),
            aliases: vec![actor_url.to_owned()],
            links: vec![Link {
                rel: REL_SELF.to_owned(),
                media_type: Some(ACTOR_MEDIA_TYPE.to_owned()),
                href: Some(actor_url.to_owned()),
            }],
        }
    }

    /// The URL of the actor: the `self` link of an ActivityPub type (`application/activity+json`, or the JSON-LD
    /// form with a profile).
    pub fn actor_url(&self) -> Option<&str> {
        self.links
            .iter()
            .filter(|link| link.rel == REL_SELF)
            .find(|link| {
                link.media_type.as_deref().is_some_and(|media_type| {
                    media_type.starts_with(ACTOR_MEDIA_TYPE)
                        || media_type.starts_with("application/ld+json")
                })
            })
            .and_then(|link| link.href.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain() -> Domain {
        Domain::parse("f1.com").unwrap()
    }

    #[test]
    fn names_the_actor_by_account_or_url() {
        let url = "https://f1.com/actor";
        assert_eq!(acct(&domain()), "acct:f1.com@f1.com");
        assert!(names_actor("acct:f1.com@f1.com", &domain(), url));
        assert!(names_actor("ACCT:F1.com@F1.COM", &domain(), url));
        assert!(names_actor(url, &domain(), url));
        for other in [
            "acct:other@f1.com",
            "acct:f1.com@other.com",
            "f1.com@f1.com",
            "https://f1.com/other",
            "",
        ] {
            assert!(!names_actor(other, &domain(), url), "{other}");
        }
    }

    #[test]
    fn the_answer_points_to_the_actor() {
        let jrd = Jrd::for_actor(&domain(), "https://f1.com/actor");
        assert_eq!(jrd.subject, "acct:f1.com@f1.com");
        assert_eq!(jrd.actor_url(), Some("https://f1.com/actor"));
        let json = serde_json::to_value(&jrd).unwrap();
        assert_eq!(json["links"][0]["rel"], "self");
        assert_eq!(json["links"][0]["type"], "application/activity+json");
    }

    #[test]
    fn foreign_answers_are_read_leniently() {
        let jrd: Jrd = serde_json::from_str(
            r#"{"subject":"acct:a@b","links":[
                {"rel":"http://webfinger.net/rel/profile-page","type":"text/html","href":"https://b/profile"},
                {"rel":"self","type":"application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"","href":"https://b/actor"}
            ],"properties":{"x":null}}"#,
        )
        .unwrap();
        assert_eq!(jrd.actor_url(), Some("https://b/actor"));
        let no_actor: Jrd = serde_json::from_str(
            r#"{"subject":"acct:a@b","links":[{"rel":"self","type":"text/html","href":"https://b/"}]}"#,
        )
        .unwrap();
        assert_eq!(no_actor.actor_url(), None);
    }
}
