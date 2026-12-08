//! The Keycloak realm template (`deploy/keycloak`) must stay in line with the roles of the domain
//! and keep the security settings the backend relies on.

use std::collections::BTreeSet;
use std::path::Path;

use fedifinance_domain::auth::Role;
use serde_json::Value;

fn template() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../deploy/keycloak/realm.template.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).expect("the realm template is valid JSON")
}

fn client<'a>(realm: &'a Value, id: &str) -> &'a Value {
    realm["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["clientId"] == id)
        .unwrap_or_else(|| panic!("client {id} is missing"))
}

fn audiences(client: &Value) -> BTreeSet<&str> {
    client["protocolMappers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["protocolMapper"] == "oidc-audience-mapper")
        .filter_map(|m| m["config"]["included.client.audience"].as_str())
        .collect()
}

#[test]
fn realm_roles_match_the_domain_roles() {
    let realm = template();
    let in_realm: BTreeSet<&str> = realm["roles"]["realm"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    let in_domain: BTreeSet<&str> = Role::ALL.iter().map(|r| r.as_str()).collect();
    assert_eq!(in_realm, in_domain);
}

#[test]
fn web_app_uses_the_authorization_code_flow_with_pkce_only() {
    let realm = template();
    let app = client(&realm, "fedifinance-app");
    assert_eq!(app["publicClient"], true);
    assert_eq!(app["standardFlowEnabled"], true);
    assert_eq!(app["implicitFlowEnabled"], false);
    assert_eq!(app["directAccessGrantsEnabled"], false);
    assert_eq!(app["serviceAccountsEnabled"], false);
    assert_eq!(app["attributes"]["pkce.code.challenge.method"], "S256");
    assert!(audiences(app).contains("fedifinance-api"));
    let uris = app["redirectUris"].as_array().unwrap();
    assert!(
        uris.iter()
            .all(|u| u.as_str().unwrap().starts_with("@APP_URL@"))
    );
}

#[test]
fn api_is_a_bearer_only_resource_and_the_ai_client_a_service_account() {
    let realm = template();
    let api = client(&realm, "fedifinance-api");
    assert_eq!(api["bearerOnly"], true);

    let ai = client(&realm, "fedifinance-ai");
    assert_eq!(ai["serviceAccountsEnabled"], true);
    assert_eq!(ai["standardFlowEnabled"], false);
    assert_eq!(ai["directAccessGrantsEnabled"], false);
    assert!(audiences(ai).contains("fedifinance-api"));
    let service_account = realm["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["serviceAccountClientId"] == "fedifinance-ai")
        .expect("the service account of the AI client is declared");
    assert_eq!(
        service_account["realmRoles"],
        serde_json::json!(["ai-service"])
    );
}

#[test]
fn backend_service_clients_have_least_privilege() {
    let realm = template();
    let user = |client_id: &str| {
        realm["users"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["serviceAccountClientId"] == client_id)
            .unwrap_or_else(|| panic!("service account of {client_id} is declared"))
            .clone()
    };

    // Admin API: user management only, no realm administration and no FediFinance role.
    let admin = client(&realm, "fedifinance-backend");
    assert_eq!(admin["serviceAccountsEnabled"], true);
    assert_eq!(admin["standardFlowEnabled"], false);
    assert_eq!(admin["directAccessGrantsEnabled"], false);
    // Keycloak >= 26.8 only accepts tokens with the Admin API audience, which this built-in scope adds.
    assert!(
        admin["defaultClientScopes"]
            .as_array()
            .unwrap()
            .contains(&"kc-admin-api".into())
    );
    let account = user("fedifinance-backend");
    assert!(account.get("realmRoles").is_none());
    let granted: BTreeSet<&str> = account["clientRoles"]["realm-management"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(
        granted,
        BTreeSet::from(["manage-users", "query-users", "view-realm", "view-users"])
    );

    // AI gateway: its own token with its own audience, never usable against the API.
    let outbound = client(&realm, "fedifinance-backend-ai");
    assert_eq!(outbound["serviceAccountsEnabled"], true);
    assert!(audiences(outbound).contains("fedifinance-ai-gateway"));
    assert!(!audiences(outbound).contains("fedifinance-api"));
    let account = user("fedifinance-backend-ai");
    assert!(account.get("realmRoles").is_none() && account.get("clientRoles").is_none());
    assert_eq!(client(&realm, "fedifinance-ai-gateway")["bearerOnly"], true);
}

#[test]
fn template_ships_no_users_secrets_or_real_hosts() {
    let realm = template();
    let users = realm["users"].as_array().unwrap();
    assert!(users.iter().all(|u| u.get("credentials").is_none()));
    assert!(
        realm["clients"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c.get("secret").is_none())
    );
    assert_eq!(realm["bruteForceProtected"], true);
    assert_eq!(realm["registrationAllowed"], false);
    assert_eq!(realm["sslRequired"], "external");
}
