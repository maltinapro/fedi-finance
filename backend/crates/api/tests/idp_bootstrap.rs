//! The Rauthy bootstrap templates (`deploy/rauthy/bootstrap`) must stay in line with the roles of the
//! domain and keep the security settings the backend relies on.

use std::collections::BTreeSet;
use std::path::Path;

use fedifinance_domain::auth::Role;
use serde_json::Value;

fn load(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../deploy/rauthy/bootstrap")
        .join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} is valid JSON: {e}"))
}

fn client(id: &str) -> Value {
    load("clients.json")
        .into_iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("client {id} is missing"))
}

fn flows(client: &Value) -> BTreeSet<&str> {
    client["flows_enabled"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect()
}

#[test]
fn bootstrap_roles_match_the_domain_roles() {
    let in_bootstrap: Vec<String> = load("roles.json")
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .collect();
    let in_bootstrap: BTreeSet<&str> = in_bootstrap.iter().map(String::as_str).collect();
    let in_domain: BTreeSet<&str> = Role::ALL.iter().map(|r| r.as_str()).collect();
    assert_eq!(in_bootstrap, in_domain);
}

#[test]
fn web_app_uses_the_authorization_code_flow_with_pkce_only() {
    let app = client("fedifinance-app");
    assert!(app["secret"].is_null(), "the web app is a public client");
    assert_eq!(
        flows(&app),
        BTreeSet::from(["authorization_code", "refresh_token"])
    );
    assert_eq!(app["challenges"], serde_json::json!(["S256"]));
    assert_eq!(app["access_token_alg"], "EdDSA");
    for key in [
        "redirect_uris",
        "post_logout_redirect_uris",
        "allowed_origins",
    ] {
        let uris = app[key].as_array().unwrap();
        assert!(!uris.is_empty());
        assert!(
            uris.iter()
                .all(|u| u.as_str().unwrap().starts_with("@APP_URL@")),
            "{key} only points to the app"
        );
    }
}

#[test]
fn service_clients_only_use_client_credentials_with_generated_secrets() {
    for id in ["fedifinance-ai", "fedifinance-backend-ai"] {
        let c = client(id);
        assert_eq!(flows(&c), BTreeSet::from(["client_credentials"]), "{id}");
        assert_eq!(c["secret"], "generate", "{id}");
    }
}

#[test]
fn api_keys_have_least_privilege() {
    let keys = load("api_keys.json");
    let access = |name: &str| -> BTreeSet<String> {
        keys.iter()
            .find(|k| k["name"] == name)
            .unwrap_or_else(|| panic!("API key {name} is missing"))["access"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|a| {
                let group = a["group"].as_str().unwrap().to_owned();
                a["access_rights"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(move |r| format!("{group}:{}", r.as_str().unwrap()))
            })
            .collect()
    };
    // User management: no delete, no client or provider administration.
    assert_eq!(
        access("fedifinance-backend"),
        BTreeSet::from(
            ["Users:read", "Users:create", "Users:update", "Roles:read"].map(String::from)
        )
    );
    // Provisioning: audience and branding of the clients, external providers (SSO), password policy (Secrets:update,
    // which cannot read any secret); never delete.
    assert_eq!(
        access("fedifinance-provision"),
        BTreeSet::from(
            [
                "Clients:read",
                "Clients:update",
                "AuthProviders:read",
                "AuthProviders:create",
                "AuthProviders:update",
                "Secrets:update",
            ]
            .map(String::from)
        )
    );
    assert!(keys.iter().all(|k| k["secret"] == "generate"));
}

#[test]
fn templates_ship_no_plain_secrets() {
    for name in ["clients.json", "api_keys.json"] {
        for entry in load(name) {
            let secret = &entry["secret"];
            assert!(
                secret.is_null() || secret == "generate",
                "{name}: secrets are generated at bootstrap, never committed"
            );
        }
    }
}
