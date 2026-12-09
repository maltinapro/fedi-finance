//! Building blocks shared by the master data endpoints (E04): version metadata, input checks that collect all
//! field errors, and conversion between the stored versions and the API types.

use fedifinance_domain::masterdata::is_valid_country;
use fedifinance_domain::masterdata::is_valid_email;
use fedifinance_infra::masterdata::Version;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::{ApiError, FieldError};

/// Which version of an entity a response shows, and when it was valid.
#[derive(Debug, Serialize, ToSchema)]
pub struct VersionMeta {
    /// Number of the version, starting at 1 and increasing with every change.
    pub version: i32,
    /// Start of the validity of this version.
    #[serde(with = "time::serde::rfc3339")]
    pub valid_from: OffsetDateTime,
    /// End of the validity; empty for the current version.
    #[serde(with = "time::serde::rfc3339::option")]
    pub valid_to: Option<OffsetDateTime>,
    /// Who made the change (`user:<id>`).
    pub changed_by: String,
}

impl From<&Version> for VersionMeta {
    fn from(version: &Version) -> Self {
        Self {
            version: version.version,
            valid_from: version.valid_from,
            valid_to: version.valid_to,
            changed_by: version.changed_by.clone(),
        }
    }
}

/// A postal address. For business partners every part is optional (only collect what is needed), for the company
/// street, postal code and city are required.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Address {
    pub street: Option<String>,
    pub postal_code: Option<String>,
    pub city: Option<String>,
    /// ISO 3166-1 alpha-2 country code (default `DE`).
    #[serde(default = "default_country")]
    #[schema(example = "DE", default = "DE")]
    pub country: String,
}

fn default_country() -> String {
    "DE".to_owned()
}

impl Default for Address {
    fn default() -> Self {
        Self {
            street: None,
            postal_code: None,
            city: None,
            country: default_country(),
        }
    }
}

/// Parses the `as_of` query parameter (RFC 3339, e.g. `2026-03-01T00:00:00Z`).
pub fn parse_as_of(value: Option<&str>) -> Result<Option<OffsetDateTime>, ApiError> {
    value
        .map(|value| {
            OffsetDateTime::parse(value, &Rfc3339).map_err(|_| {
                ApiError::validation(vec![FieldError::new(
                    "as_of",
                    "must be an RFC 3339 timestamp, e.g. 2026-03-01T00:00:00Z",
                )])
            })
        })
        .transpose()
}

/// Parses the id in a path. Ids that are no UUID cannot exist, which is a 404 like any unknown id.
pub fn parse_id(what: &str, value: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(value).map_err(|_| ApiError::not_found(format!("the {what} does not exist")))
}

/// Reads the data of a stored version. Data that no longer fits the type means corruption, not a client error.
pub fn restore<T: DeserializeOwned>(version: &Version) -> Result<T, ApiError> {
    serde_json::from_value(version.data.clone()).map_err(ApiError::internal)
}

/// Lower-case text of the searchable parts, separated by spaces.
pub fn search_text<'a>(parts: impl IntoIterator<Item = Option<&'a str>>) -> String {
    parts
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Normalises input (trims text, turns empty text into `None`) and collects the violations of all fields.
#[derive(Debug, Default)]
pub struct Check {
    errors: Vec<FieldError>,
}

impl Check {
    pub fn error(&mut self, field: impl Into<String>, message: impl Into<String>) {
        self.errors.push(FieldError::new(field, message));
    }

    fn too_long(&mut self, field: &str, max: usize) {
        self.error(field, format!("must be at most {max} characters"));
    }

    /// Required text, 1 to `max` characters.
    pub fn required(&mut self, field: &str, value: &mut String, max: usize) {
        *value = value.trim().to_owned();
        if value.is_empty() {
            self.error(field, "is required");
        } else if value.chars().count() > max {
            self.too_long(field, max);
        }
    }

    /// Optional text of at most `max` characters; blank text becomes `None`.
    pub fn optional(&mut self, field: &str, value: &mut Option<String>, max: usize) {
        *value = value
            .take()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        if value
            .as_ref()
            .is_some_and(|text| text.chars().count() > max)
        {
            self.too_long(field, max);
        }
    }

    /// Optional text that must satisfy `valid` (after trimming); `message` says what is expected.
    pub fn optional_format(
        &mut self,
        field: &str,
        value: &mut Option<String>,
        max: usize,
        valid: impl Fn(&str) -> bool,
        message: &str,
    ) {
        self.optional(field, value, max);
        if value.as_deref().is_some_and(|text| !valid(text)) {
            self.error(field, message);
        }
    }

    pub fn email(&mut self, field: &str, value: &mut Option<String>) {
        self.optional_format(
            field,
            value,
            254,
            is_valid_email,
            "must be a valid email address",
        );
    }

    /// Checks a list of text entries (at most `max_items`, each 1 to `max_len` characters).
    pub fn texts(&mut self, field: &str, values: &mut [String], max_items: usize, max_len: usize) {
        if values.len() > max_items {
            self.error(field, format!("must have at most {max_items} entries"));
        }
        for (index, value) in values.iter_mut().enumerate() {
            self.required(&format!("{field}[{index}]"), value, max_len);
        }
    }

    /// Checks an address; `complete` demands street, postal code and city.
    pub fn address(&mut self, prefix: &str, address: &mut Address, complete: bool) {
        for (name, part, max) in [
            ("street", &mut address.street, 200),
            ("postal_code", &mut address.postal_code, 20),
            ("city", &mut address.city, 100),
        ] {
            let field = format!("{prefix}.{name}");
            self.optional(&field, part, max);
            if complete && part.is_none() {
                self.error(field, "is required");
            }
        }
        address.country = address.country.trim().to_ascii_uppercase();
        if !is_valid_country(&address.country) {
            self.error(
                format!("{prefix}.country"),
                "must be an ISO 3166-1 alpha-2 country code, e.g. DE",
            );
        }
    }

    pub fn finish(self) -> Result<(), ApiError> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(ApiError::validation(self.errors))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed_and_blank_optional_text_is_dropped() {
        let mut check = Check::default();
        let mut name = "  Acme  ".to_owned();
        let mut phone = Some("   ".to_owned());
        check.required("name", &mut name, 10);
        check.optional("phone", &mut phone, 10);
        assert_eq!((name.as_str(), phone), ("Acme", None));
        assert!(check.finish().is_ok());
    }

    #[test]
    fn all_violations_are_reported_together() {
        let mut check = Check::default();
        let mut name = " ".to_owned();
        let mut phone = Some("x".repeat(11));
        let mut email = Some("nope".to_owned());
        check.required("name", &mut name, 10);
        check.optional("phone", &mut phone, 10);
        check.email("email", &mut email);
        let problem = check.finish().unwrap_err().into_problem();
        let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["name", "phone", "email"]);
    }

    #[test]
    fn addresses_are_checked_and_the_country_is_normalised() {
        let mut check = Check::default();
        let mut address = Address {
            country: " de ".to_owned(),
            ..Address::default()
        };
        check.address("address", &mut address, false);
        assert_eq!(address.country, "DE");
        assert!(check.finish().is_ok());

        let mut check = Check::default();
        let mut address = Address {
            country: "Germany".to_owned(),
            ..Address::default()
        };
        check.address("address", &mut address, true);
        let problem = check.finish().unwrap_err().into_problem();
        assert_eq!(problem.errors.len(), 4);
        assert_eq!(problem.errors[3].field, "address.country");
    }

    #[test]
    fn as_of_must_be_rfc_3339() {
        assert!(parse_as_of(None).unwrap().is_none());
        assert!(parse_as_of(Some("2026-03-01T00:00:00Z")).unwrap().is_some());
        assert!(parse_as_of(Some("2026-03-01")).is_err());
    }

    #[test]
    fn unknown_ids_are_not_found() {
        let problem = parse_id("partner", "not-a-uuid")
            .unwrap_err()
            .into_problem();
        assert_eq!(problem.status, 404);
        assert!(parse_id("partner", "6f1c1c9e-0000-4000-8000-000000000001").is_ok());
    }

    #[test]
    fn search_text_is_lower_case_and_skips_missing_parts() {
        assert_eq!(
            search_text([Some("Müller GmbH"), None, Some("DE123")]),
            "müller gmbh de123"
        );
    }
}
