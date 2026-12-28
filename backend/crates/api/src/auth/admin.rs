//! User management through the admin API of the tenant's Rauthy (E22-05).
//!
//! The backend authenticates with an API key (`Authorization: API-Key <name>$<secret>`) that only has the rights
//! `Users` read/create/update and `Roles` read (see `deploy/rauthy/bootstrap/api_keys.json`). Users, credentials and
//! passkeys stay in Rauthy; FediFinance stores no copy. Only the roles known to FediFinance are managed here: other
//! roles of a user (e.g. Rauthy's own) and the role of the AI service account are left untouched.
//!
//! Rauthy's list endpoint returns neither roles nor the enabled flag and cannot search, so the list is read completely,
//! filtered and paged here and only the users of the requested page are read in detail. Creating a user always sends
//! the invitation email (set a password or register a passkey).

use std::collections::BTreeSet;

use fedifinance_common::config::AdminApiKey;
use fedifinance_domain::auth::Role;
use serde::Deserialize;
use serde_json::{Value, json};

use super::http::{Body, HttpClient, HttpResponse, Method, percent_encode};

/// Rauthy rejects `user_expires` before this time (epoch seconds, 2024-07-01).
pub const MIN_ACCESS_EXPIRES_AT: i64 = 1_719_784_800;

/// More pages than this are not read (a safety net against a provider that never stops).
const MAX_LIST_PAGES: usize = 100;
const MAX_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error("the user does not exist")]
    NotFound,
    #[error("a user with this email address already exists")]
    Conflict,
    #[error("cannot reach Rauthy: {0}")]
    Unreachable(String),
    #[error("Rauthy answered {status} to {what}")]
    Rejected { status: u16, what: String },
    #[error("Rauthy sent an unexpected response to {0}")]
    Malformed(String),
}

/// A user as managed by FediFinance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedUser {
    pub id: String,
    pub email: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub enabled: bool,
    pub email_verified: bool,
    /// Only the roles that can be assigned to people.
    pub roles: Vec<Role>,
    /// End of a time-limited access (epoch seconds, Rauthy's `user_expires`).
    pub access_expires_at: Option<i64>,
}

/// Data to create a user.
#[derive(Debug, Clone)]
pub struct NewUser {
    pub email: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub roles: Vec<Role>,
    pub access_expires_at: Option<i64>,
}

/// A user in Rauthy's list or detail representation (the list lacks roles and flags).
#[derive(Deserialize)]
struct RauthyUser {
    id: String,
    email: Option<String>,
    given_name: Option<String>,
    family_name: Option<String>,
    #[serde(default)]
    roles: Vec<String>,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    email_verified: bool,
    user_expires: Option<i64>,
}

/// Rauthy insists on a name of 1 to 32 characters; users without a name get this placeholder.
const NO_NAME: &str = "-";

/// Roles that FediFinance assigns to people (not the AI service account, not Rauthy's own roles).
fn is_managed(name: &str) -> bool {
    Role::from_name(name).is_some_and(|role| role != Role::AiService)
}

impl RauthyUser {
    fn into_user(self) -> ManagedUser {
        let mut roles: Vec<Role> = self
            .roles
            .iter()
            .filter(|name| is_managed(name))
            .filter_map(|name| Role::from_name(name))
            .collect();
        roles.sort();
        roles.dedup();
        ManagedUser {
            id: self.id,
            email: self.email,
            first_name: self.given_name.filter(|name| name != NO_NAME),
            last_name: self.family_name.filter(|name| name != NO_NAME),
            enabled: self.enabled,
            email_verified: self.email_verified,
            roles,
            access_expires_at: self.user_expires,
        }
    }
}

/// Client of Rauthy's admin API.
pub struct RauthyAdmin {
    http: HttpClient,
    base: String,
    authorization: String,
}

impl RauthyAdmin {
    /// `base` is the admin API root, e.g. `https://<tenant-domain>/auth/v1`, without trailing slash.
    pub fn new(http: HttpClient, base: String, key: &AdminApiKey) -> Self {
        Self {
            http,
            base,
            authorization: format!("API-Key {}${}", key.name, key.secret.expose()),
        }
    }

    /// One page of users (ordered by email) and the total number of matches. `search` is a case-insensitive part of
    /// the email address or the name.
    pub async fn list_users(
        &self,
        search: Option<&str>,
        first: i64,
        max: i64,
    ) -> Result<(Vec<ManagedUser>, u64), AdminError> {
        let mut all = self.all_users().await?;
        if let Some(term) = search.map(str::to_lowercase) {
            all.retain(|user| {
                [&user.email, &user.given_name, &user.family_name]
                    .into_iter()
                    .flatten()
                    .any(|value| value.to_lowercase().contains(&term))
            });
        }
        all.sort_by_cached_key(|user| user.email.clone().unwrap_or_default().to_lowercase());
        let total = all.len() as u64;
        let skip = usize::try_from(first).unwrap_or(0);
        let take = usize::try_from(max).unwrap_or(0);
        let mut users = Vec::new();
        for listed in all.into_iter().skip(skip).take(take) {
            users.push(self.get_user(&listed.id).await?);
        }
        Ok((users, total))
    }

    pub async fn get_user(&self, id: &str) -> Result<ManagedUser, AdminError> {
        Ok(self.read(id).await?.into_user())
    }

    /// Creates the user with its roles; Rauthy sends the invitation email.
    pub async fn create_user(&self, new: &NewUser) -> Result<ManagedUser, AdminError> {
        let mut body = json!({
            "email": new.email,
            "given_name": new.first_name.as_deref().unwrap_or(NO_NAME),
            "family_name": new.last_name.as_deref().unwrap_or(NO_NAME),
            "language": "de",
            "roles": new.roles.iter().map(|role| role.as_str()).collect::<Vec<_>>(),
        });
        if let Some(expires) = new.access_expires_at {
            body["user_expires"] = json!(expires);
        }
        let response = self.call(Method::Post, "/users", Body::json(&body)).await?;
        let user = parse::<RauthyUser>(&response, "creating a user")?.into_user();
        // Rauthy silently drops roles it does not know.
        if !same_roles(&user.roles, &new.roles) {
            return Err(AdminError::Malformed(
                "creating a user: the roles were not applied (are they defined in Rauthy?)".into(),
            ));
        }
        Ok(user)
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), AdminError> {
        self.patch(id, "enabled", json!(enabled)).await.map(|_| ())
    }

    /// Makes `roles` the complete set of roles of the user that can be assigned to people. Returns the previous
    /// set. Other roles (the AI service role, Rauthy's own roles) are kept.
    pub async fn set_roles(&self, id: &str, roles: &[Role]) -> Result<Vec<Role>, AdminError> {
        let current = self.read(id).await?;
        let mut names: Vec<String> = current
            .roles
            .iter()
            .filter(|name| !is_managed(name))
            .cloned()
            .collect();
        let previous = current.into_user().roles;
        names.extend(roles.iter().map(|role| role.as_str().to_owned()));
        let updated = self.patch(id, "roles", json!(names)).await?.into_user();
        if !same_roles(&updated.roles, roles) {
            return Err(AdminError::Malformed(
                "changing the roles: they were not applied (are they defined in Rauthy?)".into(),
            ));
        }
        Ok(previous)
    }

    async fn read(&self, id: &str) -> Result<RauthyUser, AdminError> {
        let path = format!("/users/{}", percent_encode(id));
        let response = self.call(Method::Get, &path, Body::default()).await?;
        parse(&response, "reading a user")
    }

    /// Sets one attribute of a user; answers the changed user.
    async fn patch(&self, id: &str, key: &str, value: Value) -> Result<RauthyUser, AdminError> {
        let path = format!("/users/{}", percent_encode(id));
        let body = json!({ "put": [{ "key": key, "value": value }], "del": [] });
        let response = self.call(Method::Patch, &path, Body::json(&body)).await?;
        parse(&response, "changing a user")
    }

    /// All users in Rauthy's simple representation. Above Rauthy's pagination threshold the answer is split into
    /// pages (`206` with `x-continuation-token`).
    async fn all_users(&self) -> Result<Vec<RauthyUser>, AdminError> {
        let mut users = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let path = match &token {
                Some(token) => format!("/users?continuation_token={}", percent_encode(token)),
                None => "/users".to_owned(),
            };
            let response = self.call(Method::Get, &path, Body::default()).await?;
            users.extend(parse::<Vec<RauthyUser>>(&response, "listing users")?);
            match response.continuation_token {
                Some(next) if response.status == 206 => token = Some(next),
                _ => return Ok(users),
            }
        }
        Err(AdminError::Malformed(
            "listing users: too many pages".into(),
        ))
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Body,
    ) -> Result<HttpResponse, AdminError> {
        let mut headers = vec![("authorization".to_owned(), self.authorization.clone())];
        if let Some(content_type) = body.content_type {
            headers.push(("content-type".to_owned(), content_type.to_owned()));
        }
        let response = self
            .http
            .exchange(
                method,
                format!("{}{path}", self.base),
                headers,
                body.bytes,
                MAX_RESPONSE_BYTES,
            )
            .await
            .map_err(AdminError::Unreachable)?;
        match response.status {
            200..=299 => Ok(response),
            404 => Err(AdminError::NotFound),
            400 if String::from_utf8_lossy(&response.body).contains("already") => {
                Err(AdminError::Conflict)
            }
            406 if is_duplicate_email(method, path, &response.body) => Err(AdminError::Conflict),
            status => Err(AdminError::Rejected {
                status,
                what: format!("{method:?} {}", path.split('?').next().unwrap_or(path)),
            }),
        }
    }
}

fn is_duplicate_email(method: Method, path: &str, body: &[u8]) -> bool {
    method == Method::Post
        && path == "/users"
        && serde_json::from_slice::<Value>(body)
            .ok()
            .is_some_and(|error| {
                error.get("message").and_then(Value::as_str)
                    == Some("UNIQUE constraint on: 'email'")
            })
}

fn parse<T: serde::de::DeserializeOwned>(
    response: &HttpResponse,
    what: &str,
) -> Result<T, AdminError> {
    serde_json::from_slice(&response.body).map_err(|_| AdminError::Malformed(what.to_owned()))
}

fn same_roles(have: &[Role], wanted: &[Role]) -> bool {
    have.iter().collect::<BTreeSet<_>>() == wanted.iter().collect::<BTreeSet<_>>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rauthy_user(roles: &[&str]) -> RauthyUser {
        serde_json::from_value(json!({
            "id": "u1", "email": "a@example.com", "given_name": "A", "family_name": "B",
            "roles": roles, "enabled": true, "email_verified": true, "user_expires": 1893456000
        }))
        .unwrap()
    }

    #[test]
    fn only_roles_for_people_are_shown() {
        let user =
            rauthy_user(&["reader", "ai-service", "rauthy_admin", "owner", "reader"]).into_user();
        assert_eq!(user.roles, vec![Role::Owner, Role::Reader]);
        assert_eq!(user.access_expires_at, Some(1_893_456_000));
        assert!(user.enabled && user.email_verified);
    }

    #[test]
    fn the_placeholder_name_is_not_shown() {
        let user: RauthyUser = serde_json::from_value(
            json!({ "id": "u1", "given_name": NO_NAME, "family_name": "B" }),
        )
        .unwrap();
        let user = user.into_user();
        assert_eq!((user.first_name, user.last_name), (None, Some("B".into())));
    }

    #[test]
    fn list_entries_lack_roles_and_flags() {
        let user: RauthyUser =
            serde_json::from_value(json!({ "id": "u1", "email": "a@example.com" })).unwrap();
        let user = user.into_user();
        assert!(user.roles.is_empty() && !user.enabled);
    }

    #[test]
    fn managed_roles_exclude_the_service_role_and_foreign_names() {
        assert!(is_managed("clerk") && is_managed("tax-advisor"));
        assert!(!is_managed("ai-service") && !is_managed("admin"));
    }

    #[test]
    fn the_key_header_has_the_form_name_dollar_secret() {
        let key = AdminApiKey {
            name: "n".into(),
            secret: fedifinance_common::config::Secret::new("s"),
        };
        let admin = RauthyAdmin::new(HttpClient::new(), "http://x".into(), &key);
        assert_eq!(admin.authorization, "API-Key n$s");
    }

    #[test]
    fn duplicate_email_is_distinguished_from_other_rejections() {
        let duplicate = br#"{"error":"NotAccepted","message":"UNIQUE constraint on: 'email'"}"#;
        assert!(is_duplicate_email(Method::Post, "/users", duplicate));
        assert!(!is_duplicate_email(Method::Patch, "/users", duplicate));
        assert!(!is_duplicate_email(Method::Post, "/users/1", duplicate));
        assert!(!is_duplicate_email(
            Method::Post,
            "/users",
            br#"{"message":"UNIQUE constraint on: 'id'"}"#
        ));
        assert!(!is_duplicate_email(Method::Post, "/users", b"not json"));
    }
}
