//! The policy templates and lifecycle rules in `deploy/rustfs` protect the archive bucket and keep the data
//! bucket tidy (E23-03, docs/storage.md §3/§4). They are static files, so this test reads them like `idp_bootstrap.rs`.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

fn load(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../deploy/rustfs")
        .join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} is valid JSON: {e}"))
}

fn strings(value: &Value) -> Vec<&str> {
    match value {
        Value::String(s) => vec![s.as_str()],
        Value::Array(items) => items.iter().map(|v| v.as_str().unwrap()).collect(),
        other => panic!("expected a string or an array of strings, got {other}"),
    }
}

fn statements(policy: &str) -> Vec<Value> {
    load(policy)["Statement"].as_array().unwrap().clone()
}

fn actions(policy: &str) -> BTreeSet<String> {
    statements(policy)
        .iter()
        .flat_map(|s| strings(&s["Action"]).into_iter().map(str::to_owned))
        .collect()
}

#[test]
fn archive_policy_grants_only_the_intended_actions() {
    let granted = actions("policies/archive.json");
    let expected: BTreeSet<String> = [
        "s3:ListBucket",
        "s3:ListBucketVersions",
        "s3:GetBucketVersioning",
        "s3:GetBucketObjectLockConfiguration",
        "s3:GetObject",
        "s3:GetObjectVersion",
        "s3:PutObject",
        "s3:PutObjectRetention",
        "s3:GetObjectRetention",
        "s3:PutObjectLegalHold",
        "s3:GetObjectLegalHold",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(granted, expected);
}

#[test]
fn archive_policy_has_none_of_the_forbidden_actions() {
    for action in actions("policies/archive.json") {
        assert!(!action.contains('*'), "wildcard action {action}");
        for forbidden in [
            "s3:DeleteObject",
            "s3:BypassGovernanceRetention",
            "s3:PutBucket",
            "s3:PutLifecycleConfiguration",
            "s3:PutBucketObjectLockConfiguration",
        ] {
            assert!(
                !action.starts_with(forbidden),
                "the archive policy must not grant {action}"
            );
        }
    }
}

#[test]
fn policies_only_allow_and_only_touch_the_bucket_placeholder() {
    for policy in ["policies/data.json", "policies/archive.json"] {
        let allowed = [
            "arn:aws:s3:::@BUCKET@".to_owned(),
            "arn:aws:s3:::@BUCKET@/*".to_owned(),
        ];
        for statement in statements(policy) {
            assert_eq!(statement["Effect"], "Allow", "{policy}");
            for resource in strings(&statement["Resource"]) {
                assert!(
                    allowed.iter().any(|a| a == resource),
                    "{policy} refers to {resource}"
                );
            }
        }
    }
}

#[test]
fn bucket_level_actions_use_the_bucket_and_object_actions_the_objects() {
    for policy in ["policies/data.json", "policies/archive.json"] {
        for statement in statements(policy) {
            let on_objects = strings(&statement["Resource"])
                .iter()
                .all(|r| r.ends_with("/*"));
            for action in strings(&statement["Action"]) {
                let object_action = action.contains("Object") && !action.contains("Bucket");
                let multipart = action == "s3:AbortMultipartUpload";
                assert_eq!(
                    on_objects,
                    object_action || multipart,
                    "{policy}: {action} is on the wrong resource"
                );
            }
        }
    }
}

#[test]
fn data_lifecycle_expires_the_temporary_prefixes_only() {
    let lifecycle = load("lifecycle/data.json");
    let rules = lifecycle["rules"].as_array().unwrap();
    let prefixes: BTreeSet<&str> = rules
        .iter()
        .map(|r| r["prefix"].as_str().unwrap())
        .collect();
    assert_eq!(
        prefixes,
        BTreeSet::from(["uploads/", "previews/", "exports/", "tmp/"])
    );
    assert_eq!(rules.len(), prefixes.len(), "one rule per prefix");
    for rule in rules {
        assert_eq!(rule["status"], "Enabled");
        assert!(rule["expiration"]["days"].as_u64().unwrap() >= 1);
    }
}
