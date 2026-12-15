use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

fn load(relative_path: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(relative_path);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{relative_path} is valid JSON: {e}"))
}

fn actions(policy: &Value) -> BTreeSet<&str> {
    policy["Statement"]
        .as_array()
        .expect("policy has statements")
        .iter()
        .flat_map(|statement| {
            statement["Action"]
                .as_array()
                .expect("statement has actions")
                .iter()
                .map(|action| action.as_str().expect("action is a string"))
        })
        .collect()
}

fn resources(policy: &Value) -> BTreeSet<&str> {
    policy["Statement"]
        .as_array()
        .expect("policy has statements")
        .iter()
        .flat_map(|statement| {
            statement["Resource"]
                .as_array()
                .expect("statement has resources")
                .iter()
                .map(|resource| resource.as_str().expect("resource is a string"))
        })
        .collect()
}

#[test]
fn policies_are_limited_to_their_bucket_and_archive_actions_are_restricted() {
    let data = load("deploy/rustfs/policies/data.json");
    let archive = load("deploy/rustfs/policies/archive.json");

    let bucket_resources = BTreeSet::from(["arn:aws:s3:::@BUCKET@", "arn:aws:s3:::@BUCKET@/*"]);
    assert_eq!(resources(&data), bucket_resources);
    assert_eq!(resources(&archive), bucket_resources);

    assert_eq!(
        actions(&data),
        BTreeSet::from([
            "s3:AbortMultipartUpload",
            "s3:DeleteObject",
            "s3:GetBucketLocation",
            "s3:GetObject",
            "s3:ListBucket",
            "s3:PutObject",
        ])
    );

    let archive_actions = actions(&archive);
    assert_eq!(
        archive_actions,
        BTreeSet::from([
            "s3:GetBucketObjectLockConfiguration",
            "s3:GetBucketVersioning",
            "s3:GetObject",
            "s3:GetObjectLegalHold",
            "s3:GetObjectRetention",
            "s3:GetObjectVersion",
            "s3:ListBucket",
            "s3:ListBucketVersions",
            "s3:PutObject",
            "s3:PutObjectLegalHold",
            "s3:PutObjectRetention",
        ])
    );
    assert!(
        archive_actions.iter().all(|action| !action.contains('*')),
        "archive policy must not contain wildcard actions"
    );
    for forbidden in [
        "s3:DeleteObject",
        "s3:DeleteObjectVersion",
        "s3:BypassGovernanceRetention",
        "s3:PutBucketLifecycle",
        "s3:PutBucketObjectLockConfiguration",
        "s3:PutLifecycleConfiguration",
        "s3:*",
        "*",
    ] {
        assert!(
            !archive_actions.contains(forbidden),
            "archive policy must not grant {forbidden}"
        );
    }
}

#[test]
fn data_lifecycle_rules_expire_only_the_expected_prefixes() {
    let lifecycle = load("deploy/rustfs/lifecycle/data.json");
    let rules = lifecycle["rules"].as_array().expect("lifecycle has rules");
    let mut prefixes = BTreeMap::new();

    for rule in rules {
        assert_eq!(rule["status"], "Enabled");
        assert_eq!(rule["abortIncompleteMultipartUploadDays"], 1);
        let prefix = rule["prefix"].as_str().expect("rule has a prefix");
        let days = rule["expiration"]["days"]
            .as_u64()
            .expect("rule has an expiration");
        assert!(
            prefixes.insert(prefix, days).is_none(),
            "prefix {prefix} appears only once"
        );
    }

    assert_eq!(
        prefixes,
        BTreeMap::from([
            ("exports/", 7),
            ("previews/", 7),
            ("tmp/", 1),
            ("uploads/", 30),
        ])
    );
    assert!(!prefixes.contains_key("branding/"));
}
