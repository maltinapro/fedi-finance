//! The actor document of an instance: `ff:Company` of the vocabulary `ns/v1` (docs/vocabulary.md, section 3.1).
//!
//! It carries the company data only as far as it is released to the audience that fetches it; a property that must
//! not be seen is absent. The document is served unauthenticated, so it contains only the public view.

use serde::{Deserialize, Serialize};

use crate::{Error, domain::is_on_origin, keys::Multikey};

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
    /// Absent in an object embedded in an activity ([`Actor::company_data`]).
    #[serde(rename = "@context", default, skip_serializing_if = "Vec::is_empty")]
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
    /// The key the instance signs with at the moment (E05-04).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<Multikey>,
    /// Keys that were rotated out but are still published, so that signatures made before the rotation stay
    /// verifiable. Each carries `revoked`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired_keys: Vec<Multikey>,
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
            retired_keys: Vec::new(),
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
        if self.context != [ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT] {
            return invalid("`@context` must be the ActivityStreams and the FediFinance context");
        }
        if self.id != url {
            return invalid("`id` must be the URL the actor was fetched from");
        }
        self.validate_properties()?;
        for (property, value) in [("inbox", &self.inbox), ("outbox", &self.outbox)] {
            if value.as_deref().is_some_and(|v| !is_on_origin(v, origin)) {
                return invalid(&format!("`{property}` must be on {origin}"));
            }
        }
        if let Some(key) = &self.public_key {
            key.validate(&self.id)?;
            if key.revoked.is_some() {
                return invalid("`publicKey` must be the current key, not a revoked one");
            }
        }
        for key in &self.retired_keys {
            key.validate(&self.id)?;
            if key.revoked.is_none() {
                return invalid("every entry of `retiredKeys` needs `revoked`");
            }
        }
        let mut ids: Vec<&str> = self
            .public_key
            .iter()
            .chain(&self.retired_keys)
            .map(|key| key.id.as_str())
            .collect();
        ids.sort_unstable();
        if ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return invalid("key ids must be unique");
        }
        Ok(())
    }
}

fn invalid<T>(reason: &str) -> Result<T, Error> {
    Err(Error::InvalidDocument(format!("actor: {reason}")))
}

/// Longest text of a property of a received company, and most entries of a list.
const MAX_TEXT: usize = 1000;
const MAX_ENTRIES: usize = 100;

impl Actor {
    /// The master data of the company without what only a standalone actor document carries: context, keys,
    /// endpoints and user name. This is the `object` of an `Update` and what a partner keeps of the company.
    pub fn company_data(mut self) -> Self {
        self.context = Vec::new();
        self.preferred_username = None;
        self.inbox = None;
        self.outbox = None;
        self.public_key = None;
        self.retired_keys = Vec::new();
        self
    }

    /// Checks a company received in an `Update` of the instance with the actor URL `actor_url`: it must be about
    /// that instance and nobody else, carry the fixed context or none, and stay within the size limits.
    pub fn validate_embedded(&self, actor_url: &str) -> Result<(), Error> {
        if !self.context.is_empty()
            && self.context != [ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT]
        {
            return invalid(
                "`@context` must be the ActivityStreams and the FediFinance context, or absent",
            );
        }
        if self.id != actor_url {
            return invalid("`id` must be the actor of the sending instance");
        }
        self.validate_properties()?;
        let texts = [
            Some(self.name.as_str()),
            Some(self.legal_form.as_str()),
            self.email.as_deref(),
            self.phone.as_deref(),
            self.url.as_deref(),
            self.vat_id.as_deref(),
            self.tax_number.as_deref(),
            self.register_court.as_deref(),
            self.register_number.as_deref(),
            self.updated.as_deref(),
        ]
        .into_iter()
        .flatten()
        .chain(self.managing_directors.iter().map(String::as_str))
        .chain(self.address.iter().flat_map(|address| {
            [
                address.street.as_deref(),
                address.postal_code.as_deref(),
                address.city.as_deref(),
                Some(address.country.as_str()),
            ]
            .into_iter()
            .flatten()
        }))
        .chain(self.bank_accounts.iter().flat_map(|account| {
            [
                account.account_holder.as_deref(),
                account.bank_name.as_deref(),
                Some(account.iban.as_str()),
                account.bic.as_deref(),
            ]
            .into_iter()
            .flatten()
        }));
        if texts.into_iter().any(|text| text.len() > MAX_TEXT) {
            return invalid("a property is longer than 1000 bytes");
        }
        if self.managing_directors.len() > MAX_ENTRIES || self.bank_accounts.len() > MAX_ENTRIES {
            return invalid("a list has more than 100 entries");
        }
        Ok(())
    }

    /// Type, name, legal form and version.
    fn validate_properties(&self) -> Result<(), Error> {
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

    fn key(serial: i64, revoked: Option<&str>, controller: &str) -> Multikey {
        let (pair, _) = crate::keys::SigningKey::generate().unwrap();
        let mut key = Multikey::ed25519(
            &crate::keys::key_id(URL, serial),
            controller,
            &pair.public_key(),
        );
        key.revoked = revoked.map(str::to_owned);
        key
    }

    #[test]
    fn current_and_retired_keys_are_published_and_accepted() {
        let mut actor = actor();
        actor.public_key = Some(key(2, None, URL));
        actor.retired_keys = vec![key(1, Some("2026-12-01T00:00:00Z"), URL)];
        assert_eq!(actor.validate(URL, ORIGIN), Ok(()));
        let json = serde_json::to_value(&actor).unwrap();
        assert_eq!(json["publicKey"]["id"], "https://acme.example/actor#key-2");
        assert_eq!(json["retiredKeys"][0]["revoked"], "2026-12-01T00:00:00Z");
        assert_eq!(serde_json::from_value::<Actor>(json).unwrap(), actor);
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
            "retiredKeys",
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
            (
                "foreign key",
                Actor {
                    public_key: Some(key(1, None, "https://evil.example/actor")),
                    ..actor()
                },
            ),
            (
                "revoked current key",
                Actor {
                    public_key: Some(key(1, Some("2026-12-01T00:00:00Z"), URL)),
                    ..actor()
                },
            ),
            (
                "retired key without revoked",
                Actor {
                    public_key: Some(key(2, None, URL)),
                    retired_keys: vec![key(1, None, URL)],
                    ..actor()
                },
            ),
            (
                "duplicate key id",
                Actor {
                    public_key: Some(key(1, None, URL)),
                    retired_keys: vec![key(1, Some("2026-12-01T00:00:00Z"), URL)],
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

    #[test]
    fn company_data_drops_what_only_a_standalone_actor_has() {
        let mut full = actor();
        full.preferred_username = Some("acme.example".to_owned());
        full.public_key = Some(key(1, None, URL));
        full.retired_keys = vec![key(0, Some("2026-12-01T00:00:00Z"), URL)];
        let json = serde_json::to_value(full.clone().company_data()).unwrap();
        for absent in [
            "@context",
            "inbox",
            "outbox",
            "preferredUsername",
            "publicKey",
            "retiredKeys",
        ] {
            assert!(json.get(absent).is_none(), "{absent}");
        }
        assert_eq!(json["name"], "Acme GmbH");
        let received: Actor = serde_json::from_value(json).unwrap();
        assert_eq!(received.validate_embedded(URL), Ok(()));
    }

    #[test]
    fn the_documented_update_object_is_a_valid_embedded_company() {
        let example = include_str!("../../../../docs/ns/v1/examples/update-company.json");
        let activity: serde_json::Value = serde_json::from_str(example).unwrap();
        let company: Actor = serde_json::from_value(activity["object"].clone()).unwrap();
        assert_eq!(company.validate_embedded(URL), Ok(()));
    }

    #[test]
    fn an_embedded_company_must_be_about_the_sender_and_within_limits() {
        let embedded = || actor().company_data();
        assert_eq!(embedded().validate_embedded(URL), Ok(()));
        let mut standalone = actor();
        standalone.context = vec![
            ACTIVITYSTREAMS_CONTEXT.to_owned(),
            FEDIFINANCE_CONTEXT.to_owned(),
        ];
        assert_eq!(standalone.validate_embedded(URL), Ok(()));
        let mut foreign_context = embedded();
        foreign_context.context = vec!["https://evil.example/ctx".to_owned()];
        let mut other = embedded();
        other.id = "https://evil.example/actor".to_owned();
        let mut no_name = embedded();
        no_name.name = " ".to_owned();
        let mut no_version = embedded();
        no_version.version = 0;
        let mut long = embedded();
        long.name = "x".repeat(1001);
        let mut many = embedded();
        many.managing_directors = vec!["A".to_owned(); 101];
        for (name, company) in [
            ("context", foreign_context),
            ("id", other),
            ("name", no_name),
            ("version", no_version),
            ("long text", long),
            ("many entries", many),
        ] {
            assert!(
                matches!(
                    company.validate_embedded(URL),
                    Err(Error::InvalidDocument(_))
                ),
                "{name}"
            );
        }
    }
}
