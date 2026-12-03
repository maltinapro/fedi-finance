//! Shared building blocks without framework dependencies: typed configuration (E01-03).

pub mod config;

pub use config::{Config, ConfigError, Secret};
