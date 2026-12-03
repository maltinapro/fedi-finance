use fedifinance_infra::{db, testing::TestDb};

#[tokio::test]
async fn migrations_are_idempotent() {
    let test_db = TestDb::start_empty().await;
    db::migrate(&test_db.pool).await.unwrap();
    db::migrate(&test_db.pool).await.unwrap();
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&test_db.pool)
        .await
        .unwrap();
    assert_eq!(applied as usize, db::MIGRATOR.iter().count());
}

#[tokio::test]
async fn migrations_applied_reflects_the_schema_state() {
    let test_db = TestDb::start_empty().await;
    db::ping(&test_db.pool).await.unwrap();
    assert!(!db::migrations_applied(&test_db.pool).await.unwrap());
    db::migrate(&test_db.pool).await.unwrap();
    assert!(db::migrations_applied(&test_db.pool).await.unwrap());
}
