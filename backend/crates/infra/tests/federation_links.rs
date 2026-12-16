use fedifinance_infra::{
    federation_links::{FederationLinks, LinkValues},
    testing::TestDb,
};

fn values(state: &str) -> LinkValues {
    LinkValues {
        actor_url: "https://acme.example/actor".to_owned(),
        state: state.to_owned(),
        local_follow: Some("https://f1.com/activities/1".to_owned()),
        remote_follow: None,
    }
}

#[tokio::test]
async fn a_link_is_created_once_and_changed_with_its_latest_revision() {
    let db = TestDb::start().await;
    let links = FederationLinks::new(db.pool.clone());
    assert_eq!(links.get("acme.example").await.unwrap(), None);

    let created = links
        .save("acme.example", None, &values("requested"))
        .await
        .unwrap()
        .expect("created");
    assert_eq!((created.state.as_str(), created.revision), ("requested", 1));
    assert_eq!(
        created.local_follow.as_deref(),
        Some("https://f1.com/activities/1")
    );
    // A second creation of the same domain loses.
    assert_eq!(
        links
            .save("acme.example", None, &values("received"))
            .await
            .unwrap(),
        None
    );

    let linked = links
        .save("acme.example", Some(&created), &values("linked"))
        .await
        .unwrap()
        .expect("changed");
    assert_eq!((linked.state.as_str(), linked.revision), ("linked", 2));
    assert!(linked.updated_at >= created.updated_at);
    // A change that was based on the old revision is refused and stores nothing.
    assert_eq!(
        links
            .save("acme.example", Some(&created), &values("removed"))
            .await
            .unwrap(),
        None
    );
    assert_eq!(links.get("acme.example").await.unwrap(), Some(linked));
}

#[tokio::test]
async fn concurrent_changes_have_one_winner() {
    let db = TestDb::start().await;
    let links = FederationLinks::new(db.pool.clone());
    let created = links
        .save("acme.example", None, &values("requested"))
        .await
        .unwrap()
        .unwrap();
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let links = links.clone();
            let created = created.clone();
            tokio::spawn(async move {
                links
                    .save("acme.example", Some(&created), &values("linked"))
                    .await
                    .unwrap()
                    .is_some()
            })
        })
        .collect();
    let mut winners = 0;
    for handle in handles {
        winners += usize::from(handle.await.unwrap());
    }
    assert_eq!(winners, 1);
}

#[tokio::test]
async fn links_are_listed_by_state_and_can_be_deleted_if_unchanged() {
    let db = TestDb::start().await;
    let links = FederationLinks::new(db.pool.clone());
    let a = links
        .save("a.example", None, &values("received"))
        .await
        .unwrap()
        .unwrap();
    links
        .save("b.example", None, &values("linked"))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(links.list(&[], 10).await.unwrap().len(), 2);
    let received = links.list(&["received".to_owned()], 10).await.unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].domain, "a.example");
    assert_eq!(links.list(&[], 1).await.unwrap().len(), 1);
    // The most recently changed link comes first.
    assert_eq!(links.list(&[], 10).await.unwrap()[0].domain, "b.example");

    let changed = links
        .save("a.example", Some(&a), &values("linked"))
        .await
        .unwrap()
        .unwrap();
    assert!(!links.delete(&a).await.unwrap());
    assert!(links.delete(&changed).await.unwrap());
    assert_eq!(links.get("a.example").await.unwrap(), None);
}

#[tokio::test]
async fn the_database_refuses_an_unknown_state() {
    let db = TestDb::start().await;
    let links = FederationLinks::new(db.pool.clone());
    assert!(
        links
            .save("a.example", None, &values("pending"))
            .await
            .is_err()
    );
}
