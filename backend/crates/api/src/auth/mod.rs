//! Authentication and authorization of API requests (E02-03, E02-05).
//!
//! Requests carry an access token of the tenant's identity provider in the `Authorization` header (scheme `Bearer`, then the token). A [`Verifier`] validates it against the
//! tenant's provider, [`Authenticated`] makes the resulting [`Identity`] available to handlers, which then check a
//! permission per use case with [`Identity::require`] (`identity.require(Permission::DocumentsRead)?`).

pub mod admin;
pub mod http;
pub mod jwks;
pub mod jwt;
pub mod service;

use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
pub use fedifinance_domain::auth::{Forbidden, Identity, Permission, Role};
pub use jwt::{AuthError, Verifier};

use crate::{AppState, error::ApiError};

/// The authenticated identity of the request; rejects the request with a problem response otherwise
/// (401 for a missing or invalid token, 503 if the signing keys cannot be loaded or authentication is off).
#[derive(Debug, Clone)]
pub struct Authenticated(pub Identity);

impl FromRequestParts<AppState> for Authenticated {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let Some(verifier) = &state.auth else {
            return Err(ApiError::unavailable("authentication is not configured"));
        };
        let token = bearer_token(parts)?;
        match verifier.verify(token).await {
            Ok(identity) => Ok(Self(identity)),
            Err(AuthError::Expired) => Err(ApiError::invalid_token("the access token has expired")),
            Err(AuthError::KeysUnavailable) => Err(ApiError::unavailable(
                "the signing keys of the identity provider are not available",
            )),
            Err(AuthError::Invalid(reason)) => {
                tracing::debug!(reason, "access token rejected");
                Err(ApiError::invalid_token("the access token is invalid"))
            }
        }
    }
}

fn bearer_token(parts: &Parts) -> Result<&str, ApiError> {
    let value = parts
        .headers
        .get(header::AUTHORIZATION)
        .ok_or_else(|| ApiError::unauthorized("authentication is required"))?
        .to_str()
        .map_err(|_| ApiError::invalid_token("the Authorization header is malformed"))?;
    let (scheme, token) = value.split_once(' ').unwrap_or((value, ""));
    let token = token.trim();
    if scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() {
        Ok(token)
    } else {
        Err(ApiError::invalid_token(
            "the Authorization header must use the `Bearer` scheme",
        ))
    }
}
