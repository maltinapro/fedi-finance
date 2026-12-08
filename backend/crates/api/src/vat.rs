//! Checks of VAT identification numbers (E04-07): format, check digit (German numbers) and, if configured, a
//! lookup in VIES (the EU's VAT information exchange system). Every check is logged in `vat_checks`; only the number
//! and the verdict are stored. The lookup is off unless `FEDIFINANCE_VIES_URL` is set. Checking needs
//! `masterdata.write`, reading the log `masterdata.read`.

use axum::{Json, extract::State, http::StatusCode};
use fedifinance_domain::{
    auth::Permission,
    masterdata::{german_vat_checksum_valid, is_valid_vat_id},
};
use fedifinance_infra::{
    masterdata::{EntityType, MasterData},
    notifications::{NewNotification, Notifications},
    vat_checks::{NewVatCheck, VatCheck, VatChecks},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{
        Authenticated,
        http::{Body, HttpClient, Method},
    },
    error::{ApiError, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
};

const MAX_LISTED: i64 = 50;

/// What VIES said about a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViesAnswer {
    Valid,
    Invalid,
    /// VIES or the member state's service did not answer usefully.
    Unavailable,
}

impl ViesAnswer {
    const fn as_str(self) -> &'static str {
        match self {
            ViesAnswer::Valid => "valid",
            ViesAnswer::Invalid => "invalid",
            ViesAnswer::Unavailable => "unavailable",
        }
    }
}

/// Client of the VIES REST API.
#[derive(Clone)]
pub struct Vies {
    url: String,
    http: HttpClient,
}

impl Vies {
    /// `url` is the endpoint `…/rest-api/check-vat-number`.
    pub fn new(http: HttpClient, url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            http,
        }
    }

    pub async fn check(&self, vat_id: &str) -> ViesAnswer {
        let (country, number) = vat_id.split_at(2);
        let body = json!({"countryCode": country, "vatNumber": number});
        let response = self
            .http
            .send(Method::Post, self.url.clone(), None, Body::json(&body))
            .await;
        match response {
            Ok(response) if response.is_success() => parse_vies(&response.body),
            Ok(response) => {
                tracing::warn!(status = response.status, "VIES answered with an error");
                ViesAnswer::Unavailable
            }
            Err(error) => {
                tracing::warn!(%error, "VIES is not reachable");
                ViesAnswer::Unavailable
            }
        }
    }
}

fn parse_vies(body: &[u8]) -> ViesAnswer {
    let Ok(answer) = serde_json::from_slice::<serde_json::Value>(body) else {
        return ViesAnswer::Unavailable;
    };
    // `userError` is `VALID` or `INVALID` for a real answer, otherwise e.g. `MS_UNAVAILABLE` or `GLOBAL_MAX_CONCURRENT_REQ`.
    match (
        answer.get("valid").and_then(|v| v.as_bool()),
        answer.get("userError").and_then(|v| v.as_str()),
    ) {
        (Some(true), None | Some("VALID")) => ViesAnswer::Valid,
        (Some(false), None | Some("INVALID" | "VALID")) => ViesAnswer::Invalid,
        _ => ViesAnswer::Unavailable,
    }
}

/// Request of a check.
#[derive(Debug, Deserialize, ToSchema)]
pub struct VatCheckRequest {
    /// The number to check; spaces are ignored.
    #[schema(example = "DE136695976")]
    pub vat_id: String,
    /// Partner the number belongs to; the result is linked to it.
    pub partner_id: Option<Uuid>,
    /// Ask VIES if it is configured (default `true`).
    #[serde(default = "default_true")]
    pub use_vies: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// VIES confirmed the number.
    Valid,
    /// The number is malformed, fails the check digit or was refuted by VIES.
    Invalid,
    /// Format and check digit are plausible, but VIES did not confirm (not configured or not available).
    Unconfirmed,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VatCheckResult {
    pub id: Uuid,
    pub vat_id: String,
    pub partner_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    pub checked_at: OffsetDateTime,
    /// Who checked (`user:<id>`).
    pub checked_by: String,
    pub format_valid: bool,
    /// Check digit of German numbers; empty for other countries.
    pub checksum_valid: Option<bool>,
    /// Answer of VIES (`valid`, `invalid`, `unavailable`); empty if VIES was not asked.
    pub vies_status: Option<String>,
    pub outcome: Outcome,
}

impl From<VatCheck> for VatCheckResult {
    fn from(check: VatCheck) -> Self {
        Self {
            id: check.id,
            vat_id: check.vat_id,
            partner_id: check.partner_id,
            checked_at: check.checked_at,
            checked_by: check.checked_by,
            format_valid: check.format_valid,
            checksum_valid: check.checksum_valid,
            vies_status: check.vies_status,
            outcome: match check.outcome.as_str() {
                "valid" => Outcome::Valid,
                "invalid" => Outcome::Invalid,
                _ => Outcome::Unconfirmed,
            },
        }
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HistoryParams {
    /// Checks of this number.
    pub vat_id: Option<String>,
    /// Checks linked to this partner.
    pub partner_id: Option<Uuid>,
}

fn normalize(vat_id: &str) -> String {
    vat_id
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase()
}

/// Checks a VAT identification number and logs the result.
#[utoipa::path(
    post,
    path = "/api/v1/vat-checks",
    tag = "vat-checks",
    security(("bearer" = [])),
    request_body = VatCheckRequest,
    responses(
        (status = 201, description = "The result of the check; a malformed number is a result, not an error",
            body = VatCheckResult),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The partner does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The number is empty or too long",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn check_vat_id(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<VatCheckRequest>,
) -> Result<(StatusCode, Json<VatCheckResult>), ApiError> {
    identity.require(Permission::MasterDataWrite)?;
    let vat_id = normalize(&request.vat_id);
    if vat_id.is_empty() || vat_id.len() > 20 {
        return Err(ApiError::validation(vec![FieldError::new(
            "vat_id",
            "must be a VAT identification number such as DE123456789",
        )]));
    }
    if let Some(partner_id) = request.partner_id
        && MasterData::new(state.db.clone())
            .get(EntityType::Partner, partner_id, None)
            .await?
            .is_none()
    {
        return Err(ApiError::not_found("the partner does not exist"));
    }

    let format_valid = is_valid_vat_id(&vat_id);
    let checksum_valid = if format_valid {
        german_vat_checksum_valid(&vat_id)
    } else {
        None
    };
    let plausible = format_valid && checksum_valid != Some(false);
    // VIES is only asked about numbers that can exist.
    let vies = match (&state.vies, request.use_vies && plausible) {
        (Some(vies), true) => Some(vies.check(&vat_id).await),
        _ => None,
    };
    let outcome = match (plausible, vies) {
        (false, _) | (_, Some(ViesAnswer::Invalid)) => Outcome::Invalid,
        (true, Some(ViesAnswer::Valid)) => Outcome::Valid,
        (true, _) => Outcome::Unconfirmed,
    };
    let stored = VatChecks::new(state.db.clone())
        .record(&NewVatCheck {
            vat_id,
            partner_id: request.partner_id,
            checked_by: identity.actor(),
            format_valid,
            checksum_valid,
            vies_status: vies.map(|answer| answer.as_str().to_owned()),
            outcome: match outcome {
                Outcome::Valid => "valid",
                Outcome::Invalid => "invalid",
                Outcome::Unconfirmed => "unconfirmed",
            }
            .to_owned(),
        })
        .await?;
    if let (Outcome::Invalid, Some(partner_id)) = (outcome, request.partner_id) {
        Notifications::new(state.db)
            .create(
                &NewNotification::new(
                    "vat_check.invalid",
                    "The VAT identification number of a partner is invalid",
                )
                .entity("partner", partner_id.to_string()),
            )
            .await?;
    }
    Ok((StatusCode::CREATED, Json(stored.into())))
}

/// The log of checks of a number or a partner, newest first (at most 50).
#[utoipa::path(
    get,
    path = "/api/v1/vat-checks",
    tag = "vat-checks",
    security(("bearer" = [])),
    params(HistoryParams),
    responses(
        (status = 200, description = "The logged checks", body = Vec<VatCheckResult>),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Neither vat_id nor partner_id is given",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn vat_check_history(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<HistoryParams>,
) -> Result<Json<Vec<VatCheckResult>>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let vat_id = params.vat_id.as_deref().map(normalize);
    if vat_id.is_none() && params.partner_id.is_none() {
        return Err(ApiError::validation(vec![FieldError::new(
            "vat_id",
            "vat_id or partner_id is required",
        )]));
    }
    let checks = VatChecks::new(state.db)
        .list(vat_id.as_deref(), params.partner_id, MAX_LISTED)
        .await?;
    Ok(Json(checks.into_iter().map(Into::into).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vies_answers_are_interpreted() {
        let answer = |json: &str| parse_vies(json.as_bytes());
        assert_eq!(
            answer(r#"{"valid":true,"userError":"VALID"}"#),
            ViesAnswer::Valid
        );
        assert_eq!(answer(r#"{"valid":true}"#), ViesAnswer::Valid);
        assert_eq!(
            answer(r#"{"valid":false,"userError":"INVALID"}"#),
            ViesAnswer::Invalid
        );
        assert_eq!(
            answer(r#"{"valid":false,"userError":"MS_UNAVAILABLE"}"#),
            ViesAnswer::Unavailable
        );
        assert_eq!(
            answer(r#"{"actionSucceed":false}"#),
            ViesAnswer::Unavailable
        );
        assert_eq!(answer("not json"), ViesAnswer::Unavailable);
    }

    #[test]
    fn numbers_are_normalised() {
        assert_eq!(normalize(" de 136 695 976 "), "DE136695976");
    }
}
