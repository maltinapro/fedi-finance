//! Uniform error format: RFC 9457 Problem Details (`application/problem+json`) (E01-05).

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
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
}

impl ApiError {
    /// Error with an arbitrary client-error or server-error status.
    pub fn from_status(status: StatusCode, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: Some(detail.into()),
            errors: Vec::new(),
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

    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::from_status(StatusCode::UNAUTHORIZED, detail)
    }

    pub fn forbidden(detail: impl Into<String>) -> Self {
        Self::from_status(StatusCode::FORBIDDEN, detail)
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
        }
    }

    /// Unexpected server-side failure. The cause is logged but never sent to the client.
    pub fn internal(cause: impl std::fmt::Display) -> Self {
        tracing::error!(error = %cause, "internal error");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            detail: None,
            errors: Vec::new(),
        }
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

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status;
        let mut response = (status, Json(self.into_problem())).into_response();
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
