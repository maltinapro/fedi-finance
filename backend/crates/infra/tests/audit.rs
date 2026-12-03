use fedifinance_domain::audit::{ChainError, NewAuditEntry};
use fedifinance_infra::{InfraError, audit::AuditLog, testing::TestDb};
use serde_json::json;

fn entry(n: i64) -> NewAuditEntry {
    NewAuditEntry::new("user-1", "invoice.released")
        .entity("invoice", format!("inv-{n}"))
        .payload(json!({"net": n * 100, "tax": {"rate": 0.19, "code": "S"}, "note": null}))
}

async fn log_with(db: &TestDb, count: i64) -> AuditLog {
    let log = AuditLog::new(db.pool.clone());
    for n in 1..=count {
        log.append(entry(n)).await.unwrap();
    }
    log
}

/// Runs `sql` with triggers disabled (superuser only), simulating someone tampering with the table directly.
async fn tamper(db: &TestDb, sql: &'static str) {
    let mut conn = db.pool.acquire().await.unwrap();
    sqlx::query("SET session_replication_role = replica")
        .execute(&mut *conn)
        .await
        .unwrap();
    sqlx::query(sql).execute(&mut *conn).await.unwrap();
}

#[tokio::test]
async fn appended_records_form_a_verifiable_chain() {
    let db = TestDb::start().await;
    let log = AuditLog::new(db.pool.clone());
    assert_eq!(log.verify().await.unwrap(), 0);

    let first = log.append(entry(1)).await.unwrap();
    let second = log.append(entry(2)).await.unwrap();
    assert_eq!((first.seq, second.seq), (1, 2));
    assert_eq!(second.prev_hash, first.hash);

    assert_eq!(log.verify().await.unwrap(), 2);
    // Records survive the database round trip bit by bit (hash inputs are reproducible).
    assert_eq!(log.read_after(0, 10).await.unwrap(), vec![first, second]);
}

#[tokio::test]
async fn concurrent_appends_do_not_fork_the_chain() {
    let db = TestDb::start().await;
    let log = AuditLog::new(db.pool.clone());
    let tasks: Vec<_> = (1..=12)
        .map(|n| {
            let log = log.clone();
            tokio::spawn(async move { log.append(entry(n)).await.unwrap() })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(log.verify().await.unwrap(), 12);
}

#[tokio::test]
async fn append_in_is_rolled_back_with_the_caller_transaction() {
    let db = TestDb::start().await;
    let log = log_with(&db, 1).await;

    let mut tx = db.pool.begin().await.unwrap();
    AuditLog::append_in(&mut tx, entry(2)).await.unwrap();
    tx.rollback().await.unwrap();

    assert_eq!(log.verify().await.unwrap(), 1);
    assert_eq!(log.append(entry(3)).await.unwrap().seq, 2);
}

#[tokio::test]
async fn invalid_entries_are_rejected() {
    let db = TestDb::start().await;
    let log = AuditLog::new(db.pool.clone());
    let result = log.append(NewAuditEntry::new("", "x")).await;
    assert!(matches!(result, Err(InfraError::InvalidAuditEntry(_))));
}

#[tokio::test]
async fn table_rejects_update_delete_and_truncate() {
    let db = TestDb::start().await;
    log_with(&db, 2).await;
    for sql in [
        "UPDATE audit_log SET actor = 'mallory'",
        "DELETE FROM audit_log",
        "TRUNCATE audit_log",
    ] {
        let error = sqlx::query(sql).execute(&db.pool).await.unwrap_err();
        assert!(error.to_string().contains("append-only"), "{sql}: {error}");
    }
}

#[tokio::test]
async fn manipulated_record_is_detected() {
    let db = TestDb::start().await;
    let log = log_with(&db, 3).await;
    tamper(
        &db,
        "UPDATE audit_log SET payload = '{\"net\": 1}' WHERE seq = 2",
    )
    .await;
    assert!(matches!(
        log.verify().await,
        Err(InfraError::AuditChain(ChainError::HashMismatch { seq: 2 }))
    ));
}

#[tokio::test]
async fn deleted_record_is_detected() {
    let db = TestDb::start().await;
    let log = log_with(&db, 3).await;
    tamper(&db, "DELETE FROM audit_log WHERE seq = 2").await;
    assert!(matches!(
        log.verify().await,
        Err(InfraError::AuditChain(ChainError::SequenceGap {
            expected: 2,
            found: 3
        }))
    ));
}
