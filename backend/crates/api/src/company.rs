//! The company (E04-01): the tenant's own master data. Every change creates a new version (E04-05), so documents
//! keep the sender data of their document date. Reading needs `masterdata.read`, changing `settings.manage`.

use axum::{Json, extract::State};
use fedifinance_domain::{
    auth::Permission,
    masterdata::{
        is_valid_bic, is_valid_currency, is_valid_hex_color, is_valid_vat_id, normalize_iban,
    },
};
use fedifinance_infra::masterdata::{COMPANY_ID, EntityType, MasterData, Snapshot, Version};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, Problem},
    extract::{ApiJson, ApiQuery},
    masterdata::{Address, Check, VersionMeta, parse_as_of, restore, search_text},
};

const MAX_BANK_ACCOUNTS: usize = 10;
const MAX_MANAGING_DIRECTORS: usize = 20;

/// Legal form of the company. It decides which features and processes apply (E04-02, E09).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LegalForm {
    SoleProprietor,
    Freelancer,
    /// Gesellschaft bürgerlichen Rechts.
    Gbr,
    Ohg,
    Kg,
    /// Unternehmergesellschaft (haftungsbeschränkt).
    Ug,
    Gmbh,
    /// Eingetragener Verein.
    Ev,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct BankAccount {
    pub account_holder: Option<String>,
    pub bank_name: Option<String>,
    /// Stored without spaces in upper case; the check digits are verified.
    #[schema(example = "DE89370400440532013000")]
    pub iban: String,
    #[schema(example = "COBADEFFXXX")]
    pub bic: Option<String>,
}

/// Look of the company's documents (PDFCraft zone *Absender & Aussehen*, E07-03). The logo and the signature image
/// follow with the file storage.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Appearance {
    /// Name of the document design.
    pub design: Option<String>,
    /// Accent colour as `#rrggbb`.
    #[schema(example = "#0b57d0")]
    pub accent_color: Option<String>,
    /// Name of the font.
    pub font: Option<String>,
    pub intro_text: Option<String>,
    pub closing_text: Option<String>,
    pub footer_text: Option<String>,
}

/// The data of the company. Required on business letters: name, legal form, address, registration and managing
/// directors, as far as they apply to the legal form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct CompanyData {
    #[schema(example = "Acme GmbH")]
    pub name: String,
    pub legal_form: LegalForm,
    pub address: Address,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    /// USt-IdNr., e.g. `DE123456789`.
    #[schema(example = "DE123456789")]
    pub vat_id: Option<String>,
    /// Steuernummer of the tax office.
    pub tax_number: Option<String>,
    /// Registergericht, e.g. `Amtsgericht München`.
    pub register_court: Option<String>,
    /// Registernummer, e.g. `HRB 12345`.
    pub register_number: Option<String>,
    /// Geschäftsführer, Vorstand or personally liable partners.
    #[serde(default)]
    pub managing_directors: Vec<String>,
    #[serde(default)]
    pub bank_accounts: Vec<BankAccount>,
    /// First month of the fiscal year (1 to 12, default 1).
    #[serde(default = "default_fiscal_year_start")]
    #[schema(default = 1, minimum = 1, maximum = 12)]
    pub fiscal_year_start_month: u8,
    /// ISO 4217 currency code (default `EUR`).
    #[serde(default = "default_currency")]
    #[schema(default = "EUR")]
    pub currency: String,
    #[serde(default)]
    pub appearance: Appearance,
}

fn default_fiscal_year_start() -> u8 {
    1
}

fn default_currency() -> String {
    "EUR".to_owned()
}

/// A version of the company.
#[derive(Debug, Serialize, ToSchema)]
pub struct Company {
    #[serde(flatten)]
    pub meta: VersionMeta,
    #[serde(flatten)]
    pub data: CompanyData,
}

impl TryFrom<&Version> for Company {
    type Error = ApiError;

    fn try_from(version: &Version) -> Result<Self, ApiError> {
        Ok(Self {
            meta: version.into(),
            data: restore(version)?,
        })
    }
}

/// What the shell needs about the tenant (E04-13): only the display name, readable by every signed-in user.
#[derive(Debug, Serialize, ToSchema)]
pub struct Tenant {
    /// Name of the company; empty until the company is configured (the UI then shows the product name).
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AsOfParams {
    /// Show the version that was valid at this time (RFC 3339, e.g. `2026-03-01T00:00:00Z`); default: current.
    pub as_of: Option<String>,
}

fn validate(mut data: CompanyData) -> Result<CompanyData, ApiError> {
    let mut check = Check::default();
    check.required("name", &mut data.name, 200);
    check.address("address", &mut data.address, true);
    check.email("email", &mut data.email);
    check.optional("phone", &mut data.phone, 50);
    check.optional("website", &mut data.website, 200);
    check.optional_format(
        "vat_id",
        &mut data.vat_id,
        14,
        is_valid_vat_id,
        "must be a VAT identification number such as DE123456789",
    );
    check.optional("tax_number", &mut data.tax_number, 30);
    check.optional("register_court", &mut data.register_court, 100);
    check.optional("register_number", &mut data.register_number, 50);
    check.texts(
        "managing_directors",
        &mut data.managing_directors,
        MAX_MANAGING_DIRECTORS,
        200,
    );
    if data.bank_accounts.len() > MAX_BANK_ACCOUNTS {
        check.error(
            "bank_accounts",
            format!("must have at most {MAX_BANK_ACCOUNTS} entries"),
        );
    }
    for (index, account) in data.bank_accounts.iter_mut().enumerate() {
        let field = |name: &str| format!("bank_accounts[{index}].{name}");
        match normalize_iban(&account.iban) {
            Some(iban) => account.iban = iban,
            None => check.error(field("iban"), "must be a valid IBAN"),
        }
        check.optional(&field("account_holder"), &mut account.account_holder, 200);
        check.optional(&field("bank_name"), &mut account.bank_name, 200);
        account.bic = account
            .bic
            .take()
            .map(|bic| bic.trim().to_ascii_uppercase());
        check.optional_format(
            &field("bic"),
            &mut account.bic,
            11,
            is_valid_bic,
            "must be a valid BIC",
        );
    }
    if !(1..=12).contains(&data.fiscal_year_start_month) {
        check.error("fiscal_year_start_month", "must be between 1 and 12");
    }
    data.currency = data.currency.trim().to_ascii_uppercase();
    if !is_valid_currency(&data.currency) {
        check.error("currency", "must be an ISO 4217 currency code, e.g. EUR");
    }
    let appearance = &mut data.appearance;
    check.optional("appearance.design", &mut appearance.design, 50);
    check.optional_format(
        "appearance.accent_color",
        &mut appearance.accent_color,
        7,
        is_valid_hex_color,
        "must be a colour like #0b57d0",
    );
    check.optional("appearance.font", &mut appearance.font, 50);
    check.optional("appearance.intro_text", &mut appearance.intro_text, 2000);
    check.optional(
        "appearance.closing_text",
        &mut appearance.closing_text,
        2000,
    );
    check.optional("appearance.footer_text", &mut appearance.footer_text, 1000);
    check.finish()?;
    Ok(data)
}

fn snapshot(data: &CompanyData) -> Result<Snapshot, ApiError> {
    Ok(Snapshot {
        title: data.name.clone(),
        search: search_text([Some(data.name.as_str())]),
        archived: false,
        data: serde_json::to_value(data).map_err(ApiError::internal)?,
    })
}

/// The company, the current version or the one valid at `as_of`.
#[utoipa::path(
    get,
    path = "/api/v1/company",
    tag = "company",
    security(("bearer" = [])),
    params(AsOfParams),
    responses(
        (status = 200, description = "The company", body = Company),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The company is not configured yet (or was not at `as_of`)",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid `as_of`",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_company(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<AsOfParams>,
) -> Result<Json<Company>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let as_of = parse_as_of(params.as_of.as_deref())?;
    let version = MasterData::new(state.db)
        .get(EntityType::Company, COMPANY_ID, as_of)
        .await?
        .ok_or_else(|| ApiError::not_found("the company is not configured"))?;
    Ok(Json(Company::try_from(&version)?))
}

/// Sets the company data. Creates the company on first use; later calls create a new version, and saving unchanged
/// data creates none.
#[utoipa::path(
    put,
    path = "/api/v1/company",
    tag = "company",
    security(("bearer" = [])),
    request_body = CompanyData,
    responses(
        (status = 200, description = "The current version of the company", body = Company),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission settings.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn put_company(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<CompanyData>,
) -> Result<Json<Company>, ApiError> {
    identity.require(Permission::SettingsManage)?;
    let data = validate(request)?;
    let saved = MasterData::new(state.db)
        .save(
            EntityType::Company,
            COMPANY_ID,
            &snapshot(&data)?,
            &identity.actor(),
            true,
        )
        .await?
        .ok_or_else(|| ApiError::internal("the company was not created"))?;
    Ok(Json(Company::try_from(&saved.version)?))
}

/// All versions of the company, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/company/history",
    tag = "company",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The versions of the company", body = Vec<Company>),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn company_history(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Json<Vec<Company>>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let versions = MasterData::new(state.db)
        .history(EntityType::Company, COMPANY_ID)
        .await?;
    Ok(Json(
        versions
            .iter()
            .map(Company::try_from)
            .collect::<Result<_, _>>()?,
    ))
}

/// The tenant's display name for the shell. Every signed-in user may read it; no other company data is exposed.
#[utoipa::path(
    get,
    path = "/api/v1/tenant",
    tag = "company",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The tenant context", body = Tenant),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn tenant(
    State(state): State<AppState>,
    Authenticated(_identity): Authenticated,
) -> Result<Json<Tenant>, ApiError> {
    let version = MasterData::new(state.db)
        .get(EntityType::Company, COMPANY_ID, None)
        .await?;
    Ok(Json(Tenant {
        display_name: version.map(|version| version.title),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data(overrides: serde_json::Value) -> Result<CompanyData, ApiError> {
        let mut value = json!({
            "name": "  Acme GmbH ",
            "legal_form": "gmbh",
            "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München"},
        });
        for (key, field) in overrides.as_object().unwrap() {
            value[key] = field.clone();
        }
        validate(serde_json::from_value(value).unwrap())
    }

    #[test]
    fn minimal_input_gets_defaults_and_is_trimmed() {
        let data = data(json!({})).unwrap();
        assert_eq!(data.name, "Acme GmbH");
        assert_eq!(data.address.country, "DE");
        assert_eq!(
            (data.currency.as_str(), data.fiscal_year_start_month),
            ("EUR", 1)
        );
        assert!(data.bank_accounts.is_empty());
    }

    #[test]
    fn bank_accounts_are_normalised() {
        let data = data(json!({"bank_accounts": [
            {"iban": "de89 3704 0044 0532 0130 00", "bic": "cobadeffxxx", "bank_name": " "}
        ]}))
        .unwrap();
        let account = &data.bank_accounts[0];
        assert_eq!(account.iban, "DE89370400440532013000");
        assert_eq!(account.bic.as_deref(), Some("COBADEFFXXX"));
        assert_eq!(account.bank_name, None);
    }

    #[test]
    fn invalid_values_are_reported_per_field() {
        let problem = data(json!({
            "name": " ",
            "vat_id": "DE12",
            "fiscal_year_start_month": 13,
            "currency": "euro",
            "address": {"street": "x"},
            "bank_accounts": [{"iban": "DE00", "bic": "xx"}],
            "appearance": {"accent_color": "red"},
        }))
        .unwrap_err()
        .into_problem();
        let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "name",
                "address.postal_code",
                "address.city",
                "vat_id",
                "bank_accounts[0].iban",
                "bank_accounts[0].bic",
                "fiscal_year_start_month",
                "currency",
                "appearance.accent_color",
            ]
        );
    }
}
