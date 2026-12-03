use fedifinance_domain::audit::{AuditError, ChainError};

#[derive(Debug, thiserror::Error)]
pub enum InfraError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error(transparent)]
    InvalidAuditEntry(#[from] AuditError),
    #[error("audit log is corrupt: {0}")]
    AuditChain(#[from] ChainError),
    #[error("{0}")]
    Corrupt(String),
}
