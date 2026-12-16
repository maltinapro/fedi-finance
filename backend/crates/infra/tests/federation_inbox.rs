use std::time::Duration;

use fedifinance_infra::{
    federation_inbox::{FederationInbox, NewActivity},
    testing::TestDb,
};
use time::OffsetDateTime;

fn activity(id: &str, body: &[u8]) -> NewActivity {
    NewActivity {
        activity_id: format!("https://acme.example/activities/{id}"),
        actor: "https://acme.example/actor".to_owned(),
        key_id: "https://acme.example/actor#key-1".to_owned(),
        body: body.to_vec(),
    }
}

#[tokio::test]
async fn a_nonce_is_accepted_once_per_key() {
    let db = TestDb::start().await;
    let inbox = FederationInbox::new(db.pool.clone());
    let until = OffsetDateTime::now_utc() + Duration::from_secs(300);

    assert!(inbox.claim_nonce("key-1", "nonce-a", until).await.unwrap());
    assert!(!inbox.claim_nonce("key-1", "nonce-a", until).await.unwrap());
    // Another nonce or another key is independent.
    assert!(inbox.claim_nonce("key-1", "nonce-b", until).await.unwrap());
    assert!(inbox.claim_nonce("key-2", "nonce-a", until).await.unwrap());
}

#[tokio::test]
async fn concurrent_claims_of_a_nonce_have_one_winner() {
    let db = TestDb::start().await;
    let inbox = FederationInbox::new(db.pool.clone());
    let until = OffsetDateTime::now_utc() + Duration::from_secs(300);
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let inbox = inbox.clone();
            tokio::spawn(async move { inbox.claim_nonce("key-1", "race", until).await.unwrap() })
        })
        .collect();
    let mut winners = 0;
    for handle in handles {
        winners += usize::from(handle.await.unwrap());
    }
    assert_eq!(winners, 1);
}

#[tokio::test]
async fn expired_nonces_are_forgotten() {
    let db = TestDb::start().await;
    let inbox = FederationInbox::new(db.pool.clone());
    let past = OffsetDateTime::now_utc() - Duration::from_secs(10);
    let future = OffsetDateTime::now_utc() + Duration::from_secs(300);

    assert!(inbox.claim_nonce("key-1", "old", past).await.unwrap());
    // The next claim removes the expired row; the nonce could be used again (its signature is long expired).
    assert!(inbox.claim_nonce("key-1", "new", future).await.unwrap());
    let (rows,): (i64,) = sqlx::query_as("SELECT count(*) FROM federation_nonces")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);
    assert!(inbox.claim_nonce("key-1", "old", future).await.unwrap());
}

#[tokio::test]
async fn an_activity_is_stored_once_with_its_raw_body() {
    let db = TestDb::start().await;
    let inbox = FederationInbox::new(db.pool.clone());

    assert!(inbox.store(&activity("1", b"{ \"a\" : 1 }")).await.unwrap());
    assert!(!inbox.store(&activity("1", b"{\"other\":2}")).await.unwrap());
    assert!(inbox.store(&activity("2", b"{}")).await.unwrap());

    let stored = inbox.list(10).await.unwrap();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].activity_id, "https://acme.example/activities/1");
    assert_eq!(stored[0].body, b"{ \"a\" : 1 }");
    assert_eq!(stored[0].actor, "https://acme.example/actor");
    assert_eq!(inbox.list(1).await.unwrap().len(), 1);
}
