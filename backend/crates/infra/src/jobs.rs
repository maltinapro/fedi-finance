//! PostgreSQL-backed background job queue (E01-08).
//!
//! * Jobs are claimed with `FOR UPDATE SKIP LOCKED`, so any number of workers can run in parallel.
//! * Failed jobs are retried with exponential backoff until `max_attempts` is reached.
//! * Jobs whose worker disappeared (crash) are re-queued after a visibility timeout (at-least-once delivery:
//!   handlers must be idempotent).
//! * An optional idempotency key makes [`JobQueue::enqueue`] a no-op for duplicates.
//! * A job that used all its attempts stays `failed` (the dead letters): [`JobQueue::list`] and [`JobQueue::counts`]
//!   show them, [`JobQueue::requeue`] gives one another round.

use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc, time::Duration};

use serde_json::Value;
use sqlx::{PgPool, Row, postgres::PgRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{InfraError, audit::AuditLog};

/// Kind of the built-in example job, see [`register_builtin`].
pub const AUDIT_VERIFY_KIND: &str = "audit.verify_chain";

const DEFAULT_MAX_ATTEMPTS: i32 = 5;

/// The columns of [`Job`], for `SELECT` and `RETURNING`.
macro_rules! job_columns {
    () => {
        "id, kind, payload, state, attempts, max_attempts, run_at, last_error, created_at, finished_at"
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    Succeeded,
    Failed,
}

impl JobState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }

    fn parse(value: &str) -> Result<Self, InfraError> {
        match value {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            other => Err(InfraError::Corrupt(format!("unknown job state `{other}`"))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: Uuid,
    pub kind: String,
    pub payload: Value,
    pub state: JobState,
    /// Number of times the job has been started (including the current run).
    pub attempts: i32,
    pub max_attempts: i32,
    pub run_at: OffsetDateTime,
    pub last_error: Option<String>,
    pub created_at: OffsetDateTime,
    /// When the job succeeded or ran out of attempts.
    pub finished_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct NewJob {
    pub kind: String,
    pub payload: Value,
    /// Enqueueing the same key again returns the existing job instead of creating a new one.
    pub idempotency_key: Option<String>,
    pub max_attempts: i32,
    /// Earliest start time; `None` means immediately.
    pub run_at: Option<OffsetDateTime>,
    /// Backoff of this job; `None` means the policy of the queue.
    pub backoff: Option<RetryPolicy>,
}

impl NewJob {
    pub fn new(kind: impl Into<String>, payload: Value) -> Self {
        Self {
            kind: kind.into(),
            payload,
            idempotency_key: None,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            run_at: None,
            backoff: None,
        }
    }

    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }

    pub fn max_attempts(mut self, max_attempts: i32) -> Self {
        self.max_attempts = max_attempts;
        self
    }

    pub fn run_at(mut self, run_at: OffsetDateTime) -> Self {
        self.run_at = Some(run_at);
        self
    }

    /// Retries this job with `backoff` instead of the policy of the queue.
    pub fn backoff(mut self, backoff: RetryPolicy) -> Self {
        self.backoff = Some(backoff);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enqueued {
    pub id: Uuid,
    /// `false` if a job with the same idempotency key already existed.
    pub created: bool,
}

/// Delay before attempt `n + 1`: `base * 2^(n - 1)`, capped at `max`.
#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    pub base: Duration,
    pub max: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            base: Duration::from_secs(5),
            max: Duration::from_secs(3600),
        }
    }
}

#[derive(Debug, Clone)]
pub struct JobQueue {
    pool: PgPool,
    retry: RetryPolicy,
}

impl JobQueue {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            retry: RetryPolicy::default(),
        }
    }

    pub fn with_retry_policy(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    pub async fn enqueue(&self, job: NewJob) -> Result<Enqueued, InfraError> {
        if job.max_attempts < 1 {
            return Err(InfraError::Corrupt(
                "max_attempts must be at least 1".into(),
            ));
        }
        let inserted: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO jobs (kind, payload, idempotency_key, max_attempts, run_at, backoff_base_secs, backoff_max_secs) \
             VALUES ($1, $2, $3, $4, COALESCE($5, now()), $6, $7) \
             ON CONFLICT (idempotency_key) WHERE idempotency_key IS NOT NULL DO NOTHING \
             RETURNING id",
        )
        .bind(&job.kind)
        .bind(&job.payload)
        .bind(&job.idempotency_key)
        .bind(job.max_attempts)
        .bind(job.run_at)
        .bind(job.backoff.map(|backoff| backoff.base.as_secs_f64()))
        .bind(job.backoff.map(|backoff| backoff.max.as_secs_f64()))
        .fetch_optional(&self.pool)
        .await?;
        if let Some(id) = inserted {
            return Ok(Enqueued { id, created: true });
        }
        let id: Uuid = sqlx::query_scalar("SELECT id FROM jobs WHERE idempotency_key = $1")
            .bind(&job.idempotency_key)
            .fetch_one(&self.pool)
            .await?;
        Ok(Enqueued { id, created: false })
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<Job>, InfraError> {
        let row = sqlx::query(concat!(
            "SELECT ",
            job_columns!(),
            " FROM jobs WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(job_from_row).transpose()
    }

    /// Claims the next due job of one of the given kinds and marks it as running.
    pub async fn claim_next(&self, kinds: &[String]) -> Result<Option<Job>, InfraError> {
        let row = sqlx::query(concat!(
            "UPDATE jobs SET state = 'running', attempts = attempts + 1, locked_at = now(), updated_at = now() \
             WHERE id = ( \
                 SELECT id FROM jobs WHERE state = 'queued' AND run_at <= now() AND kind = ANY($1) \
                 ORDER BY run_at, created_at FOR UPDATE SKIP LOCKED LIMIT 1) \
             RETURNING ",
            job_columns!()
        ))
        .bind(kinds)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(job_from_row).transpose()
    }

    pub async fn complete(&self, id: Uuid) -> Result<(), InfraError> {
        sqlx::query(
            "UPDATE jobs SET state = 'succeeded', locked_at = NULL, finished_at = now(), last_error = NULL, \
             updated_at = now() WHERE id = $1 AND state = 'running'",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Records a failed attempt: the job is retried with backoff or, if all attempts are used, marked `failed`.
    pub async fn fail(&self, id: Uuid, error: &str) -> Result<(), InfraError> {
        sqlx::query(
            "UPDATE jobs SET \
                 state = CASE WHEN attempts >= max_attempts THEN 'failed' ELSE 'queued' END, \
                 run_at = CASE WHEN attempts >= max_attempts THEN run_at \
                     ELSE now() + make_interval(secs => LEAST( \
                         COALESCE(backoff_base_secs, $3) * power(2, attempts - 1), COALESCE(backoff_max_secs, $4))) END, \
                 finished_at = CASE WHEN attempts >= max_attempts THEN now() END, \
                 locked_at = NULL, last_error = $2, updated_at = now() \
             WHERE id = $1 AND state = 'running'",
        )
        .bind(id)
        .bind(error)
        .bind(self.retry.base.as_secs_f64())
        .bind(self.retry.max.as_secs_f64())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// One page of the jobs of `kind` (optionally only those in `state`), the newest first, and the number of all
    /// jobs that match.
    pub async fn list(
        &self,
        kind: &str,
        state: Option<JobState>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Job>, i64), InfraError> {
        let state = state.map(JobState::as_str);
        let total: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM jobs WHERE kind = $1 AND ($2::text IS NULL OR state = $2)",
        )
        .bind(kind)
        .bind(state)
        .fetch_one(&self.pool)
        .await?;
        let rows = sqlx::query(concat!(
            "SELECT ",
            job_columns!(),
            " FROM jobs WHERE kind = $1 AND ($2::text IS NULL OR state = $2) \
             ORDER BY created_at DESC, id LIMIT $3 OFFSET $4"
        ))
        .bind(kind)
        .bind(state)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        let jobs = rows.iter().map(job_from_row).collect::<Result<_, _>>()?;
        Ok((jobs, total))
    }

    /// The number of jobs of `kind` per state.
    pub async fn counts(&self, kind: &str) -> Result<JobCounts, InfraError> {
        let rows =
            sqlx::query("SELECT state, count(*) AS jobs FROM jobs WHERE kind = $1 GROUP BY state")
                .bind(kind)
                .fetch_all(&self.pool)
                .await?;
        let mut counts = JobCounts::default();
        for row in rows {
            let jobs: i64 = row.try_get("jobs")?;
            match JobState::parse(&row.try_get::<String, _>("state")?)? {
                JobState::Queued => counts.queued = jobs,
                JobState::Running => counts.running = jobs,
                JobState::Succeeded => counts.succeeded = jobs,
                JobState::Failed => counts.failed = jobs,
            }
        }
        Ok(counts)
    }

    /// Gives a `failed` job (a dead letter) another round: it is queued again, due now, with all its attempts.
    /// Returns `false` if there is no such job in the state `failed`.
    pub async fn requeue(&self, id: Uuid) -> Result<bool, InfraError> {
        let result = sqlx::query(
            "UPDATE jobs SET state = 'queued', attempts = 0, run_at = now(), locked_at = NULL, finished_at = NULL, \
             updated_at = now() WHERE id = $1 AND state = 'failed'",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Re-queues (or fails, if out of attempts) jobs that have been running for longer than `visibility_timeout`,
    /// e.g. because the worker crashed. Returns the number of affected jobs.
    pub async fn reclaim_stale(&self, visibility_timeout: Duration) -> Result<u64, InfraError> {
        let result = sqlx::query(
            "UPDATE jobs SET \
                 state = CASE WHEN attempts >= max_attempts THEN 'failed' ELSE 'queued' END, \
                 finished_at = CASE WHEN attempts >= max_attempts THEN now() END, \
                 locked_at = NULL, last_error = 'worker lost: visibility timeout exceeded', updated_at = now() \
             WHERE state = 'running' AND locked_at < now() - make_interval(secs => $1)",
        )
        .bind(visibility_timeout.as_secs_f64())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }
}

/// The number of jobs of a kind per state, see [`JobQueue::counts`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JobCounts {
    pub queued: i64,
    pub running: i64,
    pub succeeded: i64,
    /// The dead letters: jobs that used all their attempts.
    pub failed: i64,
}

fn job_from_row(row: &PgRow) -> Result<Job, InfraError> {
    Ok(Job {
        id: row.try_get("id")?,
        kind: row.try_get("kind")?,
        payload: row.try_get("payload")?,
        state: JobState::parse(&row.try_get::<String, _>("state")?)?,
        attempts: row.try_get("attempts")?,
        max_attempts: row.try_get("max_attempts")?,
        run_at: row.try_get("run_at")?,
        last_error: row.try_get("last_error")?,
        created_at: row.try_get("created_at")?,
        finished_at: row.try_get("finished_at")?,
    })
}

/// Error returned by a job handler; the message is stored in `jobs.last_error`.
#[derive(Debug)]
pub struct JobError(pub String);

impl<E: std::error::Error> From<E> for JobError {
    fn from(error: E) -> Self {
        Self(error.to_string())
    }
}

type JobFuture = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>>;
type Handler = Arc<dyn Fn(Job) -> JobFuture + Send + Sync>;

/// Executes queued jobs with the registered handlers.
pub struct Worker {
    queue: JobQueue,
    handlers: HashMap<String, Handler>,
    poll_interval: Duration,
    visibility_timeout: Duration,
}

impl Worker {
    pub fn new(queue: JobQueue, poll_interval: Duration) -> Self {
        Self {
            queue,
            handlers: HashMap::new(),
            poll_interval,
            visibility_timeout: Duration::from_secs(15 * 60),
        }
    }

    /// Jobs running longer than this are assumed lost and re-queued; must exceed the longest handler runtime.
    pub fn visibility_timeout(mut self, timeout: Duration) -> Self {
        self.visibility_timeout = timeout;
        self
    }

    /// Registers the handler for jobs of `kind`. Handlers may run more than once for the same job and must be idempotent.
    pub fn register<F, Fut>(mut self, kind: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Job) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), JobError>> + Send + 'static,
    {
        self.handlers
            .insert(kind.into(), Arc::new(move |job| Box::pin(handler(job))));
        self
    }

    /// Runs at most one due job. Returns `true` if a job was executed.
    pub async fn run_once(&self) -> Result<bool, InfraError> {
        let kinds: Vec<String> = self.handlers.keys().cloned().collect();
        let Some(job) = self.queue.claim_next(&kinds).await? else {
            return Ok(false);
        };
        let (id, kind, attempt) = (job.id, job.kind.clone(), job.attempts);
        let handler = self.handlers[&kind].clone();
        // A separate task isolates panics in handlers.
        let outcome = match tokio::spawn(handler(job)).await {
            Ok(result) => result,
            Err(join_error) => Err(JobError(format!("handler aborted: {join_error}"))),
        };
        match outcome {
            Ok(()) => {
                tracing::info!(job_id = %id, kind, attempt, "job succeeded");
                self.queue.complete(id).await?;
            }
            Err(JobError(message)) => {
                tracing::warn!(job_id = %id, kind, attempt, error = %message, "job failed");
                self.queue.fail(id, &message).await?;
            }
        }
        Ok(true)
    }

    /// Polls for jobs until `shutdown` completes; a running job is finished first.
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        tokio::pin!(shutdown);
        loop {
            let busy = match self.tick().await {
                Ok(busy) => busy,
                Err(error) => {
                    tracing::error!(%error, "job worker error");
                    false
                }
            };
            if busy {
                // Stop between jobs when shutting down, even with a backlog.
                tokio::select! {
                    biased;
                    () = &mut shutdown => break,
                    () = std::future::ready(()) => continue,
                }
            }
            tokio::select! {
                () = &mut shutdown => break,
                () = tokio::time::sleep(self.poll_interval) => {}
            }
        }
        tracing::info!("job worker stopped");
    }

    async fn tick(&self) -> Result<bool, InfraError> {
        let reclaimed = self.queue.reclaim_stale(self.visibility_timeout).await?;
        if reclaimed > 0 {
            tracing::warn!(reclaimed, "re-queued jobs of lost workers");
        }
        self.run_once().await
    }
}

/// Registers the built-in jobs: `audit.verify_chain` verifies the audit log hash chain and fails if it is broken.
pub fn register_builtin(worker: Worker, pool: PgPool) -> Worker {
    worker.register(AUDIT_VERIFY_KIND, move |_job| {
        let audit = AuditLog::new(pool.clone());
        async move {
            let verified = audit.verify().await?;
            tracing::info!(verified, "audit log verified");
            Ok(())
        }
    })
}
