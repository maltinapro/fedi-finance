//! The blocklist of the federation (E05-10): domains this instance neither accepts requests from nor sends requests
//! to. A block covers the domain and all its subdomains. The endpoints need the permission `federation.manage`
//! (role `owner`); every change is recorded in the audit log.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use fedifinance_domain::{audit::NewAuditEntry, auth::Permission};
use fedifinance_federation::Domain;
use fedifinance_infra::{audit::AuditLog, federation_blocks::StoredBlock};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use super::enabled;
use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, FieldError, Problem},
    extract::ApiJson,
};

const MAX_REASON_CHARS: usize = 500;

/// A blocked domain.
#[derive(Debug, Serialize, ToSchema)]
pub struct BlockedDomain {
    /// The blocked domain, lower case. It covers its subdomains too.
    #[schema(example = "evil.example")]
    pub domain: String,
    /// Why the domain is blocked.
    #[schema(example = "spam")]
    pub reason: String,
    /// Who blocked it.
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

impl From<StoredBlock> for BlockedDomain {
    fn from(block: StoredBlock) -> Self {
        Self {
            domain: block.domain,
            reason: block.reason,
            created_by: block.created_by,
            created_at: block.created_at,
        }
    }
}

/// The blocked domains, by name.
#[derive(Debug, Serialize, ToSchema)]
pub struct BlockedDomains {
    pub items: Vec<BlockedDomain>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BlockDomain {
    /// The domain to block (`evil.example`, optionally with a port); its subdomains are blocked too.
    #[schema(example = "evil.example")]
    pub domain: String,
    /// Why the domain is blocked (at most 500 characters).
    #[serde(default)]
    #[schema(example = "spam")]
    pub reason: String,
}

/// Lists the blocked domains.
#[utoipa::path(
    get,
    path = "/api/v1/federation/blocks",
    tag = "federation",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The blocked domains", body = BlockedDomains),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_blocks(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Json<BlockedDomains>, ApiError> {
    identity.require(Permission::FederationManage)?;
    let blocks = enabled(&state)?.blocks.list().await?;
    Ok(Json(BlockedDomains {
        items: blocks.into_iter().map(BlockedDomain::from).collect(),
    }))
}

/// Blocks a domain: requests of the domain are refused, and nothing is sent to it. A link to the partner stays as it
/// is, but nothing is exchanged while the block lasts.
#[utoipa::path(
    post,
    path = "/api/v1/federation/blocks",
    tag = "federation",
    security(("bearer" = [])),
    request_body = BlockDomain,
    responses(
        (status = 201, description = "The domain is blocked", body = BlockedDomain),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The domain is blocked already",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The domain is invalid or the domain of this instance",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn block_domain(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<BlockDomain>,
) -> Result<(StatusCode, Json<BlockedDomain>), ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = enabled(&state)?;
    let domain = Domain::parse(&request.domain).map_err(|error| {
        ApiError::validation(vec![FieldError::new("domain", error.to_string())])
    })?;
    if domain.host() == federation.domain.host() {
        return Err(ApiError::validation(vec![FieldError::new(
            "domain",
            "must not be the domain of this instance",
        )]));
    }
    if request.reason.chars().count() > MAX_REASON_CHARS {
        return Err(ApiError::validation(vec![FieldError::new(
            "reason",
            format!("must have at most {MAX_REASON_CHARS} characters"),
        )]));
    }
    let block = federation
        .blocks
        .add(domain.as_str(), request.reason.trim(), &identity.actor())
        .await?
        .ok_or_else(|| ApiError::conflict(format!("`{domain}` is blocked already")))?;
    let mut entry = NewAuditEntry::new(identity.actor(), "federation.domain_blocked")
        .entity("federation_block", block.domain.clone());
    entry.payload = serde_json::json!({ "domain": block.domain, "reason": block.reason });
    AuditLog::new(state.db.clone()).append(entry).await?;
    tracing::warn!(domain = %block.domain, "federation: domain blocked");
    Ok((StatusCode::CREATED, Json(block.into())))
}

/// Lifts the block of a domain.
#[utoipa::path(
    delete,
    path = "/api/v1/federation/blocks/{domain}",
    tag = "federation",
    security(("bearer" = [])),
    params(("domain" = String, Path, description = "The blocked domain")),
    responses(
        (status = 204, description = "The block is lifted"),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The domain is not blocked, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn unblock_domain(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(domain): Path<String>,
) -> Result<StatusCode, ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = enabled(&state)?;
    let domain = Domain::parse(&domain)
        .map_err(|_| ApiError::not_found(format!("`{domain}` is not blocked")))?;
    if !federation.blocks.remove(domain.as_str()).await? {
        return Err(ApiError::not_found(format!("`{domain}` is not blocked")));
    }
    let mut entry = NewAuditEntry::new(identity.actor(), "federation.domain_unblocked")
        .entity("federation_block", domain.as_str().to_owned());
    entry.payload = serde_json::json!({ "domain": domain.as_str() });
    AuditLog::new(state.db.clone()).append(entry).await?;
    Ok(StatusCode::NO_CONTENT)
}
