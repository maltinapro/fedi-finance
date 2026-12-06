//! User management (E02-08): list, invite, assign roles and deactivate users of the tenant's Keycloak realm.
//!
//! All endpoints require the permission `users.manage` (role `owner`). Every change is recorded in the audit log
//! (without personal data: only the Keycloak user id and the roles).

use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use fedifinance_domain::{
    audit::NewAuditEntry,
    auth::{Identity, Permission, Role},
};
use fedifinance_infra::audit::AuditLog;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::{
        Authenticated,
        admin::{AdminError, KeycloakAdmin, ManagedUser, NewUser},
    },
    error::{ApiError, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    pagination::{Page, PageParams},
};

const MAX_NAME_LEN: usize = 100;
const MAX_EMAIL_LEN: usize = 254;

/// A user of the tenant. Passwords and other credentials never leave Keycloak.
#[derive(Debug, Serialize, ToSchema)]
pub struct User {
    /// Keycloak user id (the `sub` claim of the user's tokens).
    pub id: String,
    pub username: String,
    pub email: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    /// Disabled users cannot log in.
    pub enabled: bool,
    pub email_verified: bool,
    #[schema(example = json!(["accountant"]))]
    pub roles: Vec<String>,
    /// End of a time-limited access (epoch seconds), e.g. for tax auditors.
    pub access_expires_at: Option<i64>,
}

impl From<ManagedUser> for User {
    fn from(user: ManagedUser) -> Self {
        Self {
            id: user.id,
            username: user.username,
            email: user.email,
            first_name: user.first_name,
            last_name: user.last_name,
            enabled: user.enabled,
            email_verified: user.email_verified,
            roles: user.roles.iter().map(|role| role.to_string()).collect(),
            access_expires_at: user.access_expires_at,
        }
    }
}

/// One page of users.
#[derive(Debug, Serialize, ToSchema)]
pub struct UserPage {
    pub items: Vec<User>,
    pub page: u32,
    pub per_page: u32,
    /// Total number of matching users over all pages.
    pub total: u64,
}

impl From<Page<User>> for UserPage {
    fn from(page: Page<User>) -> Self {
        Self {
            items: page.items,
            page: page.page,
            per_page: page.per_page,
            total: page.total,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateUser {
    #[schema(example = "alex")]
    pub username: String,
    #[schema(example = "alex@example.com")]
    pub email: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    /// At least one role: `owner`, `accountant`, `clerk`, `reader`, `tax-advisor` or `auditor`.
    #[schema(example = json!(["clerk"]))]
    pub roles: Vec<String>,
    /// End of a time-limited access (epoch seconds), e.g. for tax auditors.
    pub access_expires_at: Option<i64>,
    /// Send an email to set the password and verify the address (default `true`; needs SMTP in the realm).
    pub send_invitation: Option<bool>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedUser {
    pub user: User,
    /// Whether the invitation email was sent. The user is created either way.
    pub invitation_sent: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateUser {
    /// Deactivate (`false`) or reactivate (`true`) the account.
    pub enabled: Option<bool>,
    /// The complete new set of roles (not empty).
    #[schema(example = json!(["reader"]))]
    pub roles: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
    /// Search term (username, name or email).
    pub search: Option<String>,
}

fn admin(state: &AppState) -> Result<&Arc<KeycloakAdmin>, ApiError> {
    state
        .admin
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("user management is not configured"))
}

fn require_manage(identity: &Identity) -> Result<(), ApiError> {
    identity.require(Permission::UsersManage)?;
    Ok(())
}

impl From<AdminError> for ApiError {
    fn from(error: AdminError) -> Self {
        match error {
            AdminError::NotFound => ApiError::not_found("the user does not exist"),
            AdminError::Conflict => {
                ApiError::conflict("a user with this username or email address already exists")
            }
            AdminError::Rejected { status: 400, what } => {
                tracing::warn!(what, "Keycloak rejected the user data");
                ApiError::from_status(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "the identity provider rejected the user data",
                )
            }
            other => {
                tracing::error!(error = %other, "user management request failed");
                ApiError::bad_gateway("the identity provider could not process the request")
            }
        }
    }
}

/// Parses role names; only roles that can be assigned to people (not the AI service account), at least one.
fn parse_roles(names: &[String], errors: &mut Vec<FieldError>) -> Vec<Role> {
    let mut roles = Vec::new();
    for name in names {
        match Role::from_name(name) {
            Some(role) if role != Role::AiService => {
                if !roles.contains(&role) {
                    roles.push(role);
                }
            }
            _ => errors.push(FieldError::new("roles", format!("unknown role `{name}`"))),
        }
    }
    if roles.is_empty() && errors.is_empty() {
        errors.push(FieldError::new("roles", "at least one role is required"));
    }
    roles
}

fn names(roles: &[Role]) -> Vec<&'static str> {
    roles.iter().map(|role| role.as_str()).collect()
}

fn validate_create(request: &CreateUser) -> Result<NewUser, ApiError> {
    let mut errors = Vec::new();
    let username = request.username.trim();
    if username.is_empty() || username.chars().count() > MAX_NAME_LEN {
        errors.push(FieldError::new(
            "username",
            format!("must be between 1 and {MAX_NAME_LEN} characters"),
        ));
    }
    let email = request.email.trim();
    let valid_email = email.len() <= MAX_EMAIL_LEN
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !email.contains(char::is_whitespace)
        });
    if !valid_email {
        errors.push(FieldError::new("email", "must be a valid email address"));
    }
    for (field, value) in [
        ("first_name", &request.first_name),
        ("last_name", &request.last_name),
    ] {
        if value
            .as_ref()
            .is_some_and(|name| name.chars().count() > MAX_NAME_LEN)
        {
            errors.push(FieldError::new(
                field,
                format!("must be at most {MAX_NAME_LEN} characters"),
            ));
        }
    }
    if request.access_expires_at.is_some_and(|at| at <= 0) {
        errors.push(FieldError::new(
            "access_expires_at",
            "must be a positive epoch timestamp (seconds)",
        ));
    }
    let roles = parse_roles(&request.roles, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::validation(errors));
    }
    let blank_to_none = |value: &Option<String>| {
        value
            .as_ref()
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
    };
    Ok(NewUser {
        username: username.to_owned(),
        email: email.to_owned(),
        first_name: blank_to_none(&request.first_name),
        last_name: blank_to_none(&request.last_name),
        roles,
        access_expires_at: request.access_expires_at,
    })
}

async fn record(
    state: &AppState,
    identity: &Identity,
    action: &str,
    user_id: &str,
    payload: serde_json::Value,
) -> Result<(), ApiError> {
    let mut entry = NewAuditEntry::new(identity.actor(), action);
    entry.entity_type = Some("user".to_owned());
    entry.entity_id = Some(user_id.to_owned());
    entry.payload = payload;
    AuditLog::new(state.db.clone()).append(entry).await?;
    Ok(())
}

/// Lists the users of the tenant (ordered by username).
#[utoipa::path(
    get,
    path = "/api/v1/users",
    tag = "users",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of users", body = UserPage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission users.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The identity provider failed",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "User management is not configured",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_users(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<UserPage>, ApiError> {
    require_manage(&identity)?;
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let search = params
        .search
        .as_deref()
        .map(str::trim)
        .filter(|term| !term.is_empty());
    let (users, total) = admin(&state)?
        .list_users(search, page.offset(), page.limit())
        .await?;
    let items = users.into_iter().map(User::from).collect();
    Ok(Json(Page::new(items, page, total).into()))
}

/// Creates a user with its roles and, by default, sends an invitation email.
#[utoipa::path(
    post,
    path = "/api/v1/users",
    tag = "users",
    security(("bearer" = [])),
    request_body = CreateUser,
    responses(
        (status = 201, description = "The user was created", body = CreatedUser),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission users.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "Username or email address already exists",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The identity provider failed",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "User management is not configured",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn create_user(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<CreateUser>,
) -> Result<(StatusCode, Json<CreatedUser>), ApiError> {
    require_manage(&identity)?;
    let new = validate_create(&request)?;
    let admin = admin(&state)?;
    let user = admin.create_user(&new).await?;
    let invitation_sent = if request.send_invitation.unwrap_or(true) {
        match admin.send_invitation(&user.id).await {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "the invitation email could not be sent");
                false
            }
        }
    } else {
        false
    };
    record(
        &state,
        &identity,
        "user.created",
        &user.id,
        json!({
            "roles": names(&user.roles),
            "invitation_sent": invitation_sent,
            "access_expires_at": user.access_expires_at,
        }),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedUser {
            user: user.into(),
            invitation_sent,
        }),
    ))
}

/// One user of the tenant.
#[utoipa::path(
    get,
    path = "/api/v1/users/{id}",
    tag = "users",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Keycloak user id")),
    responses(
        (status = 200, description = "The user", body = User),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission users.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The user does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The identity provider failed",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "User management is not configured",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_user(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<User>, ApiError> {
    require_manage(&identity)?;
    Ok(Json(admin(&state)?.get_user(&id).await?.into()))
}

/// Changes the roles of a user or deactivates/reactivates the account. Users cannot lock themselves out: the own
/// account cannot be deactivated and the own `owner` role cannot be removed.
#[utoipa::path(
    patch,
    path = "/api/v1/users/{id}",
    tag = "users",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Keycloak user id")),
    request_body = UpdateUser,
    responses(
        (status = 200, description = "The updated user", body = User),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission users.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The user does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The change would lock the caller out",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The identity provider failed",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "User management is not configured",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn update_user(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
    ApiJson(request): ApiJson<UpdateUser>,
) -> Result<Json<User>, ApiError> {
    require_manage(&identity)?;
    let mut errors = Vec::new();
    let roles = request
        .roles
        .as_ref()
        .map(|names| parse_roles(names, &mut errors));
    if request.enabled.is_none() && request.roles.is_none() {
        errors.push(FieldError::new("enabled", "enabled or roles is required"));
    }
    if !errors.is_empty() {
        return Err(ApiError::validation(errors));
    }
    let admin = admin(&state)?;
    let current = admin.get_user(&id).await?;

    if id == identity.subject {
        if request.enabled == Some(false) {
            return Err(ApiError::conflict("you cannot deactivate your own account"));
        }
        if roles.as_ref().is_some_and(|roles| {
            !roles.contains(&Role::Owner) && current.roles.contains(&Role::Owner)
        }) {
            return Err(ApiError::conflict("you cannot remove your own owner role"));
        }
    }

    if let Some(roles) = &roles {
        let before = admin.set_roles(&id, roles).await?;
        let mut after = roles.clone();
        after.sort();
        if before != after {
            record(
                &state,
                &identity,
                "user.roles_changed",
                &id,
                json!({ "before": names(&before), "after": names(&after) }),
            )
            .await?;
        }
    }
    if let Some(enabled) = request.enabled
        && enabled != current.enabled
    {
        admin.set_enabled(&id, enabled).await?;
        record(
            &state,
            &identity,
            if enabled {
                "user.enabled"
            } else {
                "user.disabled"
            },
            &id,
            json!({}),
        )
        .await?;
    }
    Ok(Json(admin.get_user(&id).await?.into()))
}
