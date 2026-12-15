//! Management of the signing keys (E05-04): which keys the instance has, and rotation. Both endpoints need the
//! permission `federation.manage` (role `owner`); a rotation is recorded in the audit log. Only public keys are
//! ever returned, the private key does not leave the key store.

use std::time::Duration;

use axum::{Json, extract::State};
use fedifinance_domain::audit::NewAuditEntry;
use fedifinance_domain::auth::Permission;
use fedifinance_infra::audit::AuditLog;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use super::keys::{DEFAULT_GRACE, KeyInfo, MAX_GRACE};
use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, Problem},
    extract::ApiJson,
};

/// A public signing key of this instance.
#[derive(Debug, Serialize, ToSchema)]
pub struct FederationKey {
    /// Key id as used in signatures (`keyid`) and in the actor document: the actor URL with a fragment.
    #[schema(example = "https://f1.com/actor#key-1")]
    pub id: String,
    /// The Ed25519 public key as multibase string.
    #[schema(example = "z6MkhaXgBZDvotDkL5257faiztiGiC2QtKLGpbnnEGta2doK")]
    pub public_key_multibase: String,
    /// `active` (signs) or `retired` (rotated out; it no longer signs and its private key is deleted).
    #[schema(example = "active")]
    pub status: &'static str,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// When the key was rotated out.
    #[serde(with = "time::serde::rfc3339::option")]
    pub retired_at: Option<OffsetDateTime>,
    /// Until when a retired key stays in the actor document; after that, partners no longer accept it.
    #[serde(with = "time::serde::rfc3339::option")]
    pub published_until: Option<OffsetDateTime>,
}

impl From<KeyInfo> for FederationKey {
    fn from(key: KeyInfo) -> Self {
        Self {
            id: key.key_id,
            public_key_multibase: key.public_key_multibase,
            status: if key.retired_at.is_some() {
                "retired"
            } else {
                "active"
            },
            created_at: key.created_at,
            retired_at: key.retired_at,
            published_until: key.published_until,
        }
    }
}

/// The keys of the instance, the newest first.
#[derive(Debug, Serialize, ToSchema)]
pub struct FederationKeys {
    pub items: Vec<FederationKey>,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct RotateKey {
    /// How long the old key stays in the actor document, in seconds (default 7 days, at most 30 days). Signatures
    /// made before the rotation remain verifiable during this time. `0` removes the old key at once; use this if it
    /// was compromised.
    #[schema(example = 604800)]
    pub grace_seconds: Option<u64>,
}

/// The new active key and the one it replaced.
#[derive(Debug, Serialize, ToSchema)]
pub struct KeyRotation {
    pub active: FederationKey,
    pub retired: Option<FederationKey>,
}

/// Lists the signing keys of this instance (public part only), the active one and the rotated ones.
#[utoipa::path(
    get,
    path = "/api/v1/federation/keys",
    tag = "federation",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The keys, the newest first", body = FederationKeys),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_keys(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Json<FederationKeys>, ApiError> {
    identity.require(Permission::FederationManage)?;
    let keys = super::enabled(&state)?
        .keys
        .history()
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(FederationKeys {
        items: keys.into_iter().map(FederationKey::from).collect(),
    }))
}

/// Rotates the signing key: creates a new key pair, which signs from now on, and retires the old one. The old key
/// stays in the actor document for the grace period.
#[utoipa::path(
    post,
    path = "/api/v1/federation/keys/rotate",
    tag = "federation",
    security(("bearer" = [])),
    request_body = RotateKey,
    responses(
        (status = 200, description = "The new active key and the retired one", body = KeyRotation),
        (status = 400, description = "The grace period is longer than 30 days",
            body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn rotate_key(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<RotateKey>,
) -> Result<Json<KeyRotation>, ApiError> {
    identity.require(Permission::FederationManage)?;
    let federation = super::enabled(&state)?;
    let grace = request
        .grace_seconds
        .map_or(DEFAULT_GRACE, Duration::from_secs);
    if grace > MAX_GRACE {
        return Err(ApiError::bad_request(format!(
            "grace_seconds must be at most {}",
            MAX_GRACE.as_secs()
        )));
    }
    // Make sure there is a key to retire: a first rotation then does not create two keys at once.
    federation.keys.active().await.map_err(ApiError::internal)?;
    let rotated = federation
        .keys
        .rotate(grace)
        .await
        .map_err(ApiError::internal)?;
    let mut entry = NewAuditEntry::new(identity.actor(), "federation.key_rotated")
        .entity("federation_key", rotated.active.key_id.clone());
    entry.payload = serde_json::json!({
        "new_key": rotated.active.key_id,
        "retired_key": rotated.retired.as_ref().map(|key| &key.key_id),
        "grace_seconds": grace.as_secs(),
    });
    AuditLog::new(state.db.clone()).append(entry).await?;
    Ok(Json(KeyRotation {
        active: rotated.active.into(),
        retired: rotated.retired.map(FederationKey::from),
    }))
}
