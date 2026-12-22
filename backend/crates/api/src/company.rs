//! The company (E04-01): the tenant's own master data. Every change creates a new version (E04-05), so documents
//! keep the sender data of their document date. Reading needs `masterdata.read`, changing `settings.manage`.

use axum::{Json, extract::State};
use fedifinance_domain::{
    auth::Permission,
    masterdata::{
        is_valid_bic, is_valid_currency, is_valid_hex_color, is_valid_vat_id, normalize_iban,
    },
};
use fedifinance_infra::{
    masterdata::{COMPANY_ID, EntityType, MasterData, Snapshot, Version},
    postings::Postings,
};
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

impl LegalForm {
    /// The code of the legal form in the API and in the federation vocabulary.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SoleProprietor => "sole_proprietor",
            Self::Freelancer => "freelancer",
            Self::Gbr => "gbr",
            Self::Ohg => "ohg",
            Self::Kg => "kg",
            Self::Ug => "ug",
            Self::Gmbh => "gmbh",
            Self::Ev => "ev",
        }
    }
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

/// Media type of an uploaded image. Only raster formats: SVG could carry scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum ImageType {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
}

impl ImageType {
    /// Recognises PNG and JPEG by their signature; the declared content type is not trusted.
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else {
            None
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }
}

/// An image in the file storage (bucket `data`), addressed by its SHA-256. Set only through the upload endpoints;
/// `PUT /api/v1/company` keeps the current value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct StoredImage {
    /// SHA-256 of the content (lower-case hex).
    pub sha256: String,
    pub media_type: ImageType,
    /// Size in bytes.
    pub size: u32,
}

/// Look of the company's documents (PDFCraft zone *Absender & Aussehen*, E07-03).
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
    /// Logo (`PUT /api/v1/company/logo`); ignored in `PUT /api/v1/company`.
    #[serde(default)]
    pub logo: Option<StoredImage>,
    /// Signature image (`PUT /api/v1/company/signature`); ignored in `PUT /api/v1/company`.
    #[serde(default)]
    pub signature: Option<StoredImage>,
}

/// How the company is taxed for VAT (§ 19 UStG).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaxMode {
    /// Regelbesteuerung: VAT is charged and reported.
    #[default]
    Regular,
    /// Kleinunternehmer: no VAT is charged, invoices carry the note of § 19 UStG.
    SmallBusiness,
}

/// Chart of accounts (Kontenrahmen) of the bookkeeping, used from E06 on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartOfAccounts {
    Skr03,
    Skr04,
}

/// How often VAT returns are filed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VatPeriod {
    Monthly,
    Quarterly,
    Yearly,
}

/// Result of the onboarding assistant (E04-02): the tax profile of the company. It steers the follow-up features,
/// see [`Features`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct TaxProfile {
    #[serde(default)]
    pub tax_mode: TaxMode,
    pub chart_of_accounts: Option<ChartOfAccounts>,
    /// Filing period of the VAT returns; irrelevant for small businesses.
    pub vat_period: Option<VatPeriod>,
    /// The onboarding assistant was completed.
    #[serde(default)]
    pub onboarding_completed: bool,
}

/// Who may see a field of the company data once the federation exists (E05).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Only the company itself (default: data minimisation).
    #[default]
    Private,
    /// Linked business partners.
    Partner,
    /// Everyone who discovers the company.
    Public,
}

/// Visibility per group of fields (E04-06). The name and the legal form are always visible to partners, otherwise
/// no partner could be recognised. Everything else is private unless released.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FieldVisibility {
    #[serde(default)]
    pub address: Visibility,
    #[serde(default)]
    pub email: Visibility,
    #[serde(default)]
    pub phone: Visibility,
    #[serde(default)]
    pub website: Visibility,
    #[serde(default)]
    pub vat_id: Visibility,
    #[serde(default)]
    pub tax_number: Visibility,
    /// Registergericht and Registernummer.
    #[serde(default)]
    pub register: Visibility,
    #[serde(default)]
    pub managing_directors: Visibility,
    #[serde(default)]
    pub bank_accounts: Visibility,
}

/// Who receives company data through the federation (E05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// Anyone who discovers the company (actor profile, WebFinger).
    Public,
    /// A linked business partner.
    Partner,
}

impl Visibility {
    /// Whether a field with this visibility may be sent to `audience`.
    pub fn allows(self, audience: Audience) -> bool {
        match self {
            Self::Private => false,
            Self::Partner => audience == Audience::Partner,
            Self::Public => true,
        }
    }
}

/// The part of the company data released to an [`Audience`] (E04-06). The federation (E05) publishes only this, never
/// [`CompanyData`] itself; tax profile, appearance and internal settings are never shared.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SharedCompany {
    pub name: String,
    pub legal_form: LegalForm,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<Address>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vat_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub register_court: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub register_number: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub managing_directors: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bank_accounts: Vec<BankAccount>,
}

/// Kind of bookkeeping the legal form requires or allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Bookkeeping {
    /// Doppelte Buchführung with balance sheet (HGB).
    DoubleEntry,
    /// Einnahmenüberschussrechnung is possible (§ 4 Abs. 3 EStG); double entry stays optional.
    CashBasis,
}

/// Features derived from the legal form and the tax profile. Read-only; the legal rules are implemented to the best
/// knowledge and need a review by a tax advisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Features {
    pub bookkeeping: Bookkeeping,
    /// VAT is charged on invoices and reported (false for small businesses).
    pub charges_vat: bool,
    /// Invoices need the note on the small business exemption.
    pub small_business_note: bool,
    /// Registration data (court, number) belongs on business letters.
    pub register_details: bool,
}

impl CompanyData {
    /// The data released to `audience` according to [`FieldVisibility`]: name and legal form always, everything else
    /// only if its visibility allows it (private by default).
    pub fn shared_with(&self, audience: Audience) -> SharedCompany {
        let visibility = &self.visibility;
        let pick = |level: Visibility, value: &Option<String>| {
            level.allows(audience).then(|| value.clone()).flatten()
        };
        let register = visibility.register.allows(audience);
        SharedCompany {
            name: self.name.clone(),
            legal_form: self.legal_form,
            address: visibility
                .address
                .allows(audience)
                .then(|| self.address.clone()),
            email: pick(visibility.email, &self.email),
            phone: pick(visibility.phone, &self.phone),
            website: pick(visibility.website, &self.website),
            vat_id: pick(visibility.vat_id, &self.vat_id),
            tax_number: pick(visibility.tax_number, &self.tax_number),
            register_court: register.then(|| self.register_court.clone()).flatten(),
            register_number: register.then(|| self.register_number.clone()).flatten(),
            managing_directors: if visibility.managing_directors.allows(audience) {
                self.managing_directors.clone()
            } else {
                Vec::new()
            },
            bank_accounts: if visibility.bank_accounts.allows(audience) {
                self.bank_accounts.clone()
            } else {
                Vec::new()
            },
        }
    }

    pub fn features(&self) -> Features {
        let register_details = !matches!(
            self.legal_form,
            LegalForm::SoleProprietor | LegalForm::Freelancer | LegalForm::Gbr | LegalForm::Ev
        );
        let bookkeeping = match self.legal_form {
            LegalForm::Ohg | LegalForm::Kg | LegalForm::Ug | LegalForm::Gmbh => {
                Bookkeeping::DoubleEntry
            }
            LegalForm::SoleProprietor | LegalForm::Freelancer | LegalForm::Gbr | LegalForm::Ev => {
                Bookkeeping::CashBasis
            }
        };
        let small = self.tax.tax_mode == TaxMode::SmallBusiness;
        Features {
            bookkeeping,
            charges_vat: !small,
            small_business_note: small,
            register_details,
        }
    }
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
    /// Tax profile from the onboarding assistant (E04-02).
    #[serde(default)]
    pub tax: TaxProfile,
    /// Which data is released for the federation (E04-06); everything is private by default.
    #[serde(default)]
    pub visibility: FieldVisibility,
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
    /// Derived from the legal form and the tax profile.
    pub features: Features,
}

impl TryFrom<&Version> for Company {
    type Error = ApiError;

    fn try_from(version: &Version) -> Result<Self, ApiError> {
        let data: CompanyData = restore(version)?;
        Ok(Self {
            meta: version.into(),
            features: data.features(),
            data,
        })
    }
}

/// What the shell needs about the tenant (E04-13): only the display name and the logo, readable by every signed-in
/// user.
#[derive(Debug, Serialize, ToSchema)]
pub struct Tenant {
    /// Name of the company; empty until the company is configured (the UI then shows the product name).
    pub display_name: Option<String>,
    /// Where the logo is downloaded (authenticated; send the Authorization header); empty without logo (the UI then shows the product logo).
    #[schema(example = "/api/v1/tenant/logo?v=9f86d081884c7d65")]
    pub logo_url: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AsOfParams {
    /// Show the version that was valid at this time (RFC 3339, e.g. `2026-03-01T00:00:00Z`); default: current.
    pub as_of: Option<String>,
}

pub(crate) fn validate(mut data: CompanyData) -> Result<CompanyData, ApiError> {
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
    for (field, image) in [
        ("appearance.logo", &appearance.logo),
        ("appearance.signature", &appearance.signature),
    ] {
        if image
            .as_ref()
            .is_some_and(|image| !is_sha256_hex(&image.sha256))
        {
            check.error(
                format!("{field}.sha256"),
                "must be a SHA-256 in lower-case hex",
            );
        }
    }
    if data.tax.tax_mode == TaxMode::SmallBusiness && data.tax.vat_period.is_some() {
        check.error(
            "tax.vat_period",
            "must be empty for small businesses, they file no VAT returns",
        );
    }
    check.finish()?;
    Ok(data)
}

pub(crate) fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn snapshot(data: &CompanyData) -> Result<Snapshot, ApiError> {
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
        (status = 422, description = "Invalid values, or a changed fiscal year start or currency after the first posting",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn put_company(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<CompanyData>,
) -> Result<Json<Company>, ApiError> {
    identity.require(Permission::SettingsManage)?;
    let mut data = validate(request)?;
    let posted = Postings::new(state.db.clone()).any().await?;
    let saved = MasterData::new(state.db.clone())
        .update(
            EntityType::Company,
            COMPANY_ID,
            &identity.actor(),
            true,
            |current| {
                // Images are managed by their own endpoints; a form that does not know them must not remove them.
                // Taken from the version read under the entity lock, so that a concurrent upload is not lost.
                keep_images(&mut data, current)?;
                if posted {
                    check_locked_by_postings(&data, current)?;
                }
                snapshot(&data)
            },
        )
        .await?
        .ok_or_else(|| ApiError::internal("the company was not created"))?;
    if saved.changed
        && let Some(federation) = &state.federation
    {
        federation.announce_company_change();
    }
    Ok(Json(Company::try_from(&saved.version)?))
}

/// Copies logo and signature of the current version (none without one) into `data`.
pub(crate) fn keep_images(
    data: &mut CompanyData,
    current: Option<&Version>,
) -> Result<(), ApiError> {
    let current = current.map(restore::<CompanyData>).transpose()?;
    data.appearance.logo = current.as_ref().and_then(|c| c.appearance.logo.clone());
    data.appearance.signature = current.and_then(|c| c.appearance.signature);
    Ok(())
}

/// Once something is posted, the fiscal year start and the currency are fixed: the entries are assigned to periods,
/// and their amounts are in this currency (E06-02).
fn check_locked_by_postings(data: &CompanyData, current: Option<&Version>) -> Result<(), ApiError> {
    let Some(current) = current.map(restore::<CompanyData>).transpose()? else {
        return Ok(());
    };
    let mut check = Check::default();
    if data.fiscal_year_start_month != current.fiscal_year_start_month {
        check.error(
            "fiscal_year_start_month",
            "cannot be changed after the first posting",
        );
    }
    if data.currency != current.currency {
        check.error("currency", "cannot be changed after the first posting");
    }
    check.finish()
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

/// The tenant's display name and logo for the shell. Every signed-in user may read it; no other company data is
/// exposed.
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
    let logo = match &version {
        Some(version) => restore::<CompanyData>(version)?.appearance.logo,
        None => None,
    };
    Ok(Json(Tenant {
        display_name: version.map(|version| version.title),
        logo_url: logo.map(|logo| format!("/api/v1/tenant/logo?v={}", &logo.sha256[..16])),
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
    fn private_fields_are_never_shared() {
        let data = data(json!({
            "email": "info@acme.example",
            "phone": "+49 89 1",
            "vat_id": "DE123456789",
            "tax_number": "143/123/45678",
            "register_court": "Amtsgericht München",
            "register_number": "HRB 1",
            "managing_directors": ["Erika Muster"],
            "bank_accounts": [{"iban": "DE89370400440532013000"}],
            "visibility": {"email": "public", "vat_id": "partner", "register": "partner",
                "address": "public"},
        }))
        .unwrap();

        let public = data.shared_with(Audience::Public);
        assert_eq!(public.name, "Acme GmbH");
        assert_eq!(public.email.as_deref(), Some("info@acme.example"));
        assert!(public.address.is_some());
        assert_eq!(
            (&public.vat_id, &public.register_number, &public.phone),
            (&None, &None, &None)
        );

        let partner = data.shared_with(Audience::Partner);
        assert_eq!(partner.vat_id.as_deref(), Some("DE123456789"));
        assert_eq!(
            partner.register_court.as_deref(),
            Some("Amtsgericht München")
        );
        assert_eq!((&partner.tax_number, &partner.phone), (&None, &None));
        assert!(partner.managing_directors.is_empty() && partner.bank_accounts.is_empty());

        // Default: nothing but name and legal form leaves the instance.
        let mut hidden = data.clone();
        hidden.visibility = FieldVisibility::default();
        let json = serde_json::to_value(hidden.shared_with(Audience::Partner)).unwrap();
        assert_eq!(json, json!({"name": "Acme GmbH", "legal_form": "gmbh"}));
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
