//! The actor document of an instance: `ff:Company` of the vocabulary `ns/v1` (docs/vocabulary.md, section 3.1).
//!
//! It carries the company data only as far as it is released to the audience that fetches it; a property that must
//! not be seen is absent. The document is served unauthenticated, so it contains only the public view.

use serde::{Deserialize, Serialize};

use crate::{Error, domain::is_on_origin};

/// Media type of actor documents.
pub const MEDIA_TYPE: &str = "application/activity+json";
/// The two contexts of every standalone document, in this order (docs/vocabulary.md, section 2).
pub const ACTIVITYSTREAMS_CONTEXT: &str = "https://www.w3.org/ns/activitystreams";
pub const FEDIFINANCE_CONTEXT: &str = "https://fedifinance.org/ns/v1";
/// Version of the vocabulary (docs/vocabulary.md); the path of the context carries the major version.
pub const VOCABULARY_VERSION: &str = "1.0.0";

/// The `ff:Company` actor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    #[serde(rename = "@context")]
    pub context: Vec<String>,
    /// Actor URL.
    pub id: String,
    /// `["Organization", "Company"]`.
    #[serde(rename = "type")]
    pub kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbox: Option<String>,
    /// The signing key; its form is fixed with the key management (E05-04), until then it is passed through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<serde_json::Value>,
    /// Version number of the master data.
    pub version: u32,
    /// RFC 3339 timestamp from which this version is valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    pub name: String,
    pub legal_form: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<PostalAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub register_court: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub register_number: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub managing_directors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bank_accounts: Vec<BankAccount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostalAddress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub street: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postal_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    pub country: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BankAccount {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_holder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bank_name: Option<String>,
    pub iban: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bic: Option<String>,
}

impl Actor {
    /// An actor with the required properties; the optional ones are set on the returned value.
    pub fn new(id: &str, name: &str, legal_form: &str, version: u32) -> Self {
        Self {
            context: vec![
                ACTIVITYSTREAMS_CONTEXT.to_owned(),
                FEDIFINANCE_CONTEXT.to_owned(),
            ],
            id: id.to_owned(),
            kinds: vec!["Organization".to_owned(), "Company".to_owned()],
            preferred_username: None,
            inbox: None,
            outbox: None,
            public_key: None,
            version,
            updated: None,
            name: name.to_owned(),
            legal_form: legal_form.to_owned(),
            address: None,
            email: None,
            phone: None,
            url: None,
            vat_id: None,
            tax_number: None,
            register_court: None,
            register_number: None,
            managing_directors: Vec::new(),
            bank_accounts: Vec::new(),
        }
    }

    /// Checks a document that was fetched from `url` on `origin`: the fixed context (foreign contexts are rejected
    /// and never loaded), the actor URL, the type, the required properties, and that the inbox and outbox belong
    /// to the same instance, so a server cannot point its partners to somebody else's endpoints.
    pub fn validate(&self, url: &str, origin: &str) -> Result<(), Error> {
        let invalid = |reason: &str| Err(Error::InvalidDocument(format!("actor: {reason}")));
        if self.context != [ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT] {
            return invalid("`@context` must be the ActivityStreams and the FediFinance context");
        }
        if self.id != url {
            return invalid("`id` must be the URL the actor was fetched from");
        }
        if !["Organization", "Company"]
            .iter()
            .all(|kind| self.kinds.iter().any(|k| k == kind))
        {
            return invalid("`type` must contain `Organization` and `Company`");
        }
        if self.name.trim().is_empty() || self.legal_form.trim().is_empty() {
            return invalid("`name` and `legalForm` are required");
        }
        if self.version == 0 {
            return invalid("`version` must be at least 1");
        }
        for (property, value) in [("inbox", &self.inbox), ("outbox", &self.outbox)] {
            if value.as_deref().is_some_and(|v| !is_on_origin(v, origin)) {
                return invalid(&format!("`{property}` must be on {origin}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://acme.example";
    const URL: &str = "https://acme.example/actor";

    fn actor() -> Actor {
        let mut actor = Actor::new(URL, "Acme GmbH", "gmbh", 3);
        actor.inbox = Some(format!("{ORIGIN}/inbox"));
        actor.outbox = Some(format!("{ORIGIN}/outbox"));
        actor
    }

    #[test]
    fn serialises_to_the_vocabulary() {
        let mut actor = actor();
        actor.vat_id = Some("DE136695976".to_owned());
        actor.address = Some(PostalAddress {
            street: None,
            postal_code: Some("80331".to_owned()),
            city: Some("München".to_owned()),
            country: "DE".to_owned(),
        });
        let json = serde_json::to_value(&actor).unwrap();
        assert_eq!(
            json["@context"],
            serde_json::json!([ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT])
        );
        assert_eq!(json["type"], serde_json::json!(["Organization", "Company"]));
        assert_eq!(json["legalForm"], "gmbh");
        assert_eq!(json["vatId"], "DE136695976");
        assert_eq!(json["address"]["postalCode"], "80331");
        // Absent, not empty: a property that is not released is not sent.
        for absent in [
            "email",
            "phone",
            "bankAccounts",
            "managingDirectors",
            "publicKey",
        ] {
            assert!(json.get(absent).is_none(), "{absent}");
        }
        assert_eq!(serde_json::from_value::<Actor>(json).unwrap(), actor);
    }

    #[test]
    fn the_documented_example_is_a_valid_actor() {
        let example = include_str!("../../../../docs/ns/v1/examples/company.json");
        let actor: Actor = serde_json::from_str(example).unwrap();
        assert_eq!(actor.validate("https://acme.example/actor", ORIGIN), Ok(()));
        assert!(actor.public_key.is_some());
    }

    #[test]
    fn the_vocabulary_version_matches_the_specification() {
        let spec = include_str!("../../../../docs/vocabulary.md");
        assert!(
            spec.contains(&format!("**Version:** {VOCABULARY_VERSION} ")),
            "docs/vocabulary.md names another version"
        );
    }

    #[test]
    fn a_correct_document_is_accepted() {
        assert_eq!(actor().validate(URL, ORIGIN), Ok(()));
    }

    #[test]
    fn violations_are_rejected() {
        let cases: Vec<(&str, Actor)> = vec![
            (
                "context",
                Actor {
                    context: vec![ACTIVITYSTREAMS_CONTEXT.to_owned()],
                    ..actor()
                },
            ),
            (
                "foreign context",
                Actor {
                    context: vec![
                        ACTIVITYSTREAMS_CONTEXT.to_owned(),
                        FEDIFINANCE_CONTEXT.to_owned(),
                        "https://evil.example/ctx".to_owned(),
                    ],
                    ..actor()
                },
            ),
            (
                "id",
                Actor {
                    id: "https://acme.example/other".to_owned(),
                    ..actor()
                },
            ),
            (
                "type",
                Actor {
                    kinds: vec!["Organization".to_owned()],
                    ..actor()
                },
            ),
            (
                "name",
                Actor {
                    name: "  ".to_owned(),
                    ..actor()
                },
            ),
            (
                "legal form",
                Actor {
                    legal_form: String::new(),
                    ..actor()
                },
            ),
            (
                "version",
                Actor {
                    version: 0,
                    ..actor()
                },
            ),
            (
                "inbox",
                Actor {
                    inbox: Some("https://evil.example/inbox".to_owned()),
                    ..actor()
                },
            ),
            (
                "outbox",
                Actor {
                    outbox: Some("https://acme.example.evil.example/outbox".to_owned()),
                    ..actor()
                },
            ),
        ];
        for (name, actor) in cases {
            assert!(
                matches!(actor.validate(URL, ORIGIN), Err(Error::InvalidDocument(_))),
                "{name}"
            );
        }
    }
}
