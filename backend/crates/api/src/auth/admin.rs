//! User management through the Keycloak Admin REST API (E02-08).
//!
//! The backend uses its own service account (`fedifinance-backend`, realm-management roles `query-users`,
//! `view-users`, `manage-users`, `view-realm`, see `deploy/keycloak/realm.template.json`). Users, passwords and
//! credentials stay in Keycloak; FediFinance stores no copy. Only the realm roles known to FediFinance are managed
//! here: other roles of a user (Keycloak's own, e.g. `default-roles-*`) are left untouched.

use std::collections::BTreeSet;

use fedifinance_domain::auth::Role;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    http::{Body, HttpClient, HttpResponse, Method, percent_encode},
    service::{ServiceAuthError, TokenProvider},
};

/// Realm attribute with the end of a time-limited access (epoch seconds), see `docs/identity.md`.
pub const ACCESS_EXPIRES_ATTRIBUTE: &str = "access_expires_at";

#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error("the user does not exist")]
    NotFound,
    #[error("a user with this username or email address already exists")]
    Conflict,
    #[error(transparent)]
    Auth(#[from] ServiceAuthError),
    #[error("cannot reach Keycloak: {0}")]
    Unreachable(String),
    #[error("Keycloak answered {status} to {what}")]
    Rejected { status: u16, what: String },
    #[error("Keycloak sent an unexpected response to {0}")]
    Malformed(String),
}

/// A user as managed by FediFinance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedUser {
    pub id: String,
    pub username: String,
    pub email: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub enabled: bool,
    pub email_verified: bool,
    pub roles: Vec<Role>,
    /// End of a time-limited access (epoch seconds).
    pub access_expires_at: Option<i64>,
}

/// Data to create a user.
#[derive(Debug, Clone)]
pub struct NewUser {
    pub username: String,
    pub email: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub roles: Vec<Role>,
    pub access_expires_at: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KcUser {
    id: String,
    username: String,
    email: Option<String>,
    first_name: Option<String>,
    last_name: Option<String>,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    email_verified: bool,
    attributes: Option<std::collections::HashMap<String, Vec<String>>>,
}

#[derive(Deserialize)]
struct KcRole {
    id: String,
    name: String,
}

impl KcUser {
    fn into_user(self, roles: Vec<Role>) -> ManagedUser {
        let access_expires_at = self
            .attributes
            .as_ref()
            .and_then(|attributes| attributes.get(ACCESS_EXPIRES_ATTRIBUTE))
            .and_then(|values| values.first())
            .and_then(|value| value.parse().ok());
        ManagedUser {
            id: self.id,
            username: self.username,
            email: self.email,
            first_name: self.first_name,
            last_name: self.last_name,
            enabled: self.enabled,
            email_verified: self.email_verified,
            roles,
            access_expires_at,
        }
    }
}

/// Client of the Admin REST API of the tenant's realm.
pub struct KeycloakAdmin {
    http: HttpClient,
    base: String,
    tokens: TokenProvider,
}

impl KeycloakAdmin {
    /// `base` is `<keycloak>/admin/realms/<tenant>`.
    pub fn new(http: HttpClient, base: String, tokens: TokenProvider) -> Self {
        Self { http, base, tokens }
    }

    /// One page of users (ordered by username by Keycloak) and the total number of matches.
    pub async fn list_users(
        &self,
        search: Option<&str>,
        first: i64,
        max: i64,
    ) -> Result<(Vec<ManagedUser>, u64), AdminError> {
        let filter = search
            .map(|term| format!("&search={}", percent_encode(term)))
            .unwrap_or_default();
        let list: Vec<KcUser> = self
            .json(
                Method::Get,
                &format!("/users?first={first}&max={max}&briefRepresentation=false{filter}"),
                Body::default(),
                "listing users",
            )
            .await?;
        let count: u64 = self
            .json(
                Method::Get,
                &format!("/users/count?{}", filter.trim_start_matches('&')),
                Body::default(),
                "counting users",
            )
            .await?;
        let mut users = Vec::with_capacity(list.len());
        for user in list {
            let roles = self.roles_of(&user.id).await?;
            users.push(user.into_user(roles));
        }
        Ok((users, count))
    }

    pub async fn get_user(&self, id: &str) -> Result<ManagedUser, AdminError> {
        let user: KcUser = self
            .json(
                Method::Get,
                &format!("/users/{}", percent_encode(id)),
                Body::default(),
                "reading a user",
            )
            .await?;
        let roles = self.roles_of(&user.id).await?;
        Ok(user.into_user(roles))
    }

    /// Creates the user with its roles. Returns the new user.
    pub async fn create_user(&self, new: &NewUser) -> Result<ManagedUser, AdminError> {
        let mut representation = json!({
            "username": new.username,
            "email": new.email,
            "enabled": true,
            "emailVerified": false,
        });
        if let Some(name) = &new.first_name {
            representation["firstName"] = json!(name);
        }
        if let Some(name) = &new.last_name {
            representation["lastName"] = json!(name);
        }
        if let Some(expires) = new.access_expires_at {
            representation["attributes"] =
                json!({ ACCESS_EXPIRES_ATTRIBUTE: [expires.to_string()] });
        }
        let response = self
            .call(Method::Post, "/users", Body::json(&representation))
            .await?;
        match response.status {
            201 | 204 => {}
            409 => return Err(AdminError::Conflict),
            status => {
                return Err(AdminError::Rejected {
                    status,
                    what: "creating a user".into(),
                });
            }
        }
        let id = response
            .location
            .as_deref()
            .and_then(|location| location.rsplit('/').next())
            .filter(|id| !id.is_empty())
            .ok_or_else(|| AdminError::Malformed("creating a user".into()))?
            .to_owned();
        if let Err(error) = self.set_roles(&id, &new.roles).await {
            // Do not leave a user without the requested roles behind.
            let _ = self
                .call(
                    Method::Delete,
                    &format!("/users/{}", percent_encode(&id)),
                    Body::default(),
                )
                .await;
            return Err(error);
        }
        self.get_user(&id).await
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), AdminError> {
        self.expect_success(
            Method::Put,
            &format!("/users/{}", percent_encode(id)),
            Body::json(&json!({ "enabled": enabled })),
            "changing a user",
        )
        .await
    }

    /// Makes `roles` the complete set of roles of the user that can be assigned to people. Returns the previous
    /// set. The role of the AI service account is never touched.
    pub async fn set_roles(&self, id: &str, roles: &[Role]) -> Result<Vec<Role>, AdminError> {
        let mut current = self.roles_of(id).await?;
        current.retain(|role| *role != Role::AiService);
        let wanted: BTreeSet<Role> = roles.iter().copied().collect();
        let have: BTreeSet<Role> = current.iter().copied().collect();
        let path = format!("/users/{}/role-mappings/realm", percent_encode(id));
        let to_add = self.role_representations(wanted.difference(&have)).await?;
        if !to_add.is_empty() {
            self.expect_success(
                Method::Post,
                &path,
                Body::json(&Value::Array(to_add)),
                "assigning roles",
            )
            .await?;
        }
        let to_remove = self.role_representations(have.difference(&wanted)).await?;
        if !to_remove.is_empty() {
            self.expect_success(
                Method::Delete,
                &path,
                Body::json(&Value::Array(to_remove)),
                "removing roles",
            )
            .await?;
        }
        Ok(current)
    }

    /// Sends the user an email to set a password and verify the address.
    pub async fn send_invitation(&self, id: &str) -> Result<(), AdminError> {
        self.expect_success(
            Method::Put,
            &format!("/users/{}/execute-actions-email", percent_encode(id)),
            Body::json(&json!(["UPDATE_PASSWORD", "VERIFY_EMAIL"])),
            "sending the invitation",
        )
        .await
    }

    async fn roles_of(&self, id: &str) -> Result<Vec<Role>, AdminError> {
        let mapped: Vec<KcRole> = self
            .json(
                Method::Get,
                &format!("/users/{}/role-mappings/realm", percent_encode(id)),
                Body::default(),
                "reading the roles of a user",
            )
            .await?;
        let mut roles: Vec<Role> = mapped
            .iter()
            .filter_map(|role| Role::from_name(&role.name))
            .collect();
        roles.sort();
        roles.dedup();
        Ok(roles)
    }

    async fn role_representations<'a>(
        &self,
        roles: impl Iterator<Item = &'a Role>,
    ) -> Result<Vec<Value>, AdminError> {
        let mut out = Vec::new();
        for role in roles {
            let representation: KcRole = self
                .json(
                    Method::Get,
                    &format!("/roles/{}", percent_encode(role.as_str())),
                    Body::default(),
                    "reading a role",
                )
                .await?;
            out.push(json!({ "id": representation.id, "name": representation.name }));
        }
        Ok(out)
    }

    async fn json<T: serde::de::DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Body,
        what: &str,
    ) -> Result<T, AdminError> {
        let response = self.call(method, path, body).await?;
        match response.status {
            200..=299 => serde_json::from_slice(&response.body)
                .map_err(|_| AdminError::Malformed(what.to_owned())),
            404 => Err(AdminError::NotFound),
            status => Err(AdminError::Rejected {
                status,
                what: what.to_owned(),
            }),
        }
    }

    async fn expect_success(
        &self,
        method: Method,
        path: &str,
        body: Body,
        what: &str,
    ) -> Result<(), AdminError> {
        let response = self.call(method, path, body).await?;
        match response.status {
            200..=299 => Ok(()),
            404 => Err(AdminError::NotFound),
            409 => Err(AdminError::Conflict),
            status => Err(AdminError::Rejected {
                status,
                what: what.to_owned(),
            }),
        }
    }

    /// Calls the Admin API with a service token; renews the token once if Keycloak rejects it.
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Body,
    ) -> Result<HttpResponse, AdminError> {
        let url = format!("{}{path}", self.base);
        for attempt in 0..2 {
            let token = self.tokens.token().await?;
            let response = self
                .http
                .send(method, url.clone(), Some(token), body.clone())
                .await
                .map_err(AdminError::Unreachable)?;
            if response.status == 401 && attempt == 0 {
                self.tokens.invalidate().await;
                continue;
            }
            return Ok(response);
        }
        unreachable!("the loop returns in its last iteration")
    }
}
