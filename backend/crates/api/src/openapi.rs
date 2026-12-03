//! OpenAPI specification (E01-06). Exported with `fedifinance-api openapi` into `backend/openapi.json`,
//! from which the frontend generates its TypeScript types (`npm run api:generate`).

use utoipa::OpenApi;

use crate::{error, routes};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "FediFinance API",
        description = "REST API of a FediFinance server. Errors are returned as RFC 9457 problem details.",
        license(name = "MIT")
    ),
    paths(routes::health, routes::ready, routes::version, routes::openapi_json),
    components(schemas(
        error::Problem,
        error::FieldError,
        routes::Status,
        routes::VersionInfo
    )),
    tags(
        (name = "operations", description = "Probes for the orchestrator"),
        (name = "meta", description = "Information about the API itself")
    )
)]
pub struct ApiDoc;

/// The specification as pretty-printed JSON with a trailing newline (the format of `backend/openapi.json`).
pub fn spec_json() -> String {
    let mut json = ApiDoc::openapi()
        .to_pretty_json()
        .expect("OpenAPI serialises to JSON");
    json.push('\n');
    json
}
