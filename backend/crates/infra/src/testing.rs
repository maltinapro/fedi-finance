//! Test infrastructure (E01-09, E23-05): a disposable PostgreSQL and a disposable S3 service (RustFS), both started
//! with Testcontainers.
//!
//! Requires a running Docker daemon; no other manual setup. Enable with the `test-support` feature.

use std::time::Duration;

use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{
        ContainerAsync, GenericImage, ImageExt,
        core::{ExecCommand, IntoContainerPort},
        runners::AsyncRunner,
    },
};

use crate::db;

/// A fresh PostgreSQL instance (same major version as the dev stack). It is removed when dropped.
pub struct TestDb {
    pub pool: PgPool,
    _container: ContainerAsync<Postgres>,
}

impl TestDb {
    /// Starts PostgreSQL and applies all migrations.
    pub async fn start() -> Self {
        let db = Self::start_empty().await;
        db::migrate(&db.pool).await.expect("migrations apply");
        db
    }

    /// Starts PostgreSQL without any schema.
    pub async fn start_empty() -> Self {
        let container = Postgres::default()
            .with_tag("17-alpine")
            .start()
            .await
            .expect("start the postgres container (is Docker running?)");
        let options = PgConnectOptions::new()
            .host(
                &container
                    .get_host()
                    .await
                    .expect("container host")
                    .to_string(),
            )
            .port(
                container
                    .get_host_port_ipv4(5432)
                    .await
                    .expect("container port"),
            )
            .username("postgres")
            .password("postgres")
            .database("postgres");
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .expect("connect to the test database");
        Self {
            pool,
            _container: container,
        }
    }
}

/// Repository and tag of the RustFS image used by the tests. `deploy/dev/compose.yaml` pins the same version (checked by
/// `backend/crates/infra/tests/rustfs_image.rs`); Renovate updates both in one PR (`renovate.json`, group `rustfs`).
pub const RUSTFS_IMAGE: (&str, &str) = ("rustfs/rustfs", "1.1.0");

const S3_ACCESS_KEY: &str = "fedifinance-test";
const S3_SECRET_KEY: &str = "fedifinance-test-secret";

/// A fresh RustFS instance, the same S3 software as in the dev stack and in the cluster (docs/storage.md), so the S3
/// tests exercise the real service instead of a stand-in. It is removed when dropped.
///
/// Buckets are created with `rc` inside the container (the image ships it) instead of a hand-written signed
/// `CreateBucket` request; that also covers versioning and Object Lock, which the archive bucket needs.
pub struct TestS3 {
    endpoint: String,
    container: ContainerAsync<GenericImage>,
}

impl TestS3 {
    /// Starts RustFS with the root credentials [`Self::access_key`] / [`Self::secret_key`] and waits until it is ready.
    pub async fn start() -> Self {
        let container = GenericImage::new(RUSTFS_IMAGE.0, RUSTFS_IMAGE.1)
            .with_exposed_port(9000.tcp())
            .with_env_var("RUSTFS_ACCESS_KEY", S3_ACCESS_KEY)
            .with_env_var("RUSTFS_SECRET_KEY", S3_SECRET_KEY)
            .start()
            .await
            .expect("start the RustFS container (is Docker running?)");
        let port = container
            .get_host_port_ipv4(9000)
            .await
            .expect("container port");
        let host = container.get_host().await.expect("container host");
        let s3 = Self {
            endpoint: format!("http://{host}:{port}"),
            container,
        };
        s3.wait_until_ready().await;
        s3
    }

    /// Polls `GET /health/ready` (as the healthcheck of the dev stack does) until it answers 200.
    async fn wait_until_ready(&self) {
        let mut last = String::new();
        for _ in 0..120 {
            let (code, output) = self
                .run(&[
                    "curl",
                    "-fsS",
                    "-o",
                    "/dev/null",
                    "http://127.0.0.1:9000/health/ready",
                ])
                .await;
            if code == 0 {
                return;
            }
            last = output;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        panic!("RustFS is not ready: {last}");
    }

    /// Runs a command in the container; returns the exit code and stdout plus stderr.
    async fn run(&self, command: &[&str]) -> (i64, String) {
        let mut result = self
            .container
            .exec(ExecCommand::new(command.iter().copied()))
            .await
            .expect("exec in the RustFS container");
        let stdout = result.stdout_to_vec().await.expect("exec stdout");
        let stderr = result.stderr_to_vec().await.expect("exec stderr");
        let code = result
            .exit_code()
            .await
            .expect("exec exit code")
            .unwrap_or(-1);
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&stdout),
            String::from_utf8_lossy(&stderr)
        );
        (code, output)
    }

    /// Base URL of the S3 API, reachable from the test process.
    pub fn endpoint(&self) -> String {
        self.endpoint.clone()
    }

    pub fn access_key(&self) -> &'static str {
        S3_ACCESS_KEY
    }

    pub fn secret_key(&self) -> &'static str {
        S3_SECRET_KEY
    }

    /// Creates a plain bucket (idempotent).
    pub async fn create_bucket(&self, name: &str) {
        self.bucket_create(name, "").await;
    }

    /// Creates a bucket with versioning and Object Lock enabled, like the archive bucket (docs/storage.md, E08-01).
    pub async fn create_archive_bucket(&self, name: &str) {
        self.bucket_create(name, "--with-versioning --with-lock")
            .await;
    }

    async fn bucket_create(&self, name: &str, flags: &str) {
        // the name is a positional parameter, so it is never interpreted by the shell
        let script = format!(
            "rc -q alias set t http://127.0.0.1:9000 \"$RUSTFS_ACCESS_KEY\" \"$RUSTFS_SECRET_KEY\" \
             && rc -q bucket create \"t/$1\" --ignore-existing {flags}"
        );
        let (code, output) = self.run(&["sh", "-c", &script, "sh", name]).await;
        assert_eq!(code, 0, "create bucket {name} failed: {output}");
    }
}
