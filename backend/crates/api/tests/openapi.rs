use std::path::Path;

/// `backend/openapi.json` is the source of the frontend's generated API types; it must match the code.
/// Regenerate with `make openapi`.
#[test]
fn committed_spec_is_up_to_date() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../openapi.json");
    let committed = std::fs::read_to_string(&path).expect("backend/openapi.json exists");
    assert!(
        committed == fedifinance_api::openapi::spec_json(),
        "backend/openapi.json is outdated; run `make openapi`"
    );
}
