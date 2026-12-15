use std::time::Duration;

use fedifinance_infra::{
    federation_keys::{FederationKeys, NewKey},
    testing::TestDb,
};

const HOUR: Duration = Duration::from_secs(3600);

fn key(byte: u8) -> NewKey {
    NewKey {
        public_key: vec![byte; 32],
        sealed_private_key: vec![byte; 60],
    }
}

#[tokio::test]
async fn the_first_key_is_created_once() {
    let db = TestDb::start().await;
    let keys = FederationKeys::new(db.pool.clone());
    assert!(keys.active().await.unwrap().is_none());

    let first = keys.create_if_absent(&key(1)).await.unwrap();
    assert!(first.is_active());
    assert_eq!(first.public_key, vec![1; 32]);
    // A second start (or a second replica) keeps the existing key.
    let again = keys.create_if_absent(&key(2)).await.unwrap();
    assert_eq!(again, first);
    assert_eq!(keys.history().await.unwrap().len(), 1);
}

#[tokio::test]
async fn concurrent_creation_leaves_exactly_one_key() {
    let db = TestDb::start().await;
    let keys = FederationKeys::new(db.pool.clone());
    let results = futures_join((1..=5).map(|n| {
        let keys = keys.clone();
        tokio::spawn(async move { keys.create_if_absent(&key(n)).await.unwrap() })
    }))
    .await;
    assert!(results.windows(2).all(|pair| pair[0].id == pair[1].id));
    assert_eq!(keys.history().await.unwrap().len(), 1);
}

async fn futures_join<T>(handles: impl Iterator<Item = tokio::task::JoinHandle<T>>) -> Vec<T> {
    let mut results = Vec::new();
    for handle in handles.collect::<Vec<_>>() {
        results.push(handle.await.unwrap());
    }
    results
}

#[tokio::test]
async fn rotation_retires_the_old_key_and_removes_its_private_key() {
    let db = TestDb::start().await;
    let keys = FederationKeys::new(db.pool.clone());
    let first = keys.create_if_absent(&key(1)).await.unwrap();

    let rotation = keys.rotate(&key(2), HOUR).await.unwrap();
    let retired = rotation.retired.unwrap();
    assert_eq!(retired.id, first.id);
    assert!(!retired.is_active());
    assert_eq!(
        retired.sealed_private_key, None,
        "the old private key is gone"
    );
    assert!(retired.publish_until.unwrap() > retired.retired_at.unwrap());
    assert!(rotation.active.id > first.id);
    assert_eq!(rotation.active.public_key, vec![2; 32]);

    let active = keys.active().await.unwrap().unwrap();
    assert_eq!(active, rotation.active);
    assert_eq!(active.sealed_private_key, Some(vec![2; 60]));
    // The actor shows the active key first, then the retired one.
    let ids: Vec<i64> = keys
        .published()
        .await
        .unwrap()
        .iter()
        .map(|k| k.id)
        .collect();
    assert_eq!(ids, [rotation.active.id, first.id]);
}

#[tokio::test]
async fn a_retired_key_is_published_only_for_the_grace_period() {
    let db = TestDb::start().await;
    let keys = FederationKeys::new(db.pool.clone());
    let first = keys.create_if_absent(&key(1)).await.unwrap();

    // Grace period 0: gone from the actor at once (compromised key).
    let second = keys.rotate(&key(2), Duration::ZERO).await.unwrap().active;
    assert_eq!(
        keys.published()
            .await
            .unwrap()
            .iter()
            .map(|k| k.id)
            .collect::<Vec<_>>(),
        [second.id]
    );
    // A short grace period expires.
    let third = keys
        .rotate(&key(3), Duration::from_millis(300))
        .await
        .unwrap()
        .active;
    assert_eq!(keys.published().await.unwrap().len(), 2);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        keys.published()
            .await
            .unwrap()
            .iter()
            .map(|k| k.id)
            .collect::<Vec<_>>(),
        [third.id]
    );
    // The history keeps every key, the newest first.
    let history: Vec<i64> = keys.history().await.unwrap().iter().map(|k| k.id).collect();
    assert_eq!(history, [third.id, second.id, first.id]);
}

#[tokio::test]
async fn rotation_without_a_key_creates_the_first_one() {
    let db = TestDb::start().await;
    let keys = FederationKeys::new(db.pool.clone());
    let rotation = keys.rotate(&key(1), HOUR).await.unwrap();
    assert!(rotation.retired.is_none());
    assert_eq!(keys.active().await.unwrap().unwrap(), rotation.active);
}

#[tokio::test]
async fn the_database_allows_only_one_active_key() {
    let db = TestDb::start().await;
    let keys = FederationKeys::new(db.pool.clone());
    keys.create_if_absent(&key(1)).await.unwrap();
    let second = sqlx_insert(&db, 2).await;
    assert!(second.is_err(), "a second active key must be rejected");
}

async fn sqlx_insert(db: &TestDb, byte: u8) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO federation_keys (public_key, sealed_private_key) VALUES ($1, $2)")
        .bind(vec![byte; 32])
        .bind(vec![byte; 60])
        .execute(&db.pool)
        .await
        .map(|_| ())
}
