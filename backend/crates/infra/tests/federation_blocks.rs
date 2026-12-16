use fedifinance_infra::{federation_blocks::FederationBlocks, testing::TestDb};

fn candidates(list: &[&str]) -> Vec<String> {
    list.iter().map(|domain| (*domain).to_owned()).collect()
}

#[tokio::test]
async fn a_domain_is_blocked_once_and_the_block_can_be_lifted() {
    let db = TestDb::start().await;
    let blocks = FederationBlocks::new(db.pool.clone());
    assert!(blocks.list().await.unwrap().is_empty());

    let block = blocks
        .add("evil.example", "spam", "owner")
        .await
        .unwrap()
        .expect("blocked");
    assert_eq!(
        (&*block.domain, &*block.reason, &*block.created_by),
        ("evil.example", "spam", "owner")
    );
    // Blocking again changes nothing.
    assert_eq!(
        blocks.add("evil.example", "other", "x").await.unwrap(),
        None
    );
    assert_eq!(blocks.list().await.unwrap(), vec![block]);

    assert!(blocks.remove("evil.example").await.unwrap());
    assert!(!blocks.remove("evil.example").await.unwrap());
    assert!(blocks.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_block_applies_to_the_candidates_that_match() {
    let db = TestDb::start().await;
    let blocks = FederationBlocks::new(db.pool.clone());
    blocks.add("evil.example", "", "owner").await.unwrap();
    blocks.add("shop.f1.com", "", "owner").await.unwrap();

    let found = blocks
        .find(&candidates(&["a.evil.example", "evil.example", "example"]))
        .await
        .unwrap();
    assert_eq!(
        found.map(|block| block.domain),
        Some("evil.example".to_owned())
    );
    assert!(
        blocks
            .find(&candidates(&["f1.com", "com"]))
            .await
            .unwrap()
            .is_none()
    );
    assert!(blocks.find(&[]).await.unwrap().is_none());
}

#[tokio::test]
async fn domains_are_stored_in_lower_case_only() {
    let db = TestDb::start().await;
    let blocks = FederationBlocks::new(db.pool.clone());
    assert!(blocks.add("Evil.Example", "", "owner").await.is_err());
}
