//! Business partners (E04-03): customers and suppliers, created locally or added by the domain of their FediFinance
//! instance (E04-04, [`crate::federation::partners`]). Every change creates a new version (E04-05); partners are
//! archived instead of deleted so that old documents keep their reference.
//! Reading needs `masterdata.read`, writing `masterdata.write`.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use fedifinance_domain::{auth::Permission, masterdata::is_valid_vat_id};
use fedifinance_infra::masterdata::{EntityType, ListFilter, MasterData, Snapshot, Version};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, Problem},
    extract::{ApiJson, ApiQuery},
    masterdata::{Address, Check, VersionMeta, parse_as_of, parse_id, restore, search_text},
    pagination::{Page, PageParams},
};

const MAX_CONTACTS: usize = 20;
const MAX_PAYMENT_TERM_DAYS: u16 = 365;

/// Preferred format for e-invoices to this partner (E07, E10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EInvoiceProfile {
    Xrechnung,
    Zugferd,
    /// Plain PDF without structured data.
    Pdf,
}

/// Where a partner comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartnerSource {
    /// Entered by a user, or imported from a file.
    #[default]
    Local,
    /// Added by the domain of its FediFinance instance; the name, address, e-mail, phone number and VAT ID that it
    /// releases are kept up to date while the instances are linked.
    Federated,
}

impl PartnerSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            PartnerSource::Local => "local",
            PartnerSource::Federated => "federated",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Contact {
    pub name: String,
    /// Function, e.g. `Buchhaltung`.
    pub role: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
}

/// The data of a business partner. Collect only what is needed (GDPR data minimisation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PartnerData {
    /// The partner buys from the company.
    #[serde(default)]
    pub customer: bool,
    /// The partner sells to the company.
    #[serde(default)]
    pub supplier: bool,
    #[schema(example = "Kunde GmbH")]
    pub name: String,
    /// Customer or supplier number.
    pub number: Option<String>,
    #[serde(default)]
    pub address: Address,
    pub email: Option<String>,
    pub phone: Option<String>,
    #[schema(example = "DE123456789")]
    pub vat_id: Option<String>,
    /// Käuferreferenz or Leitweg-ID for e-invoices to public bodies.
    pub buyer_reference: Option<String>,
    pub e_invoice_profile: Option<EInvoiceProfile>,
    /// Payment term in days (0 to 365).
    pub payment_terms_days: Option<u16>,
    #[serde(default)]
    pub contacts: Vec<Contact>,
    pub notes: Option<String>,
    /// Archived partners are hidden from lists and selections but stay referenceable.
    #[serde(default)]
    pub archived: bool,
    /// Where the partner comes from. Set by the server: requests cannot change it.
    #[serde(default)]
    pub source: PartnerSource,
    /// Domain of the partner's FediFinance instance (`federated` partners only). Set by the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(example = "f2.com")]
    pub federation_domain: Option<String>,
}

/// A version of a business partner.
#[derive(Debug, Serialize, ToSchema)]
pub struct Partner {
    pub id: Uuid,
    #[serde(flatten)]
    pub meta: VersionMeta,
    #[serde(flatten)]
    pub data: PartnerData,
}

impl TryFrom<&Version> for Partner {
    type Error = ApiError;

    fn try_from(version: &Version) -> Result<Self, ApiError> {
        Ok(Self {
            id: version.entity_id,
            meta: version.into(),
            data: restore(version)?,
        })
    }
}

/// One page of partners.
#[derive(Debug, Serialize, ToSchema)]
pub struct PartnerPage {
    pub items: Vec<Partner>,
    pub page: u32,
    pub per_page: u32,
    /// Total number of matching partners over all pages.
    pub total: u64,
}

impl From<Page<Partner>> for PartnerPage {
    fn from(page: Page<Partner>) -> Self {
        Self {
            items: page.items,
            page: page.page,
            per_page: page.per_page,
            total: page.total,
        }
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
    /// Search term (name, number, email, VAT id, city, contact names).
    pub search: Option<String>,
    /// Only `customer` or only `supplier` partners.
    pub kind: Option<String>,
    /// Only partners of this source; `federated` is the only value (partners saved before E04-04 carry no source).
    pub source: Option<String>,
    /// Include archived partners (default `false`).
    pub include_archived: Option<bool>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AsOfParams {
    /// Show the version that was valid at this time (RFC 3339, e.g. `2026-03-01T00:00:00Z`); default: current.
    pub as_of: Option<String>,
}

pub(crate) fn validate(mut data: PartnerData) -> Result<PartnerData, ApiError> {
    let mut check = Check::default();
    if !data.customer && !data.supplier {
        check.error(
            "customer",
            "the partner must be a customer, a supplier or both",
        );
    }
    check.required("name", &mut data.name, 200);
    check.optional("number", &mut data.number, 40);
    check.address("address", &mut data.address, false);
    check.email("email", &mut data.email);
    check.optional("phone", &mut data.phone, 50);
    check.optional_format(
        "vat_id",
        &mut data.vat_id,
        14,
        is_valid_vat_id,
        "must be a VAT identification number such as DE123456789",
    );
    check.optional("buyer_reference", &mut data.buyer_reference, 100);
    if data
        .payment_terms_days
        .is_some_and(|days| days > MAX_PAYMENT_TERM_DAYS)
    {
        check.error(
            "payment_terms_days",
            format!("must be between 0 and {MAX_PAYMENT_TERM_DAYS}"),
        );
    }
    if data.contacts.len() > MAX_CONTACTS {
        check.error(
            "contacts",
            format!("must have at most {MAX_CONTACTS} entries"),
        );
    }
    for (index, contact) in data.contacts.iter_mut().enumerate() {
        let field = |name: &str| format!("contacts[{index}].{name}");
        check.required(&field("name"), &mut contact.name, 200);
        check.optional(&field("role"), &mut contact.role, 100);
        check.email(&field("email"), &mut contact.email);
        check.optional(&field("phone"), &mut contact.phone, 50);
    }
    check.optional("notes", &mut data.notes, 2000);
    check.finish()?;
    Ok(data)
}

pub(crate) fn snapshot(data: &PartnerData) -> Result<Snapshot, ApiError> {
    let contacts = data.contacts.iter().map(|contact| contact.name.as_str());
    let parts = [
        Some(data.name.as_str()),
        data.number.as_deref(),
        data.email.as_deref(),
        data.vat_id.as_deref(),
        data.address.city.as_deref(),
        data.federation_domain.as_deref(),
    ]
    .into_iter()
    .chain(contacts.map(Some));
    Ok(Snapshot {
        title: data.name.clone(),
        search: search_text(parts),
        archived: data.archived,
        data: serde_json::to_value(data).map_err(ApiError::internal)?,
    })
}

/// Lists the current partners (ordered by name).
#[utoipa::path(
    get,
    path = "/api/v1/partners",
    tag = "partners",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of partners", body = PartnerPage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_partners(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<PartnerPage>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let flag = match params.kind.as_deref() {
        None => None,
        Some(kind @ ("customer" | "supplier")) => Some(kind.to_owned()),
        Some(_) => {
            return Err(ApiError::validation(vec![crate::error::FieldError::new(
                "kind",
                "must be `customer` or `supplier`",
            )]));
        }
    };
    let property = match params.source.as_deref() {
        None => None,
        Some("federated") => Some((
            "source".to_owned(),
            PartnerSource::Federated.as_str().to_owned(),
        )),
        Some(_) => {
            return Err(ApiError::validation(vec![crate::error::FieldError::new(
                "source",
                "must be `federated`",
            )]));
        }
    };
    let filter = ListFilter {
        search: params
            .search
            .as_deref()
            .map(|term| term.trim().to_lowercase())
            .filter(|term| !term.is_empty()),
        flag,
        property,
        include_archived: params.include_archived.unwrap_or(false),
    };
    let (versions, total) = MasterData::new(state.db)
        .list(EntityType::Partner, &filter, page.limit(), page.offset())
        .await?;
    let items = versions
        .iter()
        .map(Partner::try_from)
        .collect::<Result<_, _>>()?;
    Ok(Json(Page::new(items, page, total).into()))
}

/// Creates a business partner.
#[utoipa::path(
    post,
    path = "/api/v1/partners",
    tag = "partners",
    security(("bearer" = [])),
    request_body = PartnerData,
    responses(
        (status = 201, description = "The partner was created", body = Partner),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn create_partner(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<PartnerData>,
) -> Result<(StatusCode, Json<Partner>), ApiError> {
    identity.require(Permission::MasterDataWrite)?;
    let mut data = validate(request)?;
    data.source = PartnerSource::Local;
    data.federation_domain = None;
    let saved = MasterData::new(state.db)
        .save(
            EntityType::Partner,
            Uuid::new_v4(),
            &snapshot(&data)?,
            &identity.actor(),
            true,
        )
        .await?
        .ok_or_else(|| ApiError::internal("the partner was not created"))?;
    Ok((
        StatusCode::CREATED,
        Json(Partner::try_from(&saved.version)?),
    ))
}

/// One partner: the current version or the one valid at `as_of`.
#[utoipa::path(
    get,
    path = "/api/v1/partners/{id}",
    tag = "partners",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Partner id"), AsOfParams),
    responses(
        (status = 200, description = "The partner", body = Partner),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The partner does not exist (or did not at `as_of`)",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid `as_of`",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_partner(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
    ApiQuery(params): ApiQuery<AsOfParams>,
) -> Result<Json<Partner>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let id = parse_id("partner", &id)?;
    let as_of = parse_as_of(params.as_of.as_deref())?;
    let version = MasterData::new(state.db)
        .get(EntityType::Partner, id, as_of)
        .await?
        .ok_or_else(|| ApiError::not_found("the partner does not exist"))?;
    Ok(Json(Partner::try_from(&version)?))
}

/// Replaces the data of a partner by a new version (saving unchanged data creates none). Set `archived` to hide the
/// partner; partners are never deleted.
#[utoipa::path(
    put,
    path = "/api/v1/partners/{id}",
    tag = "partners",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Partner id")),
    request_body = PartnerData,
    responses(
        (status = 200, description = "The current version of the partner", body = Partner),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The partner does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn update_partner(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
    ApiJson(request): ApiJson<PartnerData>,
) -> Result<Json<Partner>, ApiError> {
    identity.require(Permission::MasterDataWrite)?;
    let id = parse_id("partner", &id)?;
    let data = validate(request)?;
    let saved = MasterData::new(state.db)
        .update(
            EntityType::Partner,
            id,
            &identity.actor(),
            false,
            |current| {
                let mut data = data;
                if let Some(current) = current {
                    let current: PartnerData = restore(current)?;
                    data.source = current.source;
                    data.federation_domain = current.federation_domain;
                }
                snapshot(&data)
            },
        )
        .await?
        .ok_or_else(|| ApiError::not_found("the partner does not exist"))?;
    Ok(Json(Partner::try_from(&saved.version)?))
}

/// All versions of a partner, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/partners/{id}/history",
    tag = "partners",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Partner id")),
    responses(
        (status = 200, description = "The versions of the partner", body = Vec<Partner>),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The partner does not exist",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn partner_history(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<Vec<Partner>>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let id = parse_id("partner", &id)?;
    let versions = MasterData::new(state.db)
        .history(EntityType::Partner, id)
        .await?;
    if versions.is_empty() {
        return Err(ApiError::not_found("the partner does not exist"));
    }
    Ok(Json(
        versions
            .iter()
            .map(Partner::try_from)
            .collect::<Result<_, _>>()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data(value: serde_json::Value) -> Result<PartnerData, ApiError> {
        validate(serde_json::from_value(value).unwrap())
    }

    #[test]
    fn a_partner_needs_a_role_and_a_name() {
        let problem = data(json!({"name": " "})).unwrap_err().into_problem();
        let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["customer", "name"]);
        assert!(data(json!({"name": "Acme", "supplier": true})).is_ok());
    }

    #[test]
    fn contacts_and_formats_are_checked() {
        let problem = data(json!({
            "name": "Acme", "customer": true,
            "vat_id": "123", "payment_terms_days": 366, "email": "x",
            "contacts": [{"name": ""}, {"name": "Bo", "email": "bo"}],
        }))
        .unwrap_err()
        .into_problem();
        let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "email",
                "vat_id",
                "payment_terms_days",
                "contacts[0].name",
                "contacts[1].email"
            ]
        );
    }

    #[test]
    fn the_search_text_covers_the_identifying_fields() {
        let data = data(json!({
            "name": "Müller", "customer": true, "number": "K-1", "vat_id": "DE123456789",
            "address": {"city": "Köln"}, "contacts": [{"name": "Eva"}],
        }))
        .unwrap();
        assert_eq!(
            snapshot(&data).unwrap().search,
            "müller k-1 de123456789 köln eva"
        );
    }
}
