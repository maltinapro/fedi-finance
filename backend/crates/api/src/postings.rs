//! The journal (E06-02): double-entry postings with exact decimal amounts, including compound entries, and the fiscal
//! year of the company. Postings are never changed or deleted (GoBD). Reading needs `bookings.read`, posting
//! `bookings.write`.

use axum::{Json, extract::State, http::StatusCode};
use fedifinance_domain::{
    auth::Permission,
    posting::{self, Line, MAX_LINES, Side},
};
use fedifinance_infra::{
    masterdata::{COMPANY_ID, EntityType, MasterData},
    posting_rules::PostingRules,
    postings::{EntryFilter, NewEntry, PostOutcome, Postings, StoredEntry},
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::Authenticated,
    company::CompanyData,
    error::{ApiError, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    masterdata::{Check, restore},
    pagination::PageParams,
};

/// Longest Belegnummer of an entry.
const MAX_REFERENCE_LEN: usize = 64;
/// Longest booking text and counterparty of an entry.
pub const MAX_TEXT_LEN: usize = 200;
/// Actor of the changes the proposal model makes.
const MODEL_ACTOR: &str = "system";

/// Debit (Soll) or credit (Haben).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PostingSide {
    Debit,
    Credit,
}

impl From<PostingSide> for Side {
    fn from(side: PostingSide) -> Self {
        match side {
            PostingSide::Debit => Side::Debit,
            PostingSide::Credit => Side::Credit,
        }
    }
}

/// One line of a new posting.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewPostingLine {
    /// Number of an active account.
    #[schema(example = "4920")]
    pub account: String,
    pub side: PostingSide,
    /// Positive decimal amount with at most two decimal places, in the company's currency.
    #[schema(example = "119.00")]
    pub amount: String,
}

/// A new posting: at least one debit and one credit line with equal sums.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewPosting {
    /// Booking date (`YYYY-MM-DD`); it determines the fiscal year and period.
    #[schema(example = "2026-03-31")]
    pub booking_date: String,
    /// Number of the voucher (Belegnummer); no posting without voucher.
    #[schema(example = "ER-2026-0042")]
    pub reference: String,
    /// Booking text.
    #[schema(example = "Mobilfunk März")]
    pub text: String,
    /// Business partner or payee, as free text; helps the classification.
    #[schema(example = "Telekom Deutschland GmbH")]
    pub counterparty: Option<String>,
    pub lines: Vec<NewPostingLine>,
}

/// One line of a posting.
#[derive(Debug, Serialize, ToSchema)]
pub struct PostingLine {
    pub account: String,
    /// Current name of the account.
    pub account_name: String,
    pub side: PostingSide,
    /// Decimal amount with two decimal places.
    #[schema(example = "119.00")]
    pub amount: String,
}

/// An entry of the journal.
#[derive(Debug, Serialize, ToSchema)]
pub struct Posting {
    pub id: Uuid,
    /// The fiscal year, named after the calendar year in which it starts.
    pub fiscal_year: i32,
    /// Month within the fiscal year (1 to 12).
    pub period: u8,
    /// Sequential number within the fiscal year, without gaps.
    pub number: i64,
    /// `YYYY-MM-DD`.
    pub booking_date: String,
    pub reference: String,
    pub text: String,
    pub counterparty: Option<String>,
    pub lines: Vec<PostingLine>,
    /// The rule of the classification that applied when the entry was posted.
    pub rule_id: Option<Uuid>,
    /// Whether the entry uses the accounts of that rule; `false` is a correction the proposal model learns from.
    pub rule_followed: Option<bool>,
    /// Who posted it (`user:<id>`).
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

impl TryFrom<StoredEntry> for Posting {
    type Error = ApiError;

    fn try_from(entry: StoredEntry) -> Result<Self, ApiError> {
        let lines = entry
            .lines
            .into_iter()
            .map(|line| {
                let side = match Side::from_name(&line.side) {
                    Some(Side::Debit) => PostingSide::Debit,
                    Some(Side::Credit) => PostingSide::Credit,
                    None => return Err(ApiError::internal(format!("unknown side {}", line.side))),
                };
                Ok(PostingLine {
                    account: line.account,
                    account_name: line.account_name,
                    side,
                    amount: posting::format_cents(line.amount_cents),
                })
            })
            .collect::<Result<_, _>>()?;
        let header = entry.header;
        Ok(Self {
            id: header.id,
            fiscal_year: header.fiscal_year,
            period: u8::try_from(header.period).map_err(ApiError::internal)?,
            number: header.number,
            booking_date: header.booking_date.to_string(),
            reference: header.reference,
            text: header.text,
            counterparty: header.counterparty,
            lines,
            rule_id: header.rule_id,
            rule_followed: header.rule_followed,
            created_by: header.created_by,
            created_at: header.created_at,
        })
    }
}

/// One page of the journal.
#[derive(Debug, Serialize, ToSchema)]
pub struct PostingPage {
    pub items: Vec<Posting>,
    pub page: u32,
    pub per_page: u32,
    /// Total number of matching postings over all pages.
    pub total: u64,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
    /// Only postings of this fiscal year.
    pub fiscal_year: Option<i32>,
    /// Only postings of this period (1 to 12).
    pub period: Option<u8>,
    /// Only postings with a line on this account.
    pub account: Option<String>,
}

/// One period of a fiscal year.
#[derive(Debug, Serialize, ToSchema)]
pub struct PeriodRange {
    pub period: u8,
    /// First day (`YYYY-MM-DD`).
    pub start: String,
    /// Last day (`YYYY-MM-DD`).
    pub end: String,
}

/// A fiscal year of the company with its twelve monthly periods.
#[derive(Debug, Serialize, ToSchema)]
pub struct FiscalYear {
    /// Named after the calendar year in which it starts.
    pub year: i32,
    pub start: String,
    pub end: String,
    pub periods: Vec<PeriodRange>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FiscalYearParams {
    /// The fiscal year (default: the current one).
    pub year: Option<i32>,
}

/// The start of the fiscal year from the company data; postings need a company.
async fn fiscal_year_start(state: &AppState) -> Result<u8, ApiError> {
    let version = MasterData::new(state.db.clone())
        .get(EntityType::Company, COMPANY_ID, None)
        .await?
        .ok_or_else(|| ApiError::conflict("set up the company before posting"))?;
    Ok(restore::<CompanyData>(&version)?.fiscal_year_start_month)
}

fn valid_year(year: i32) -> bool {
    (1900..=2999).contains(&year)
}

/// The fiscal year with its periods.
#[utoipa::path(
    get,
    path = "/api/v1/fiscal-year",
    tag = "postings",
    security(("bearer" = [])),
    params(FiscalYearParams),
    responses(
        (status = 200, description = "The fiscal year", body = FiscalYear),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The company is not set up yet",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid year",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn fiscal_year(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<FiscalYearParams>,
) -> Result<Json<FiscalYear>, ApiError> {
    identity.require(Permission::BookingsRead)?;
    let start_month = fiscal_year_start(&state).await?;
    let year = params.year.unwrap_or_else(|| {
        posting::fiscal_period(OffsetDateTime::now_utc().date(), start_month).year
    });
    let periods = (1..=12)
        .map(|period| {
            posting::period_range(year, period, start_month)
                .filter(|_| valid_year(year))
                .map(|(start, end)| (period, start, end))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            ApiError::validation(vec![FieldError::new(
                "year",
                "must be between 1900 and 2999",
            )])
        })?;
    Ok(Json(FiscalYear {
        year,
        start: periods[0].1.to_string(),
        end: periods[11].2.to_string(),
        periods: periods
            .into_iter()
            .map(|(period, start, end)| PeriodRange {
                period,
                start: start.to_string(),
                end: end.to_string(),
            })
            .collect(),
    }))
}

/// Lists the journal, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/postings",
    tag = "postings",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of the journal", body = PostingPage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_postings(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<PostingPage>, ApiError> {
    identity.require(Permission::BookingsRead)?;
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let filter = EntryFilter {
        fiscal_year: params.fiscal_year,
        period: params.period,
        account: params
            .account
            .map(|account| account.trim().to_owned())
            .filter(|account| !account.is_empty()),
    };
    let (stored, total) = Postings::new(state.db)
        .list(&filter, page.limit(), page.offset())
        .await?;
    Ok(Json(PostingPage {
        items: stored
            .into_iter()
            .map(Posting::try_from)
            .collect::<Result<_, _>>()?,
        page: page.page,
        per_page: page.per_page,
        total,
    }))
}

/// Checks the request and turns it into the entry to post; all violations are reported at once.
fn validate(request: NewPosting, start_month: u8) -> Result<NewEntry, ApiError> {
    let mut check = Check::default();
    let mut reference = request.reference;
    let mut text = request.text;
    let mut counterparty = request.counterparty;
    check.required("reference", &mut reference, MAX_REFERENCE_LEN);
    check.required("text", &mut text, MAX_TEXT_LEN);
    check.optional("counterparty", &mut counterparty, MAX_TEXT_LEN);
    let date = posting::parse_date(request.booking_date.trim()).filter(|d| valid_year(d.year()));
    if date.is_none() {
        check.error("booking_date", "must be a date (YYYY-MM-DD)");
    }
    if request.lines.len() > MAX_LINES {
        check.error("lines", posting::PostingError::TooManyLines.to_string());
        check.finish()?;
        return Err(ApiError::internal("too many lines were accepted"));
    }
    let mut lines = Vec::with_capacity(request.lines.len());
    let mut complete = true;
    for (index, line) in request.lines.into_iter().enumerate() {
        let account = line.account.trim().to_owned();
        if account.is_empty() {
            check.error(format!("lines[{index}].account"), "is required");
        }
        match posting::parse_amount(line.amount.trim()) {
            Some(cents) => lines.push(Line {
                account,
                side: line.side.into(),
                cents,
            }),
            None => {
                complete = false;
                check.error(
                    format!("lines[{index}].amount"),
                    "must be a positive amount with at most two decimal places",
                );
            }
        }
    }
    if complete && let Err(error) = posting::check_entry(&lines) {
        check.error("lines", error.to_string());
    }
    check.finish()?;
    let date = date.ok_or_else(|| ApiError::internal("the date was not checked"))?;
    Ok(NewEntry {
        booking_date: date,
        period: posting::fiscal_period(date, start_month),
        reference,
        text,
        counterparty,
        lines,
    })
}

/// Posts an entry. Debit and credit must be equal; all accounts must exist and be active. The entry gets the next
/// number of its fiscal year and cannot be changed afterwards. The classification records which rule applied, and the
/// proposal model may propose a new rule, which needs approval.
#[utoipa::path(
    post,
    path = "/api/v1/postings",
    tag = "postings",
    security(("bearer" = [])),
    request_body = NewPosting,
    responses(
        (status = 201, description = "The entry was posted", body = Posting),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The company is not set up yet",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values, unbalanced lines or unusable accounts",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn create_posting(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<NewPosting>,
) -> Result<(StatusCode, Json<Posting>), ApiError> {
    identity.require(Permission::BookingsWrite)?;
    let start_month = fiscal_year_start(&state).await?;
    let entry = validate(request, start_month)?;
    let posted = match Postings::new(state.db.clone())
        .post(&entry, &identity.actor())
        .await?
    {
        PostOutcome::Posted(posted) => *posted,
        PostOutcome::UnusableAccounts(accounts) => {
            let errors = entry
                .lines
                .iter()
                .enumerate()
                .filter(|(_, line)| accounts.contains(&line.account))
                .map(|(index, _)| {
                    FieldError::new(
                        format!("lines[{index}].account"),
                        "the account does not exist or is inactive",
                    )
                })
                .collect();
            return Err(ApiError::validation(errors));
        }
    };
    // Learning is a separate step: the entry is posted even if it fails.
    if let Err(error) = PostingRules::new(state.db)
        .learn(posted.header.id, MODEL_ACTOR)
        .await
    {
        tracing::warn!(%error, posting = %posted.header.id, "could not learn from the posting");
    }
    Ok((StatusCode::CREATED, Json(posted.try_into()?)))
}
