//! The S3 provisioning files (`deploy/rustfs`) must keep the archive user restricted and the
//! lifecycle rules in line with the prefixes of `docs/storage.md` §3.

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
        other => panic!("expected string or array, got {other}"),
    }
}

fn statements(policy: &Value) -> &Vec<Value> {
    policy["Statement"].as_array().expect("Statement array")
}

fn actions(policy: &Value) -> BTreeSet<&str> {
    statements(policy)
        .iter()
        .flat_map(|s| strings(&s["Action"]))
        .collect()
}

#[test]
fn archive_policy_grants_no_delete_bypass_or_bucket_changes() {
    let policy = load("policies/archive.json");
    for statement in statements(&policy) {
        assert_eq!(statement["Effect"], "Allow");
    }
    let forbidden = [
        "s3:BypassGovernanceRetention",
        "s3:PutLifecycleConfiguration",
        "s3:PutBucketLifecycle",
        "s3:PutBucketObjectLockConfiguration",
    ];
    for action in actions(&policy) {
        assert!(!action.contains('*'), "wildcard action {action}");
        assert!(!action.starts_with("s3:DeleteObject"), "{action}");
        assert!(!action.starts_with("s3:PutBucket"), "{action}");
        assert!(!forbidden.contains(&action), "{action}");
    }
    let needed = [
        "s3:GetBucketVersioning",
        "s3:GetBucketObjectLockConfiguration",
        "s3:PutObject",
        "s3:PutObjectRetention",
        "s3:PutObjectLegalHold",
    ];
    for action in needed {
        assert!(actions(&policy).contains(action), "{action} is missing");
    }
}

#[test]
fn policies_refer_only_to_their_own_bucket() {
    for name in ["policies/data.json", "policies/archive.json"] {
        let policy = load(name);
        for statement in statements(&policy) {
            for resource in strings(&statement["Resource"]) {
                assert!(
                    ["arn:aws:s3:::@BUCKET@", "arn:aws:s3:::@BUCKET@/*"].contains(&resource),
                    "{name}: unexpected resource {resource}"
                );
            }
        }
    }
}

#[test]
fn lifecycle_rules_cover_exactly_the_temporary_prefixes() {
    let lifecycle = load("lifecycle/data.json");
    let rules = lifecycle["rules"].as_array().unwrap();
    let expiring: BTreeSet<&str> = rules
        .iter()
        .filter(|r| !r["expiration"].is_null())
        .map(|r| r["prefix"].as_str().unwrap())
        .collect();
    assert_eq!(
        expiring,
        BTreeSet::from(["uploads/", "previews/", "exports/", "tmp/"])
    );
    for rule in rules {
        assert_eq!(rule["status"], "Enabled");
        let prefix = rule["prefix"].as_str().unwrap();
        assert!(!prefix.starts_with("branding/") && !prefix.starts_with("ai/"));
        if prefix.is_empty() {
            // A bucket-wide rule may only clean up incomplete multipart uploads.
            assert!(rule["expiration"].is_null(), "bucket-wide expiration");
            assert_eq!(rule["abortIncompleteMultipartUploadDays"], 1);
        }
    }
}
