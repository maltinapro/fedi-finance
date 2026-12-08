//! Infrastructure layer: PostgreSQL access, migrations, audit log persistence and the job queue (E01).

pub mod audit;
pub mod db;
pub mod error;
pub mod jobs;
pub mod masterdata;

#[cfg(feature = "test-support")]
pub mod testing;

pub use error::InfraError;
pub use sqlx::PgPool;
