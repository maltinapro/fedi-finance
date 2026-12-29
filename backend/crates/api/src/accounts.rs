//! The chart of accounts (E06-01): the accounts of the bookkeeping, imported from the bundled standard charts
//! SKR03/SKR04 or created by hand. Accounts are never deleted, only deactivated (GoBD). Reading needs
//! `bookings.read`, writing `bookings.write`.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use fedifinance_domain::{
    accounts::{self, AccountType, StandardChart},
    auth::Permission,
};
use fedifinance_infra::{
    accounts::{
        AccountChange, AccountFilter, Accounts, ImportOutcome, ResetOutcome, StoredAccount, Updated,
    },
    masterdata::{COMPANY_ID, EntityType, MasterData},
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::Authenticated,
    company::{ChartOfAccounts, CompanyData},
    error::{ApiError, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    masterdata::{Check, restore},
    pagination::{Page, PageParams},
};

/// The kind of an account (Kontoart).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    /// Assets (Aktiva): fixed assets, receivables, bank, cash, input VAT. The balance normally lies on the debit side.
    Asset,
    /// Liabilities (Passiva): payables, provisions, output VAT. The balance normally lies on the credit side.
    Liability,
    /// Equity (Eigenkapital), including private withdrawals and contributions. Credit side.
    Equity,
    /// Revenue (Erträge, Erlöse). Credit side.
    Revenue,
    /// Expenses (Aufwendungen). Debit side.
    Expense,
    /// Carry-forward and statistical accounts: not part of the balance sheet or the profit and loss.
    Statistical,
}

impl From<AccountType> for AccountKind {
    fn from(account_type: AccountType) -> Self {
        match account_type {
            AccountType::Asset => AccountKind::Asset,
            AccountType::Liability => AccountKind::Liability,
            AccountType::Equity => AccountKind::Equity,
            AccountType::Revenue => AccountKind::Revenue,
            AccountType::Expense => AccountKind::Expense,
            AccountType::Statistical => AccountKind::Statistical,
        }
    }
}

impl From<AccountKind> for AccountType {
    fn from(kind: AccountKind) -> Self {
        match kind {
            AccountKind::Asset => AccountType::Asset,
            AccountKind::Liability => AccountType::Liability,
            AccountKind::Equity => AccountType::Equity,
            AccountKind::Revenue => AccountType::Revenue,
            AccountKind::Expense => AccountType::Expense,
            AccountKind::Statistical => AccountType::Statistical,
        }
    }
}

impl From<ChartOfAccounts> for StandardChart {
    fn from(chart: ChartOfAccounts) -> Self {
        match chart {
            ChartOfAccounts::Skr03 => StandardChart::Skr03,
            ChartOfAccounts::Skr04 => StandardChart::Skr04,
        }
    }
}

impl From<StandardChart> for ChartOfAccounts {
    fn from(chart: StandardChart) -> Self {
        match chart {
            StandardChart::Skr03 => ChartOfAccounts::Skr03,
            StandardChart::Skr04 => ChartOfAccounts::Skr04,
        }
    }
}

/// An account of the chart of accounts.
#[derive(Debug, Serialize, ToSchema)]
pub struct Account {
    /// Account number, 4 to 8 digits; leading zeros are significant.
    #[schema(example = "1200")]
    pub number: String,
    #[schema(example = "Bank")]
    pub name: String,
    #[serde(rename = "type")]
    pub account_type: AccountKind,
    /// The standard chart the account was imported from; empty for accounts that were created by hand.
    pub chart: Option<ChartOfAccounts>,
    /// Inactive accounts are hidden from lists and selections; they are never deleted.
    pub active: bool,
    /// Who created the account (`user:<id>`).
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// Who changed the account last (`user:<id>`).
    pub updated_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

impl TryFrom<StoredAccount> for Account {
    type Error = ApiError;

    fn try_from(stored: StoredAccount) -> Result<Self, ApiError> {
        let account_type = stored.kind()?.into();
        let chart = stored
            .chart
            .as_deref()
            .map(|code| {
                StandardChart::from_name(code)
                    .map(ChartOfAccounts::from)
                    .ok_or_else(|| ApiError::internal(format!("unknown chart {code}")))
            })
            .transpose()?;
        Ok(Self {
            number: stored.number,
            name: stored.name,
            account_type,
            chart,
            active: stored.active,
            created_by: stored.created_by,
            created_at: stored.created_at,
            updated_by: stored.updated_by,
            updated_at: stored.updated_at,
        })
    }
}

/// One page of accounts.
#[derive(Debug, Serialize, ToSchema)]
pub struct AccountPage {
    pub items: Vec<Account>,
    pub page: u32,
    pub per_page: u32,
    /// Total number of matching accounts over all pages.
    pub total: u64,
}

impl From<Page<Account>> for AccountPage {
    fn from(page: Page<Account>) -> Self {
        Self {
            items: page.items,
            page: page.page,
            per_page: page.per_page,
            total: page.total,
        }
    }
}

/// A new account.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewAccount {
    /// Account number, 4 to 8 digits; it cannot be changed later.
    #[schema(example = "12000")]
    pub number: String,
    #[schema(example = "Sparkasse")]
    pub name: String,
    #[serde(rename = "type")]
    pub account_type: AccountKind,
}

/// The changeable data of an account. The number, the standard chart and the creator stay as they are.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AccountUpdate {
    pub name: String,
    #[serde(rename = "type")]
    pub account_type: AccountKind,
    /// `false` deactivates the account.
    pub active: bool,
}

/// Which standard chart to import.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportChart {
    /// The standard chart; default: the chart of accounts of the company's tax profile.
    pub chart: Option<ChartOfAccounts>,
}

/// Result of the import of a standard chart.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChartImported {
    pub chart: ChartOfAccounts,
    /// Accounts that were added.
    pub added: u64,
    /// Accounts of the chart that already existed and were left as they are.
    pub skipped: u64,
}

/// Result of resetting the chart of accounts.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChartReset {
    /// Accounts that were deleted.
    pub deleted: u64,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
    /// Search term: the beginning of the number or a part of the name.
    pub search: Option<String>,
    /// Only accounts of this type.
    #[serde(rename = "type")]
    #[param(rename = "type")]
    pub account_type: Option<AccountKind>,
    /// Include inactive accounts (default `false`).
    pub include_inactive: Option<bool>,
}

fn validate_name(name: &mut String) -> Check {
    let mut check = Check::default();
    check.required("name", name, accounts::MAX_NAME_LEN);
    check
}

/// Lists the accounts, ordered by number.
#[utoipa::path(
    get,
    path = "/api/v1/accounts",
    tag = "accounts",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of accounts", body = AccountPage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_accounts(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<AccountPage>, ApiError> {
    identity.require(Permission::BookingsRead)?;
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let filter = AccountFilter {
        search: params
            .search
            .as_deref()
            .map(str::trim)
            .filter(|term| !term.is_empty())
            .map(str::to_owned),
        account_type: params.account_type.map(AccountType::from),
        include_inactive: params.include_inactive.unwrap_or(false),
    };
    let (stored, total) = Accounts::new(state.db)
        .list(&filter, page.limit(), page.offset())
        .await?;
    let items = stored
        .into_iter()
        .map(Account::try_from)
        .collect::<Result<_, _>>()?;
    Ok(Json(Page::new(items, page, total).into()))
}

/// Creates an account.
#[utoipa::path(
    post,
    path = "/api/v1/accounts",
    tag = "accounts",
    security(("bearer" = [])),
    request_body = NewAccount,
    responses(
        (status = 201, description = "The account was created", body = Account),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "An account with this number exists already",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn create_account(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<NewAccount>,
) -> Result<(StatusCode, Json<Account>), ApiError> {
    identity.require(Permission::BookingsWrite)?;
    let mut name = request.name;
    let mut check = validate_name(&mut name);
    let number = request.number.trim().to_owned();
    if !accounts::is_valid_number(&number) {
        check.error(
            "number",
            format!(
                "must consist of {} to {} digits",
                accounts::MIN_NUMBER_LEN,
                accounts::MAX_NUMBER_LEN
            ),
        );
    }
    check.finish()?;
    let created = Accounts::new(state.db)
        .create(
            &number,
            &name,
            request.account_type.into(),
            &identity.actor(),
        )
        .await?
        .ok_or_else(|| ApiError::conflict(format!("the account {number} exists already")))?;
    Ok((StatusCode::CREATED, Json(created.try_into()?)))
}

/// One account.
#[utoipa::path(
    get,
    path = "/api/v1/accounts/{number}",
    tag = "accounts",
    security(("bearer" = [])),
    params(("number" = String, Path, description = "Account number")),
    responses(
        (status = 200, description = "The account", body = Account),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The account does not exist",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_account(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(number): Path<String>,
) -> Result<Json<Account>, ApiError> {
    identity.require(Permission::BookingsRead)?;
    let stored = Accounts::new(state.db)
        .get(&number)
        .await?
        .ok_or_else(|| ApiError::not_found("the account does not exist"))?;
    Ok(Json(stored.try_into()?))
}

/// Changes name, type and active flag of an account (saving unchanged data changes nothing). The number cannot be
/// changed and accounts cannot be deleted: deactivate an account that is no longer needed. The type of an account with
/// postings cannot be changed either.
#[utoipa::path(
    put,
    path = "/api/v1/accounts/{number}",
    tag = "accounts",
    security(("bearer" = [])),
    params(("number" = String, Path, description = "Account number")),
    request_body = AccountUpdate,
    responses(
        (status = 200, description = "The account after the change", body = Account),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The account does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The type of an account with postings cannot be changed",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn update_account(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(number): Path<String>,
    ApiJson(request): ApiJson<AccountUpdate>,
) -> Result<Json<Account>, ApiError> {
    identity.require(Permission::BookingsWrite)?;
    let mut name = request.name;
    validate_name(&mut name).finish()?;
    let change = AccountChange {
        name,
        account_type: request.account_type.into(),
        active: request.active,
    };
    match Accounts::new(state.db)
        .update(&number, &change, &identity.actor())
        .await?
    {
        Updated::Account(stored) => Ok(Json(stored.try_into()?)),
        Updated::NotFound => Err(ApiError::not_found("the account does not exist")),
        Updated::TypeLocked => Err(ApiError::conflict(
            "the account has postings; its type cannot be changed",
        )),
    }
}

/// Imports a bundled standard chart (SKR03 or SKR04): adds the accounts that do not exist yet and leaves existing
/// accounts as they are, so the import can be repeated. The two standard charts are never mixed. The bundled charts
/// are a selection of the accounts a small business uses; further accounts are created with `POST /accounts`.
#[utoipa::path(
    post,
    path = "/api/v1/accounts/import",
    tag = "accounts",
    security(("bearer" = [])),
    request_body = ImportChart,
    responses(
        (status = 200, description = "The standard chart was imported", body = ChartImported),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "Accounts of the other standard chart exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "No chart given and none set in the tax profile of the company",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn import_chart(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<ImportChart>,
) -> Result<Json<ChartImported>, ApiError> {
    identity.require(Permission::BookingsWrite)?;
    let chart = match request.chart {
        Some(chart) => chart,
        None => {
            let version = MasterData::new(state.db.clone())
                .get(EntityType::Company, COMPANY_ID, None)
                .await?;
            let configured = match &version {
                Some(version) => restore::<CompanyData>(version)?.tax.chart_of_accounts,
                None => None,
            };
            configured.ok_or_else(|| {
                ApiError::validation(vec![FieldError::new(
                    "chart",
                    "is required while the tax profile of the company has no chart of accounts",
                )])
            })?
        }
    };
    let standard = StandardChart::from(chart);
    match Accounts::new(state.db)
        .import_standard(standard, &identity.actor())
        .await?
    {
        ImportOutcome::Imported { added, skipped } => Ok(Json(ChartImported {
            chart,
            added,
            skipped,
        })),
        ImportOutcome::OtherChart(other) => Err(ApiError::conflict(format!(
            "accounts of the chart {} exist already; the standard charts are not mixed",
            other.as_str().to_uppercase()
        ))),
    }
}

/// Deletes the whole chart of accounts (imported and own accounts) so that another chart can be imported, for example
/// after importing SKR 04 by mistake. Only possible while no account is used in a posting; afterwards accounts are
/// only deactivated (GoBD). The change is audited.
#[utoipa::path(
    delete,
    path = "/api/v1/accounts",
    tag = "accounts",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "All accounts were deleted", body = ChartReset),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "Accounts are used in postings and cannot be deleted",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn reset_chart(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Json<ChartReset>, ApiError> {
    identity.require(Permission::BookingsWrite)?;
    match Accounts::new(state.db).reset(&identity.actor()).await? {
        ResetOutcome::Deleted(deleted) => Ok(Json(ChartReset { deleted })),
        ResetOutcome::InUse => Err(ApiError::conflict(
            "the accounts are used in postings and cannot be deleted",
        )),
    }
}
