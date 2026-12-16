use fedifinance_infra::{
    federation_links::{FederationLinks, LinkValues},
    federation_profiles::FederationProfiles,
    testing::TestDb,
};
use serde_json::json;

async fn link(links: &FederationLinks, state: &str) {
    let values = LinkValues {
        actor_url: "https://acme.example/actor".to_owned(),
        state: state.to_owned(),
        local_follow: None,
        remote_follow: None,
    };
    let current = links.get("acme.example").await.unwrap();
    links
        .save("acme.example", current.as_ref(), &values)
        .await
        .unwrap()
        .expect("saved");
}

#[tokio::test]
async fn a_newer_version_replaces_the_stored_one_and_an_older_one_changes_nothing() {
    let db = TestDb::start().await;
    let links = FederationLinks::new(db.pool.clone());
    let profiles = FederationProfiles::new(db.pool.clone());
    let actor = "https://acme.example/actor";

    // Only linked partners have a profile.
    link(&links, "received").await;
    let data = json!({"name": "Acme GmbH"});
    assert_eq!(
        profiles
            .save("acme.example", actor, 1, &data, false)
            .await
            .unwrap(),
        None
    );
    link(&links, "linked").await;

    let first = profiles
        .save("acme.example", actor, 2, &data, false)
        .await
        .unwrap()
        .expect("stored");
    assert_eq!((first.version, first.data.clone()), (2, data.clone()));

    // The same version again and an older one are not stored.
    let renamed = json!({"name": "Acme AG"});
    for version in [2, 1] {
        assert_eq!(
            profiles
                .save("acme.example", actor, version, &renamed, false)
                .await
                .unwrap(),
            None
        );
    }
    assert_eq!(
        profiles.get("acme.example").await.unwrap().unwrap().data,
        data
    );

    let newer = profiles
        .save("acme.example", actor, 3, &renamed, false)
        .await
        .unwrap()
        .expect("stored");
    assert_eq!((newer.version, newer.data), (3, renamed));
    assert!(newer.received_at >= first.received_at);

    // A fetch is the current state of the partner, even if its version is lower (e.g. after a restore).
    let restored = profiles
        .save("acme.example", actor, 1, &data, true)
        .await
        .unwrap()
        .expect("stored");
    assert_eq!((restored.version, restored.data), (1, data));
}

#[tokio::test]
async fn the_profile_is_removed_with_the_link() {
    let db = TestDb::start().await;
    let links = FederationLinks::new(db.pool.clone());
    let profiles = FederationProfiles::new(db.pool.clone());
    link(&links, "linked").await;
    profiles
        .save(
            "acme.example",
            "https://acme.example/actor",
            1,
            &json!({}),
            false,
        )
        .await
        .unwrap()
        .expect("stored");
    assert!(profiles.delete("acme.example").await.unwrap());
    assert!(!profiles.delete("acme.example").await.unwrap());
    assert_eq!(profiles.get("acme.example").await.unwrap(), None);
}
