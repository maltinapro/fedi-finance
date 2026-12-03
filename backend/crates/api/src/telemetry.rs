//! Logging setup (E01-02): structured `tracing` output, JSON by default.

use fedifinance_common::config::{LogConfig, LogFormat};
use tracing_subscriber::{EnvFilter, fmt};

/// Installs the global subscriber. Fails if the filter directive is invalid.
pub fn init(config: &LogConfig) -> Result<(), String> {
    let filter = EnvFilter::try_new(&config.filter)
        .map_err(|error| format!("FEDIFINANCE_LOG is not a valid filter: {error}"))?;
    let builder = fmt().with_env_filter(filter).with_target(true);
    match config.format {
        LogFormat::Json => builder.json().try_init(),
        LogFormat::Text => builder.try_init(),
    }
    .map_err(|error| error.to_string())
}
