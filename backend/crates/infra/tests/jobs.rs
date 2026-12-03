use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use fedifinance_domain::audit::NewAuditEntry;
use fedifinance_infra::{
    audit::AuditLog,
    jobs::{
        AUDIT_VERIFY_KIND, JobError, JobQueue, JobState, NewJob, RetryPolicy, Worker,
        register_builtin,
    },
    testing::TestDb,
};
use serde_json::json;

const KIND: &str = "test.job";

fn instant_retries(db: &TestDb) -> JobQueue {
    JobQueue::new(db.pool.clone()).with_retry_policy(RetryPolicy {
        base: Duration::ZERO,
        max: Duration::ZERO,
    })
}

fn worker(queue: &JobQueue) -> Worker {
    Worker::new(queue.clone(), Duration::from_millis(50))
}

#[tokio::test]
async fn job_runs_once_and_succeeds() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    let seen = Arc::new(AtomicU32::new(0));
    let counter = seen.clone();
    let worker = worker(&queue).register(KIND, move |job| {
        let counter = counter.clone();
        async move {
            assert_eq!(job.payload, json!({"n": 7}));
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });

    let enqueued = queue
        .enqueue(NewJob::new(KIND, json!({"n": 7})))
        .await
        .unwrap();
    assert!(worker.run_once().await.unwrap());
    assert!(!worker.run_once().await.unwrap(), "no further jobs");

    assert_eq!(seen.load(Ordering::SeqCst), 1);
    let job = queue.get(enqueued.id).await.unwrap().unwrap();
    assert_eq!((job.state, job.attempts), (JobState::Succeeded, 1));
}

#[tokio::test]
async fn enqueue_with_the_same_idempotency_key_creates_one_job() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    let first = queue
        .enqueue(NewJob::new(KIND, json!({})).idempotency_key("invoice-1"))
        .await
        .unwrap();
    let second = queue
        .enqueue(NewJob::new(KIND, json!({})).idempotency_key("invoice-1"))
        .await
        .unwrap();
    let other = queue
        .enqueue(NewJob::new(KIND, json!({})).idempotency_key("invoice-2"))
        .await
        .unwrap();
    assert!(first.created && !second.created && other.created);
    assert_eq!(first.id, second.id);
    assert_ne!(first.id, other.id);
}

#[tokio::test]
async fn failing_job_is_retried_and_finally_marked_failed() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    let attempts = Arc::new(AtomicU32::new(0));
    let counter = attempts.clone();
    let worker = worker(&queue).register(KIND, move |_job| {
        let counter = counter.clone();
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Err(JobError("boom".into()))
        }
    });

    let id = queue
        .enqueue(NewJob::new(KIND, json!({})).max_attempts(3))
        .await
        .unwrap()
        .id;
    while worker.run_once().await.unwrap() {}

    assert_eq!(attempts.load(Ordering::SeqCst), 3);
    let job = queue.get(id).await.unwrap().unwrap();
    assert_eq!((job.state, job.attempts), (JobState::Failed, 3));
    assert_eq!(job.last_error.as_deref(), Some("boom"));
}

#[tokio::test]
async fn retry_waits_for_the_backoff() {
    let db = TestDb::start().await;
    let queue = JobQueue::new(db.pool.clone()).with_retry_policy(RetryPolicy {
        base: Duration::from_secs(3600),
        max: Duration::from_secs(3600),
    });
    let worker = worker(&queue).register(KIND, |_job| async { Err(JobError("boom".into())) });
    let id = queue
        .enqueue(NewJob::new(KIND, json!({})))
        .await
        .unwrap()
        .id;

    assert!(worker.run_once().await.unwrap());
    assert!(
        !worker.run_once().await.unwrap(),
        "not due before the backoff elapsed"
    );
    assert_eq!(
        queue.get(id).await.unwrap().unwrap().state,
        JobState::Queued
    );
}

#[tokio::test]
async fn panicking_handler_counts_as_failure() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    let worker = worker(&queue).register(KIND, |_job| async { panic!("oops") });
    let id = queue
        .enqueue(NewJob::new(KIND, json!({})).max_attempts(1))
        .await
        .unwrap()
        .id;
    assert!(worker.run_once().await.unwrap());
    let job = queue.get(id).await.unwrap().unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert!(job.last_error.unwrap().contains("aborted"));
}

#[tokio::test]
async fn only_registered_and_due_jobs_are_claimed() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    let worker = worker(&queue).register(KIND, |_job| async { Ok(()) });
    let unknown = queue
        .enqueue(NewJob::new("other.kind", json!({})))
        .await
        .unwrap()
        .id;
    let later = queue
        .enqueue(NewJob::new(KIND, json!({})).run_at(one_hour_from_now()))
        .await
        .unwrap()
        .id;

    assert!(!worker.run_once().await.unwrap());
    for id in [unknown, later] {
        assert_eq!(
            queue.get(id).await.unwrap().unwrap().state,
            JobState::Queued
        );
    }
}

fn one_hour_from_now() -> time::OffsetDateTime {
    time::OffsetDateTime::now_utc() + time::Duration::hours(1)
}

#[tokio::test]
async fn concurrent_claims_never_hand_out_a_job_twice() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    for n in 0..20 {
        queue
            .enqueue(NewJob::new(KIND, json!({"n": n})))
            .await
            .unwrap();
    }
    let claims: Vec<_> = (0..20)
        .map(|_| {
            let queue = queue.clone();
            tokio::spawn(async move { queue.claim_next(&[KIND.to_owned()]).await.unwrap() })
        })
        .collect();
    let mut ids = Vec::new();
    for claim in claims {
        ids.push(claim.await.unwrap().expect("a job for every claimer").id);
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 20);
}

#[tokio::test]
async fn jobs_of_lost_workers_are_requeued() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    let id = queue
        .enqueue(NewJob::new(KIND, json!({})).max_attempts(1))
        .await
        .unwrap()
        .id;
    queue.claim_next(&[KIND.to_owned()]).await.unwrap().unwrap();

    assert_eq!(
        queue.reclaim_stale(Duration::from_secs(60)).await.unwrap(),
        0
    );
    sqlx::query("UPDATE jobs SET locked_at = now() - interval '1 hour'")
        .execute(&db.pool)
        .await
        .unwrap();
    assert_eq!(
        queue.reclaim_stale(Duration::from_secs(60)).await.unwrap(),
        1
    );
    // The only attempt was used up, so the job ends as failed instead of looping forever.
    assert_eq!(
        queue.get(id).await.unwrap().unwrap().state,
        JobState::Failed
    );
}

#[tokio::test]
async fn run_stops_on_shutdown() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    let worker = worker(&queue).register(KIND, |_job| async { Ok(()) });
    let id = queue
        .enqueue(NewJob::new(KIND, json!({})))
        .await
        .unwrap()
        .id;

    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let handle = tokio::spawn(worker.run(async {
        let _ = stopped.await;
    }));
    for _ in 0..100 {
        if queue.get(id).await.unwrap().unwrap().state == JobState::Succeeded {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        queue.get(id).await.unwrap().unwrap().state,
        JobState::Succeeded
    );
    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("worker stops")
        .unwrap();
}

#[tokio::test]
async fn audit_verification_job_succeeds_on_an_intact_log_and_fails_on_a_broken_one() {
    let db = TestDb::start().await;
    let queue = instant_retries(&db);
    let worker = register_builtin(worker(&queue), db.pool.clone());
    let log = AuditLog::new(db.pool.clone());
    log.append(NewAuditEntry::new("system", "test.one"))
        .await
        .unwrap();
    log.append(NewAuditEntry::new("system", "test.two"))
        .await
        .unwrap();

    let ok = queue
        .enqueue(NewJob::new(AUDIT_VERIFY_KIND, json!({})).max_attempts(1))
        .await
        .unwrap()
        .id;
    assert!(worker.run_once().await.unwrap());
    assert_eq!(
        queue.get(ok).await.unwrap().unwrap().state,
        JobState::Succeeded
    );

    let mut conn = db.pool.acquire().await.unwrap();
    sqlx::query("SET session_replication_role = replica")
        .execute(&mut *conn)
        .await
        .unwrap();
    sqlx::query("UPDATE audit_log SET actor = 'mallory' WHERE seq = 1")
        .execute(&mut *conn)
        .await
        .unwrap();

    let broken = queue
        .enqueue(NewJob::new(AUDIT_VERIFY_KIND, json!({})).max_attempts(1))
        .await
        .unwrap()
        .id;
    assert!(worker.run_once().await.unwrap());
    let job = queue.get(broken).await.unwrap().unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert!(job.last_error.unwrap().contains("record 1 was modified"));
}
