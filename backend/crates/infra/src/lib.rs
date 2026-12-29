//! Infrastructure layer: PostgreSQL access, migrations, audit log persistence and the job queue (E01).

pub mod accounts;
pub mod audit;
pub mod db;
pub mod error;
pub mod fallback;
pub mod federation_blocks;
pub mod federation_documents;
pub mod federation_inbox;
pub mod federation_keys;
pub mod federation_links;
pub mod federation_profiles;
pub mod jobs;
pub mod masterdata;
pub mod notifications;
pub mod posting_rules;
pub mod postings;
pub mod vat_checks;

#[cfg(feature = "test-support")]
pub mod testing;

pub use error::InfraError;
pub use sqlx::PgPool;
