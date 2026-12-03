//! Connection pool and schema migrations (E01-04).

use std::{collections::HashSet, time::Duration};

use fedifinance_common::config::DatabaseConfig;
use sqlx::{
    PgPool,
    migrate::Migrator,
    postgres::{PgConnectOptions, PgPoolOptions},
};

use crate::InfraError;

/// All migrations of this crate, embedded at compile time (`migrations/`).
pub static MIGRATOR: Migrator = sqlx::migrate!();

/// Creates the connection pool. Connections are established lazily, so this does not require a reachable database.
pub fn pool(config: &DatabaseConfig) -> Result<PgPool, InfraError> {
    let options: PgConnectOptions = config.url.expose().parse()?;
    Ok(PgPoolOptions::new()
        .max_connections(config.max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect_lazy_with(options))
}

/// Applies all pending migrations. Safe to run repeatedly and concurrently (sqlx locks the schema history).
pub async fn migrate(pool: &PgPool) -> Result<(), InfraError> {
    MIGRATOR.run(pool).await?;
    Ok(())
}

/// Checks that the database is reachable.
pub async fn ping(pool: &PgPool) -> Result<(), InfraError> {
    sqlx::query("SELECT 1").execute(pool).await?;
    Ok(())
}

/// Whether every migration known to this build has been applied (readiness during rollouts).
pub async fn migrations_applied(pool: &PgPool) -> Result<bool, InfraError> {
    let mut expected = MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .map(|m| m.version);
    let table_exists: bool =
        sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
            .fetch_one(pool)
            .await?;
    if !table_exists {
        return Ok(expected.next().is_none());
    }
    let applied: HashSet<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect();
    Ok(expected.all(|version| applied.contains(&version)))
}
