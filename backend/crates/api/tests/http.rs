use std::time::Duration;

use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode, header},
    routing::{get, post},
};
use fedifinance_api::{
    AppState, app,
    extract::{ApiJson, ApiQuery},
    middleware,
    pagination::PageParams,
};
use fedifinance_common::config::{DatabaseConfig, HttpConfig, Secret};
use fedifinance_infra::{PgPool, db, testing::TestDb};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn http_config() -> HttpConfig {
    HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: vec!["https://app.example.com".to_owned()],
        max_body_bytes: 1024,
        request_timeout: Duration::from_secs(5),
    }
}

/// A pool for a database that does not exist; connections fail immediately.
fn unreachable_db() -> PgPool {
    db::pool(&DatabaseConfig {
        url: Secret::new("postgres://nobody@127.0.0.1:1/none"),
        max_connections: 1,
        migrate_on_start: false,
    })
    .unwrap()
}

fn get_request(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).unwrap()
}

async fn body_json(response: Response<Body>) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

fn assert_problem(response: &Response<Body>, status: StatusCode) {
    assert_eq!(response.status(), status);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
}

/// Routes that only exist in tests, wrapped in the production middleware stack.
fn test_app(http: &HttpConfig) -> Router {
    #[derive(serde::Deserialize, serde::Serialize)]
    struct Item {
        name: String,
    }
    let routes = Router::new()
        .route("/panic", get(|| async { panic!("boom") }))
        .route(
            "/slow",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(5)).await;
            }),
        )
        .route(
            "/items",
            post(|ApiJson(item): ApiJson<Item>| async move { ApiJson(item) }),
        )
        .route(
            "/list",
            get(|ApiQuery(params): ApiQuery<PageParams>| async move {
                params.validate().map(|request| request.page.to_string())
            }),
        );
    middleware::apply(routes, http)
}

#[tokio::test]
async fn health_does_not_need_the_database() {
    let app = app(
        AppState {
            db: unreachable_db(),
        },
        &http_config(),
    );
    let response = app.oneshot(get_request("/health")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await, json!({"status": "ok"}));
}

#[tokio::test]
async fn ready_reports_an_unreachable_database_as_problem() {
    let app = app(
        AppState {
            db: unreachable_db(),
        },
        &http_config(),
    );
    let response = app.oneshot(get_request("/ready")).await.unwrap();
    assert_problem(&response, StatusCode::SERVICE_UNAVAILABLE);
    let body = body_json(response).await;
    assert_eq!(body["type"], "urn:fedifinance:problem:service-unavailable");
    assert_eq!(body["status"], 503);
}

#[tokio::test]
async fn ready_requires_a_reachable_and_migrated_database() {
    let test_db = TestDb::start_empty().await;
    let app = app(
        AppState {
            db: test_db.pool.clone(),
        },
        &http_config(),
    );

    let pending = app.clone().oneshot(get_request("/ready")).await.unwrap();
    assert_problem(&pending, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body_json(pending).await["detail"],
        "database migrations are pending"
    );

    db::migrate(&test_db.pool).await.unwrap();
    let ready = app.oneshot(get_request("/ready")).await.unwrap();
    assert_eq!(ready.status(), StatusCode::OK);
    assert_eq!(body_json(ready).await, json!({"status": "ready"}));
}

#[tokio::test]
async fn version_endpoint_is_versioned_under_api_v1() {
    let app = app(
        AppState {
            db: unreachable_db(),
        },
        &http_config(),
    );
    let response = app.oneshot(get_request("/api/v1/version")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["name"], "FediFinance");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn openapi_endpoint_serves_the_spec() {
    let app = app(
        AppState {
            db: unreachable_db(),
        },
        &http_config(),
    );
    let response = app
        .oneshot(get_request("/api/v1/openapi.json"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["openapi"], "3.1.0");
    assert!(body["paths"]["/health"].is_object());
    assert!(body["components"]["schemas"]["Problem"].is_object());
}

#[tokio::test]
async fn unknown_route_and_method_return_problems() {
    let app = app(
        AppState {
            db: unreachable_db(),
        },
        &http_config(),
    );
    let missing = app.clone().oneshot(get_request("/nope")).await.unwrap();
    assert_problem(&missing, StatusCode::NOT_FOUND);
    assert_eq!(
        body_json(missing).await["type"],
        "urn:fedifinance:problem:not-found"
    );

    let wrong_method = app
        .oneshot(Request::post("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_problem(&wrong_method, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn request_id_is_generated_or_preserved() {
    let app = app(
        AppState {
            db: unreachable_db(),
        },
        &http_config(),
    );
    let generated = app.clone().oneshot(get_request("/health")).await.unwrap();
    let id = generated.headers()["x-request-id"].to_str().unwrap();
    assert!(uuid_like(id), "{id}");

    let request = Request::get("/health")
        .header("x-request-id", "client-supplied-42")
        .body(Body::empty())
        .unwrap();
    let preserved = app.oneshot(request).await.unwrap();
    assert_eq!(preserved.headers()["x-request-id"], "client-supplied-42");
}

fn uuid_like(value: &str) -> bool {
    value.len() == 36 && value.matches('-').count() == 4
}

#[tokio::test]
async fn panics_become_internal_errors_without_details() {
    let response = test_app(&http_config())
        .oneshot(get_request("/panic"))
        .await
        .unwrap();
    assert_problem(&response, StatusCode::INTERNAL_SERVER_ERROR);
    let body = body_json(response).await;
    assert!(body.get("detail").is_none(), "{body}");
}

#[tokio::test]
async fn slow_requests_time_out() {
    let mut http = http_config();
    http.request_timeout = Duration::from_millis(50);
    let response = test_app(&http).oneshot(get_request("/slow")).await.unwrap();
    assert_problem(&response, StatusCode::REQUEST_TIMEOUT);
}

fn json_request(body: impl Into<Body>, content_type: &str) -> Request<Body> {
    Request::post("/items")
        .header(header::CONTENT_TYPE, content_type)
        .body(body.into())
        .unwrap()
}

#[tokio::test]
async fn json_bodies_are_validated_and_limited() {
    let app = test_app(&http_config());

    let ok = app
        .clone()
        .oneshot(json_request(r#"{"name":"x"}"#, "application/json"))
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);

    let malformed = app
        .clone()
        .oneshot(json_request("{", "application/json"))
        .await
        .unwrap();
    assert_problem(&malformed, StatusCode::BAD_REQUEST);

    let wrong_shape = app
        .clone()
        .oneshot(json_request(r#"{"other":1}"#, "application/json"))
        .await
        .unwrap();
    assert_problem(&wrong_shape, StatusCode::UNPROCESSABLE_ENTITY);

    let wrong_type = app
        .clone()
        .oneshot(json_request(r#"{"name":"x"}"#, "text/plain"))
        .await
        .unwrap();
    assert_problem(&wrong_type, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    let too_large = app
        .oneshot(json_request(
            format!(r#"{{"name":"{}"}}"#, "x".repeat(2048)),
            "application/json",
        ))
        .await
        .unwrap();
    assert_problem(&too_large, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn pagination_parameters_are_validated() {
    let app = test_app(&http_config());

    let ok = app
        .clone()
        .oneshot(get_request("/list?page=2&per_page=10"))
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);

    let out_of_range = app
        .clone()
        .oneshot(get_request("/list?page=0&per_page=500"))
        .await
        .unwrap();
    assert_problem(&out_of_range, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body_json(out_of_range).await["errors"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let not_a_number = app.oneshot(get_request("/list?page=abc")).await.unwrap();
    assert_problem(&not_a_number, StatusCode::BAD_REQUEST);
}

fn preflight(origin: &str) -> Request<Body> {
    Request::options("/health")
        .header(header::ORIGIN, origin)
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn cors_is_only_granted_to_configured_origins() {
    let app = app(
        AppState {
            db: unreachable_db(),
        },
        &http_config(),
    );

    let allowed = app
        .clone()
        .oneshot(preflight("https://app.example.com"))
        .await
        .unwrap();
    assert_eq!(
        allowed.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "https://app.example.com"
    );

    let denied = app
        .oneshot(preflight("https://evil.example.com"))
        .await
        .unwrap();
    assert!(
        denied
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );
}
