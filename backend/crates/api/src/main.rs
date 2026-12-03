use std::process::ExitCode;

use fedifinance_api::{openapi, server, telemetry};
use fedifinance_common::Config;

const USAGE: &str = "\
Usage: fedifinance-api [COMMAND]

Commands:
  serve      Run the API server (default)
  migrate    Apply pending database migrations and exit
  openapi    Print the OpenAPI specification as JSON
  version    Print the version

Configuration is read from FEDIFINANCE_* environment variables (see docs/backend.md).";

#[tokio::main]
async fn main() -> ExitCode {
    let command = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "serve".to_owned());
    match command.as_str() {
        "serve" | "migrate" => run(&command).await,
        "openapi" => {
            print!("{}", openapi::spec_json());
            ExitCode::SUCCESS
        }
        "version" | "--version" | "-V" => {
            println!("{}", fedifinance_api::banner());
            ExitCode::SUCCESS
        }
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown command `{other}`\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

async fn run(command: &str) -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = telemetry::init(&config.log) {
        eprintln!("{error}");
        return ExitCode::from(2);
    }
    let result = if command == "migrate" {
        server::migrate(&config).await
    } else {
        server::serve(config).await
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "{command} failed");
            ExitCode::FAILURE
        }
    }
}
