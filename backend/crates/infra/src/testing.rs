//! Test infrastructure (E01-09): a disposable PostgreSQL started with Testcontainers.
//!
//! Requires a running Docker daemon; no other manual setup. Enable with the `test-support` feature.

use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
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
