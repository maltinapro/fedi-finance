//! The rules of the classification (E06-02). The rule engine runs only rules that a person wrote or approved; the
//! proposal model learns from postings and suggests rules, which wait for approval. Reading needs `bookings.read`,
//! managing rules `bookings.write`.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use fedifinance_domain::{
    auth::Permission,
    classification::{self, Subject},
};
use fedifinance_infra::posting_rules::{
    CreateRuleOutcome, DecideOutcome, Decision, PostingRules, StoredRule,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{Authenticated, Identity},
    error::{ApiError, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    masterdata::{Check, parse_id},
    pagination::PageParams,
    postings::MAX_TEXT_LEN,
};

/// The state of a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuleStatus {
    /// Suggested by the proposal model; does nothing until approved.
    Proposed,
    /// Runs in the rule engine.
    Active,
    Rejected,
    /// Was active and has been switched off or replaced.
    Retired,
}

impl RuleStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Active => "active",
            Self::Rejected => "rejected",
            Self::Retired => "retired",
        }
    }
}

/// Who wrote a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuleOrigin {
    Manual,
    /// Proposed by the model from postings.
    Learned,
}

/// A rule: postings whose counterparty or text contains the words of the pattern go to these accounts.
#[derive(Debug, Serialize, ToSchema)]
pub struct PostingRule {
    pub id: Uuid,
    /// Normalised words that must occur next to each other.
    #[schema(example = "telekom")]
    pub pattern: String,
    pub debit_account: String,
    pub debit_name: String,
    pub credit_account: String,
    pub credit_name: String,
    pub origin: RuleOrigin,
    pub status: RuleStatus,
    /// Learned rules: postings with the pattern and these accounts when the rule was proposed.
    pub support: u32,
    /// Learned rules: all postings with the pattern when the rule was proposed.
    pub total: u32,
    /// Postings the rule applied to that followed it.
    pub applied: u64,
    /// Postings the rule applied to that were booked differently.
    pub corrected: u64,
    /// For a proposal: the active rule with the same pattern that approving it switches off.
    pub replaces: Option<Uuid>,
    /// Who created it (`user:<id>`, or `system` for proposals).
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// Who approved, rejected or retired it.
    pub decided_by: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub decided_at: Option<OffsetDateTime>,
}

impl TryFrom<StoredRule> for PostingRule {
    type Error = ApiError;

    fn try_from(rule: StoredRule) -> Result<Self, ApiError> {
        let status = match rule.status.as_str() {
            "proposed" => RuleStatus::Proposed,
            "active" => RuleStatus::Active,
            "rejected" => RuleStatus::Rejected,
            "retired" => RuleStatus::Retired,
            other => return Err(ApiError::internal(format!("unknown rule status {other}"))),
        };
        let origin = match rule.origin.as_str() {
            "manual" => RuleOrigin::Manual,
            "learned" => RuleOrigin::Learned,
            other => return Err(ApiError::internal(format!("unknown rule origin {other}"))),
        };
        Ok(Self {
            id: rule.id,
            pattern: rule.pattern,
            debit_account: rule.debit_account,
            debit_name: rule.debit_name,
            credit_account: rule.credit_account,
            credit_name: rule.credit_name,
            origin,
            status,
            support: u32::try_from(rule.support).map_err(ApiError::internal)?,
            total: u32::try_from(rule.total).map_err(ApiError::internal)?,
            applied: u64::try_from(rule.applied).map_err(ApiError::internal)?,
            corrected: u64::try_from(rule.corrected).map_err(ApiError::internal)?,
            replaces: rule.replaces,
            created_by: rule.created_by,
            created_at: rule.created_at,
            decided_by: rule.decided_by,
            decided_at: rule.decided_at,
        })
    }
}

/// One page of rules.
#[derive(Debug, Serialize, ToSchema)]
pub struct PostingRulePage {
    pub items: Vec<PostingRule>,
    pub page: u32,
    pub per_page: u32,
    /// Total number of matching rules over all pages.
    pub total: u64,
}

/// A rule written by a person; it is active at once.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewPostingRule {
    /// 1 to 5 words; case, punctuation, numbers and filler words are ignored.
    #[schema(example = "Telekom")]
    pub pattern: String,
    pub debit_account: String,
    pub credit_account: String,
}

/// The rule that applies to a booking.
#[derive(Debug, Serialize, ToSchema)]
pub struct RuleMatch {
    pub rule: Option<PostingRule>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
    /// Only rules in this state.
    pub status: Option<RuleStatus>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MatchParams {
    /// Booking text.
    pub text: String,
    /// Business partner or payee.
    pub counterparty: Option<String>,
}

/// Lists the rules: proposals first, then active rules, then rejected and retired ones.
#[utoipa::path(
    get,
    path = "/api/v1/posting-rules",
    tag = "postings",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of rules", body = PostingRulePage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_posting_rules(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<PostingRulePage>, ApiError> {
    identity.require(Permission::BookingsRead)?;
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let (stored, total) = PostingRules::new(state.db)
        .list(
            params.status.map(RuleStatus::as_str),
            page.limit(),
            page.offset(),
        )
        .await?;
    Ok(Json(PostingRulePage {
        items: stored
            .into_iter()
            .map(PostingRule::try_from)
            .collect::<Result<_, _>>()?,
        page: page.page,
        per_page: page.per_page,
        total,
    }))
}

fn unusable(accounts: &[String], debit: &str) -> ApiError {
    ApiError::validation(
        accounts
            .iter()
            .map(|account| {
                FieldError::new(
                    if account == debit {
                        "debit_account"
                    } else {
                        "credit_account"
                    },
                    "the account does not exist or is inactive",
                )
            })
            .collect(),
    )
}

/// Creates a rule; it applies from now on to new postings.
#[utoipa::path(
    post,
    path = "/api/v1/posting-rules",
    tag = "postings",
    security(("bearer" = [])),
    request_body = NewPostingRule,
    responses(
        (status = 201, description = "The rule was created", body = PostingRule),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "An active rule with this pattern exists",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values or unusable accounts",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn create_posting_rule(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<NewPostingRule>,
) -> Result<(StatusCode, Json<PostingRule>), ApiError> {
    identity.require(Permission::BookingsWrite)?;
    let mut check = Check::default();
    let debit = request.debit_account.trim().to_owned();
    let credit = request.credit_account.trim().to_owned();
    if debit.is_empty() {
        check.error("debit_account", "is required");
    }
    if credit.is_empty() {
        check.error("credit_account", "is required");
    } else if credit == debit {
        check.error("credit_account", "must differ from the debit account");
    }
    let mut input = request.pattern;
    check.required("pattern", &mut input, MAX_TEXT_LEN);
    let pattern = classification::pattern_from(&input);
    if pattern.is_none() && !input.is_empty() {
        check.error(
            "pattern",
            format!(
                "must contain 1 to {} words besides numbers and filler words",
                classification::MAX_PATTERN_WORDS
            ),
        );
    }
    check.finish()?;
    let pattern = pattern.ok_or_else(|| ApiError::internal("the pattern was not checked"))?;
    match PostingRules::new(state.db)
        .create(&pattern, &debit, &credit, &identity.actor())
        .await?
    {
        CreateRuleOutcome::Created(rule) => Ok((StatusCode::CREATED, Json((*rule).try_into()?))),
        CreateRuleOutcome::Exists => Err(ApiError::conflict(format!(
            "an active rule or an open proposal for \"{pattern}\" exists already"
        ))),
        CreateRuleOutcome::UnusableAccounts(accounts) => Err(unusable(&accounts, &debit)),
    }
}

async fn decide(
    state: AppState,
    identity: Identity,
    id: &str,
    decision: Decision,
) -> Result<Json<PostingRule>, ApiError> {
    identity.require(Permission::BookingsWrite)?;
    let id = parse_id("rule", id)?;
    match PostingRules::new(state.db)
        .decide(id, decision, &identity.actor())
        .await?
    {
        DecideOutcome::Decided(rule) => Ok(Json((*rule).try_into()?)),
        DecideOutcome::NotFound => Err(ApiError::not_found("the rule does not exist")),
        DecideOutcome::WrongStatus(status) => Err(ApiError::conflict(format!(
            "the rule is {status} and cannot be changed like this"
        ))),
        DecideOutcome::UnusableAccounts(accounts) => Err(ApiError::conflict(format!(
            "the accounts {} are inactive",
            accounts.join(", ")
        ))),
    }
}

/// Approves a proposal: it runs in the rule engine from now on and replaces an active rule with the same pattern.
#[utoipa::path(
    post,
    path = "/api/v1/posting-rules/{id}/approve",
    tag = "postings",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Id of the rule")),
    responses(
        (status = 200, description = "The rule is active", body = PostingRule),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The rule does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The rule is not a proposal or its accounts are inactive",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn approve_posting_rule(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<PostingRule>, ApiError> {
    decide(state, identity, &id, Decision::Approve).await
}

/// Rejects a proposal; the same pattern and accounts are not proposed again.
#[utoipa::path(
    post,
    path = "/api/v1/posting-rules/{id}/reject",
    tag = "postings",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Id of the rule")),
    responses(
        (status = 200, description = "The proposal is rejected", body = PostingRule),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The rule does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The rule is not a proposal",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn reject_posting_rule(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<PostingRule>, ApiError> {
    decide(state, identity, &id, Decision::Reject).await
}

/// Switches an active rule off. Rules are never deleted: postings refer to them.
#[utoipa::path(
    post,
    path = "/api/v1/posting-rules/{id}/retire",
    tag = "postings",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Id of the rule")),
    responses(
        (status = 200, description = "The rule is retired", body = PostingRule),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The rule does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The rule is not active",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn retire_posting_rule(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<PostingRule>, ApiError> {
    decide(state, identity, &id, Decision::Retire).await
}

/// The rule that applies to a booking with this text and counterparty, to suggest the accounts before posting.
#[utoipa::path(
    get,
    path = "/api/v1/posting-rules/match",
    tag = "postings",
    security(("bearer" = [])),
    params(MatchParams),
    responses(
        (status = 200, description = "The matching rule, if any", body = RuleMatch),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission bookings.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn match_posting_rule(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<MatchParams>,
) -> Result<Json<RuleMatch>, ApiError> {
    identity.require(Permission::BookingsRead)?;
    let mut check = Check::default();
    let mut text = Some(params.text);
    let mut counterparty = params.counterparty;
    check.optional("text", &mut text, MAX_TEXT_LEN);
    check.optional("counterparty", &mut counterparty, MAX_TEXT_LEN);
    check.finish()?;
    let subject = Subject::new(counterparty.as_deref(), text.as_deref().unwrap_or_default());
    let rule = PostingRules::new(state.db)
        .matching(&subject)
        .await?
        .map(PostingRule::try_from)
        .transpose()?;
    Ok(Json(RuleMatch { rule }))
}
