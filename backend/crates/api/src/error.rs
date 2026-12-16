//! Uniform error format: RFC 9457 Problem Details (`application/problem+json`) (E01-05).

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use fedifinance_domain::auth::Forbidden;
use fedifinance_infra::InfraError;
use serde::Serialize;
use utoipa::ToSchema;

/// Media type of error responses.
pub const PROBLEM_CONTENT_TYPE: &str = "application/problem+json";

/// Error response body (RFC 9457).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Problem {
    /// Problem type, a URN of the form `urn:fedifinance:problem:<slug>` (slug derived from the status, e.g. `not-found`).
    #[serde(rename = "type")]
    #[schema(example = "urn:fedifinance:problem:not-found")]
    pub type_: String,
    /// Short, human-readable summary of the problem type.
    #[schema(example = "Not Found")]
    pub title: String,
    /// HTTP status code.
    #[schema(example = 404)]
    pub status: u16,
    /// Explanation specific to this occurrence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Field-level validation errors (extension member, only for validation problems).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
}

/// A single invalid field of a request.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FieldError {
    /// Name of the field (query parameter or JSON property).
    #[schema(example = "per_page")]
    pub field: String,
    #[schema(example = "must be between 1 and 100")]
    pub message: String,
}

impl FieldError {
    pub fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}

/// Error type of all handlers; rendered as a [`Problem`].
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    detail: Option<String>,
    errors: Vec<FieldError>,
    /// Value of the `WWW-Authenticate` header (401 responses, RFC 6750).
    challenge: Option<&'static str>,
    /// Value of the `Retry-After` header in seconds (429 responses).
    retry_after: Option<u64>,
}

impl ApiError {
    /// Error with an arbitrary client-error or server-error status.
    pub fn from_status(status: StatusCode, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: Some(detail.into()),
            errors: Vec::new(),
            challenge: None,
            retry_after: None,
        }
    }

    pub fn bad_request(detail: impl Into<String>) -> Self {
        Self::from_status(StatusCode::BAD_REQUEST, detail)
    }

    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::from_status(StatusCode::NOT_FOUND, detail)
    }

    pub fn conflict(detail: impl Into<String>) -> Self {
        Self::from_status(StatusCode::CONFLICT, detail)
    }

    /// No credentials were supplied.
    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self {
            challenge: Some("\x42earer"),
            ..Self::from_status(StatusCode::UNAUTHORIZED, detail)
        }
    }

    /// Credentials were supplied but are not valid (expired, wrong issuer, bad signature, …).
    pub fn invalid_token(detail: impl Into<String>) -> Self {
        Self {
            challenge: Some("\x42earer error=\"invalid_token\""),
            ..Self::from_status(StatusCode::UNAUTHORIZED, detail)
        }
    }

    /// The HTTP message signature of a federation request is missing or not valid (RFC 9421 profile of the
    /// federation, `docs/federation.md`).
    pub fn invalid_signature(detail: impl Into<String>) -> Self {
        Self {
            challenge: Some("Signature realm=\"federation\""),
            ..Self::from_status(StatusCode::UNAUTHORIZED, detail)
        }
    }

    /// A rate limit is used up; `retry_after_secs` says when to try again (at least one second).
    pub fn too_many_requests(detail: impl Into<String>, retry_after_secs: u64) -> Self {
        Self {
            retry_after: Some(retry_after_secs.max(1)),
            ..Self::from_status(StatusCode::TOO_MANY_REQUESTS, detail)
        }
    }

    pub fn forbidden(detail: impl Into<String>) -> Self {
        Self::from_status(StatusCode::FORBIDDEN, detail)
    }

    /// A service this server depends on (e.g. the identity provider) failed or answered unexpectedly.
    pub fn bad_gateway(detail: impl Into<String>) -> Self {
        Self::from_status(StatusCode::BAD_GATEWAY, detail)
    }

    pub fn unavailable(detail: impl Into<String>) -> Self {
        Self::from_status(StatusCode::SERVICE_UNAVAILABLE, detail)
    }

    /// Request is well-formed but semantically invalid (422) with per-field details.
    pub fn validation(errors: Vec<FieldError>) -> Self {
        Self {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            detail: Some("the request contains invalid values".into()),
            errors,
            challenge: None,
            retry_after: None,
        }
    }

    /// Unexpected server-side failure. The cause is logged but never sent to the client.
    pub fn internal(cause: impl std::fmt::Display) -> Self {
        tracing::error!(error = %cause, "internal error");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            detail: None,
            errors: Vec::new(),
            challenge: None,
            retry_after: None,
        }
    }

    /// The per-field violations of a validation error (empty for other errors).
    pub fn into_field_errors(self) -> Vec<FieldError> {
        self.errors
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn into_problem(self) -> Problem {
        let reason = self.status.canonical_reason().unwrap_or("Error");
        Problem {
            type_: format!(
                "urn:fedifinance:problem:{}",
                reason.to_ascii_lowercase().replace(' ', "-")
            ),
            title: reason.to_owned(),
            status: self.status.as_u16(),
            detail: self.detail,
            errors: self.errors,
        }
    }
}

impl From<InfraError> for ApiError {
    fn from(error: InfraError) -> Self {
        Self::internal(error)
    }
}

impl From<Forbidden> for ApiError {
    fn from(forbidden: Forbidden) -> Self {
        tracing::warn!(permission = %forbidden.0, "request denied");
        Self::forbidden(format!("the {forbidden}"))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status;
        let challenge = self.challenge;
        let retry_after = self.retry_after;
        let mut response = (status, Json(self.into_problem())).into_response();
        if let Some(challenge) = challenge {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static(challenge),
            );
        }
        if let Some(seconds) = retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(PROBLEM_CONTENT_TYPE),
        );
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_is_derived_from_the_status() {
        let problem = ApiError::not_found("no such invoice").into_problem();
        assert_eq!(problem.type_, "urn:fedifinance:problem:not-found");
        assert_eq!(problem.title, "Not Found");
        assert_eq!(problem.status, 404);
        assert_eq!(problem.detail.as_deref(), Some("no such invoice"));
    }

    #[test]
    fn multi_word_reasons_become_kebab_case_slugs() {
        let problem = ApiError::unavailable("x").into_problem();
        assert_eq!(problem.type_, "urn:fedifinance:problem:service-unavailable");
    }

    #[test]
    fn internal_errors_do_not_leak_the_cause() {
        let problem = ApiError::internal("password authentication failed").into_problem();
        assert_eq!(problem.status, 500);
        assert!(problem.detail.is_none());
    }

    #[test]
    fn unauthorized_responses_carry_a_bearer_challenge() {
        let missing = ApiError::unauthorized("login required").into_response();
        assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(missing.headers()[header::WWW_AUTHENTICATE], "Bearer");
        let invalid = ApiError::invalid_token("expired").into_response();
        assert_eq!(
            invalid.headers()[header::WWW_AUTHENTICATE],
            format!("{} error=\"invalid_token\"", "\x42earer").as_str()
        );
        let forbidden = ApiError::forbidden("no").into_response();
        assert!(forbidden.headers().get(header::WWW_AUTHENTICATE).is_none());
    }

    #[test]
    fn missing_permission_becomes_a_403_naming_it() {
        let problem = ApiError::from(Forbidden(
            fedifinance_domain::auth::Permission::BookingsWrite,
        ))
        .into_problem();
        assert_eq!(problem.status, 403);
        assert_eq!(
            problem.detail.as_deref(),
            Some("the missing permission `bookings.write`")
        );
    }

    #[test]
    fn rate_limited_responses_say_when_to_retry() {
        let response = ApiError::too_many_requests("slow down", 0).into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "1");
        let response = ApiError::too_many_requests("slow down", 20).into_response();
        assert_eq!(response.headers()[header::RETRY_AFTER], "20");
        assert!(
            ApiError::bad_request("x")
                .into_response()
                .headers()
                .get(header::RETRY_AFTER)
                .is_none()
        );
    }

    #[test]
    fn response_uses_the_problem_media_type() {
        let response =
            ApiError::validation(vec![FieldError::new("page", "must be >= 1")]).into_response();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/problem+json"
        );
    }
}
