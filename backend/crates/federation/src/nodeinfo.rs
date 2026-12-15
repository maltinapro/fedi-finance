//! NodeInfo 2.1 (<https://nodeinfo.diaspora.software/>): tells a client which software an instance runs and
//! which protocols it speaks, before any actor is fetched.

use serde::{Deserialize, Serialize};

use crate::actor::{FEDIFINANCE_CONTEXT, VOCABULARY_VERSION};

/// Relation of the link to the NodeInfo 2.1 document in `/.well-known/nodeinfo`.
pub const REL_2_1: &str = "http://nodeinfo.diaspora.software/ns/schema/2.1";
/// Relation of NodeInfo 2.0, which a client also accepts.
pub const REL_2_0: &str = "http://nodeinfo.diaspora.software/ns/schema/2.0";
/// Media type of a NodeInfo 2.1 document.
pub const MEDIA_TYPE_2_1: &str =
    "application/json; profile=\"http://nodeinfo.diaspora.software/ns/schema/2.1#\"";
/// Name of this software in NodeInfo (`software.name`: lower case letters, digits and hyphens).
pub const SOFTWARE_NAME: &str = "fedifinance";
/// The protocol of the federation.
pub const PROTOCOL: &str = "activitypub";

/// The document at `/.well-known/nodeinfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Links {
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub rel: String,
    pub href: String,
}

impl Links {
    /// Points to the NodeInfo 2.1 document at `href`.
    pub fn new(href: &str) -> Self {
        Self {
            links: vec![Link {
                rel: REL_2_1.to_owned(),
                href: href.to_owned(),
            }],
        }
    }

    /// The URL of the newest supported NodeInfo document.
    pub fn href(&self) -> Option<&str> {
        [REL_2_1, REL_2_0].into_iter().find_map(|rel| {
            self.links
                .iter()
                .find(|link| link.rel == rel)
                .map(|link| link.href.as_str())
        })
    }
}

/// A NodeInfo 2.1 document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInfo {
    pub version: String,
    pub software: Software,
    #[serde(default)]
    pub protocols: Vec<String>,
    #[serde(default)]
    pub services: Services,
    #[serde(default)]
    pub open_registrations: bool,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Software {
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Services {
    #[serde(default)]
    pub inbound: Vec<String>,
    #[serde(default)]
    pub outbound: Vec<String>,
}

/// Usage statistics; an instance of one company reports none (data minimisation).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub users: serde_json::Map<String, serde_json::Value>,
}

impl NodeInfo {
    /// The document of a FediFinance instance running `software_version`.
    pub fn new(software_version: &str) -> Self {
        Self {
            version: "2.1".to_owned(),
            software: Software {
                name: SOFTWARE_NAME.to_owned(),
                version: software_version.to_owned(),
                repository: Some("https://github.com/maltinapro/fedi-finance".to_owned()),
                homepage: None,
            },
            protocols: vec![PROTOCOL.to_owned()],
            services: Services::default(),
            open_registrations: false,
            usage: Usage::default(),
            metadata: serde_json::json!({
                "fedifinance": {
                    "vocabulary": FEDIFINANCE_CONTEXT,
                    "vocabularyVersion": VOCABULARY_VERSION,
                }
            }),
        }
    }

    /// Whether the instance runs FediFinance and speaks ActivityPub.
    pub fn is_fedifinance(&self) -> bool {
        self.software.name == SOFTWARE_NAME && self.protocols.iter().any(|p| p == PROTOCOL)
    }

    /// Version of the vocabulary `ns/v1` the instance implements (`metadata.fedifinance.vocabularyVersion`).
    pub fn vocabulary_version(&self) -> Option<&str> {
        self.metadata
            .pointer("/fedifinance/vocabularyVersion")
            .and_then(serde_json::Value::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_document_identifies_fedifinance() {
        let info = NodeInfo::new("1.2.3");
        assert!(info.is_fedifinance());
        assert_eq!(info.vocabulary_version(), Some(VOCABULARY_VERSION));
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json["version"], "2.1");
        assert_eq!(json["software"]["name"], "fedifinance");
        assert_eq!(json["openRegistrations"], false);
        assert_eq!(json["protocols"][0], "activitypub");
        assert!(json["usage"]["users"].as_object().unwrap().is_empty());
        let back: NodeInfo = serde_json::from_value(json).unwrap();
        assert_eq!(back, info);
    }

    #[test]
    fn other_software_is_not_fedifinance() {
        let mastodon: NodeInfo = serde_json::from_str(
            r#"{"version":"2.0","software":{"name":"mastodon","version":"4.4"},"protocols":["activitypub"]}"#,
        )
        .unwrap();
        assert!(!mastodon.is_fedifinance());
        let mut other = NodeInfo::new("1");
        other.protocols.clear();
        assert!(!other.is_fedifinance());
    }

    #[test]
    fn links_prefer_the_newest_schema() {
        let links: Links = serde_json::from_str(&format!(
            r#"{{"links":[{{"rel":"{REL_2_0}","href":"https://a/2.0"}},{{"rel":"{REL_2_1}","href":"https://a/2.1"}}]}}"#
        ))
        .unwrap();
        assert_eq!(links.href(), Some("https://a/2.1"));
        assert_eq!(Links::new("https://a/n").href(), Some("https://a/n"));
        assert_eq!(Links { links: Vec::new() }.href(), None);
    }
}
