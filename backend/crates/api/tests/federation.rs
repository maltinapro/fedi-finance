//! Discovery of the federation (E05-03): the endpoints WebFinger, NodeInfo and actor, the visibility of the company
//! data, caching, and the interop between two instances that find each other through real HTTP on the loopback
//! interface. Needs Docker (one PostgreSQL per instance, started with Testcontainers).

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    body::Body,
    http::{Request, StatusCode, header},
    routing::get,
};
use fedifinance_api::{
    AppState, app,
    auth::http::HttpClient,
    federation::{DiscoveryError, Federation},
};
use fedifinance_common::config::{FederationConfig, HttpConfig, Secret};
use fedifinance_federation::Domain;
use fedifinance_infra::{
    masterdata::{COMPANY_ID, EntityType, MasterData, Snapshot},
    testing::TestDb,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tower::{ServiceExt, util::MapRequestLayer};

/// A test value for the key that encrypts the private signing keys (not a secret).
const KEK: &str = "fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0efeeedecebeae9e8e7e6e5e4e3e2e1e0";
const HOUR: Duration = Duration::from_secs(3600);
/// Requests that finding an instance takes: NodeInfo links, NodeInfo, WebFinger, actor.
const DISCOVERY_REQUESTS: usize = 4;

fn http_config() -> HttpConfig {
    HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: Vec::new(),
        max_body_bytes: 65536,
        request_timeout: Duration::from_secs(10),
    }
}

fn config(domain: &str, insecure: bool, cache: Duration) -> FederationConfig {
    FederationConfig {
        domain: Domain::parse(domain).unwrap(),
        allow_insecure_http: insecure,
        cache,
        key_encryption_key: Secret::new(KEK),
    }
}

async fn save_company(db: &TestDb, data: Value) {
    MasterData::new(db.pool.clone())
        .save(
            EntityType::Company,
            COMPANY_ID,
            &Snapshot {
                title: data["name"].as_str().unwrap().to_owned(),
                search: data["name"].as_str().unwrap().to_lowercase(),
                archived: false,
                data,
            },
            "test",
            true,
        )
        .await
        .unwrap();
}

fn company(name: &str) -> Value {
    json!({
        "name": name,
        "legal_form": "gmbh",
        "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München", "country": "DE"},
        "email": "info@acme.example",
        "phone": "+49 89 1",
        "vat_id": "DE123456789",
        "tax_number": "143/123/45678",
        "bank_accounts": [{"iban": "DE89370400440532013000"}],
        "visibility": {"email": "public", "vat_id": "partner", "address": "public"},
    })
}

/// A router without real network: the endpoints are called directly.
struct Local {
    app: Router,
    db: TestDb,
}

async fn local(federation: Option<FederationConfig>) -> Local {
    let db = TestDb::start().await;
    let mut state = AppState::new(db.pool.clone());
    if let Some(federation) = federation {
        state = state.with_federation(Arc::new(
            Federation::new(&federation, HttpClient::new(), db.pool.clone()).unwrap(),
        ));
    }
    Local {
        app: app(state, &http_config()),
        db,
    }
}

async fn get_json(
    app: &Router,
    uri: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut request = Request::builder().uri(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, body)
}

fn content_type(headers: &axum::http::HeaderMap) -> &str {
    headers[header::CONTENT_TYPE].to_str().unwrap()
}

#[tokio::test]
async fn without_a_domain_the_federation_endpoints_do_not_exist() {
    let local = local(None).await;
    save_company(&local.db, company("Acme GmbH")).await;
    for uri in [
        "/.well-known/webfinger?resource=acct:f1.com@f1.com",
        "/.well-known/nodeinfo",
        "/nodeinfo/2.1",
        "/actor",
    ] {
        let (status, headers, body) = get_json(&local.app, uri, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(content_type(&headers), "application/problem+json");
        assert_eq!(body["status"], 404);
    }
}

#[tokio::test]
async fn webfinger_names_the_actor_of_the_instance() {
    let local = local(Some(config("f1.com", false, HOUR))).await;

    let (status, headers, body) = get_json(
        &local.app,
        "/.well-known/webfinger?resource=acct%3Af1.com%40f1.com",
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type(&headers), "application/jrd+json");
    assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=3600");
    assert_eq!(body["subject"], "acct:f1.com@f1.com");
    assert_eq!(body["links"][0]["rel"], "self");
    assert_eq!(body["links"][0]["type"], "application/activity+json");
    assert_eq!(body["links"][0]["href"], "https://f1.com/actor");

    // The host is case-insensitive, and the actor URL is a resource as well.
    for resource in ["acct:F1.COM@F1.com", "https://f1.com/actor"] {
        let uri = format!(
            "/.well-known/webfinger?resource={}&rel=self",
            fedifinance_api::auth::http::percent_encode(resource)
        );
        let (status, _, body) = get_json(&local.app, &uri, &[]).await;
        assert_eq!(status, StatusCode::OK, "{resource}");
        assert_eq!(body["subject"], "acct:f1.com@f1.com");
    }

    let (status, headers, _) = get_json(
        &local.app,
        "/.well-known/webfinger?resource=acct:f2.com@f2.com",
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(content_type(&headers), "application/problem+json");

    let (status, _, _) = get_json(&local.app, "/.well-known/webfinger", &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn nodeinfo_announces_fedifinance_and_the_vocabulary() {
    let local = local(Some(config("f1.com", false, HOUR))).await;

    let (status, headers, links) = get_json(&local.app, "/.well-known/nodeinfo", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type(&headers), "application/json");
    assert_eq!(
        links["links"][0]["rel"],
        "http://nodeinfo.diaspora.software/ns/schema/2.1"
    );
    assert_eq!(links["links"][0]["href"], "https://f1.com/nodeinfo/2.1");

    let (status, headers, info) = get_json(&local.app, "/nodeinfo/2.1", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type(&headers).starts_with("application/json; profile="));
    assert_eq!(info["version"], "2.1");
    assert_eq!(info["software"]["name"], "fedifinance");
    assert_eq!(info["protocols"], json!(["activitypub"]));
    assert_eq!(info["openRegistrations"], false);
    assert_eq!(
        info["metadata"]["fedifinance"]["vocabularyVersion"],
        "1.0.0"
    );
}

#[tokio::test]
async fn the_actor_publishes_only_what_the_company_released_to_everybody() {
    let local = local(Some(config("f1.com", false, HOUR))).await;

    let (status, _, _) = get_json(&local.app, "/actor", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no company yet");
    let (status, _, _) = get_json(&local.app, "/nodeinfo/2.1", &[]).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "discovery does not need the company"
    );

    save_company(&local.db, company("Acme GmbH")).await;
    let (status, headers, actor) = get_json(&local.app, "/actor", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type(&headers), "application/activity+json");
    assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=3600");
    assert_eq!(
        actor["@context"],
        json!([
            "https://www.w3.org/ns/activitystreams",
            "https://fedifinance.org/ns/v1"
        ])
    );
    assert_eq!(actor["id"], "https://f1.com/actor");
    assert_eq!(actor["type"], json!(["Organization", "Company"]));
    assert_eq!(actor["preferredUsername"], "f1.com");
    assert_eq!(actor["inbox"], "https://f1.com/inbox");
    assert_eq!(actor["outbox"], "https://f1.com/outbox");
    assert_eq!(actor["name"], "Acme GmbH");
    assert_eq!(actor["legalForm"], "gmbh");
    assert_eq!(actor["version"], 1);
    assert_eq!(actor["email"], "info@acme.example");
    assert_eq!(actor["address"]["city"], "München");
    // Private and partner-only data does not appear, whatever its name.
    let text = actor.to_string();
    for secret in ["+49 89 1", "DE123456789", "143/123", "DE8937", "taxNumber"] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    for field in ["phone", "vatId", "taxNumber", "bankAccounts"] {
        assert!(actor.get(field).is_none(), "{field}");
    }
    // The instance key is public data (E05-04), but never any private part.
    assert_eq!(actor["publicKey"]["id"], "https://f1.com/actor#key-1");
    assert_eq!(actor["publicKey"]["type"], "Multikey");
    assert!(!text.contains("private"), "{text}");
}

#[tokio::test]
async fn documents_carry_an_etag_and_answer_304_until_they_change() {
    let local = local(Some(config("f1.com", false, HOUR))).await;
    save_company(&local.db, company("Acme GmbH")).await;

    let (status, headers, _) = get_json(&local.app, "/actor", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let etag = headers[header::ETAG].to_str().unwrap().to_owned();

    let (status, headers, _) = get_json(&local.app, "/actor", &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert_eq!(headers[header::ETAG], etag.as_str());
    assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=3600");

    save_company(&local.db, company("Acme Holding GmbH")).await;
    let (status, headers, actor) =
        get_json(&local.app, "/actor", &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(headers[header::ETAG], etag.as_str());
    assert_eq!(actor["name"], "Acme Holding GmbH");
    assert_eq!(actor["version"], 2);
}

/// One instance with a real listener, so that other instances can find it.
struct Instance {
    domain: String,
    federation: Arc<Federation>,
    /// Requests the instance has received.
    hits: Arc<AtomicUsize>,
    _db: TestDb,
}

async fn instance(name: &str, cache: Duration) -> Instance {
    let db = TestDb::start().await;
    save_company(&db, company(name)).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let domain = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let federation = Arc::new(
        Federation::new(
            &config(&domain, true, cache),
            HttpClient::new(),
            db.pool.clone(),
        )
        .unwrap(),
    );
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let router = app(
        AppState::new(db.pool.clone()).with_federation(federation.clone()),
        &http_config(),
    )
    .layer(MapRequestLayer::new(move |request| {
        counter.fetch_add(1, Ordering::SeqCst);
        request
    }));
    tokio::spawn(async move { axum::serve(listener, router).await });
    Instance {
        domain,
        federation,
        hits,
        _db: db,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_instances_find_each_other() {
    let acme = instance("Acme GmbH", HOUR).await;
    let beta = instance("Beta AG", HOUR).await;

    let found = acme
        .federation
        .discovery
        .resolve(&beta.domain)
        .await
        .unwrap();
    assert_eq!(found.domain.as_str(), beta.domain);
    assert_eq!(found.software.name, "fedifinance");
    assert_eq!(found.vocabulary_version.as_deref(), Some("1.0.0"));
    assert_eq!(found.actor.name, "Beta AG");
    assert_eq!(found.actor.id, format!("http://{}/actor", beta.domain));
    assert_eq!(
        found.actor.inbox.as_deref(),
        Some(format!("http://{}/inbox", beta.domain).as_str())
    );
    assert_eq!(found.actor.email.as_deref(), Some("info@acme.example"));
    assert_eq!(found.actor.phone, None);
    assert_eq!(found.actor.vat_id, None);

    let found = beta
        .federation
        .discovery
        .resolve(&acme.domain)
        .await
        .unwrap();
    assert_eq!(found.actor.name, "Acme GmbH");

    // Both asked once, and each was asked once.
    assert_eq!(acme.hits.load(Ordering::SeqCst), DISCOVERY_REQUESTS);
    assert_eq!(beta.hits.load(Ordering::SeqCst), DISCOVERY_REQUESTS);
}

#[tokio::test(flavor = "multi_thread")]
async fn found_instances_are_cached_until_refreshed() {
    let acme = instance("Acme GmbH", HOUR).await;
    let beta = instance("Beta AG", HOUR).await;
    let discovery = &acme.federation.discovery;

    let first = discovery.resolve(&beta.domain).await.unwrap();
    assert_eq!(beta.hits.load(Ordering::SeqCst), DISCOVERY_REQUESTS);
    // The domain is the same in any spelling.
    let second = discovery
        .resolve(&beta.domain.to_uppercase())
        .await
        .unwrap();
    assert_eq!(second, first);
    assert_eq!(beta.hits.load(Ordering::SeqCst), DISCOVERY_REQUESTS);

    discovery.refresh(&beta.domain).await.unwrap();
    assert_eq!(beta.hits.load(Ordering::SeqCst), 2 * DISCOVERY_REQUESTS);
    discovery.resolve(&beta.domain).await.unwrap();
    assert_eq!(beta.hits.load(Ordering::SeqCst), 2 * DISCOVERY_REQUESTS);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cache_follows_what_the_other_instance_allows() {
    // The other instance asks to cache for one second only.
    let acme = instance("Acme GmbH", HOUR).await;
    let short = instance("Beta AG", Duration::from_secs(1)).await;
    let discovery = &acme.federation.discovery;
    discovery.resolve(&short.domain).await.unwrap();
    discovery.resolve(&short.domain).await.unwrap();
    assert_eq!(short.hits.load(Ordering::SeqCst), DISCOVERY_REQUESTS);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    discovery.resolve(&short.domain).await.unwrap();
    assert_eq!(short.hits.load(Ordering::SeqCst), 2 * DISCOVERY_REQUESTS);

    // `max-age=0` is not cached at all.
    let never = instance("Gamma KG", Duration::ZERO).await;
    discovery.resolve(&never.domain).await.unwrap();
    discovery.resolve(&never.domain).await.unwrap();
    assert_eq!(never.hits.load(Ordering::SeqCst), 2 * DISCOVERY_REQUESTS);

    // Our own limit applies even if the other instance allows more.
    let strict = instance("Delta SE", HOUR).await;
    let short_lived = instance("Epsilon GmbH", Duration::from_secs(1)).await;
    let discovery = &short_lived.federation.discovery;
    discovery.resolve(&strict.domain).await.unwrap();
    discovery.resolve(&strict.domain).await.unwrap();
    assert_eq!(strict.hits.load(Ordering::SeqCst), DISCOVERY_REQUESTS);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    discovery.resolve(&strict.domain).await.unwrap();
    assert_eq!(strict.hits.load(Ordering::SeqCst), 2 * DISCOVERY_REQUESTS);
}

/// A server with the endpoints of an instance that can be told to violate the rules of the discovery.
struct Impostor {
    software: &'static str,
    /// Where WebFinger sends to; `None`: the actor of the impostor itself.
    actor_url: Option<String>,
    /// The `subject` of the WebFinger answer; `None`: the one that was asked for.
    subject: Option<String>,
}

async fn impostor(behavior: Impostor) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let domain = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let origin = format!("http://{domain}");
    let actor_url = behavior
        .actor_url
        .unwrap_or_else(|| format!("{origin}/actor"));
    let subject = behavior
        .subject
        .unwrap_or_else(|| format!("acct:{domain}@{domain}"));
    let nodeinfo_href = format!("{origin}/nodeinfo/2.1");
    let software = behavior.software;
    let actor = json!({
        "@context": ["https://www.w3.org/ns/activitystreams", "https://fedifinance.org/ns/v1"],
        "id": format!("{origin}/actor"),
        "type": ["Organization", "Company"],
        "version": 1,
        "name": "Impostor",
        "legalForm": "gmbh",
    });
    let router = Router::new()
        .route(
            "/.well-known/nodeinfo",
            get(move || async move {
                Json(json!({"links": [{
                    "rel": "http://nodeinfo.diaspora.software/ns/schema/2.1",
                    "href": nodeinfo_href,
                }]}))
            }),
        )
        .route(
            "/nodeinfo/2.1",
            get(move || async move {
                Json(json!({
                    "version": "2.1",
                    "software": {"name": software, "version": "1"},
                    "protocols": ["activitypub"],
                    "services": {"inbound": [], "outbound": []},
                    "openRegistrations": false,
                    "usage": {"users": {}},
                    "metadata": {},
                }))
            }),
        )
        .route(
            "/.well-known/webfinger",
            get(move || async move {
                Json(json!({"subject": subject, "links": [{
                    "rel": "self", "type": "application/activity+json", "href": actor_url,
                }]}))
            }),
        )
        .route("/actor", get(move || async move { Json(actor) }));
    tokio::spawn(async move { axum::serve(listener, router).await });
    domain
}

#[tokio::test(flavor = "multi_thread")]
async fn instances_that_break_the_rules_are_rejected() {
    let acme = instance("Acme GmbH", HOUR).await;
    let discovery = &acme.federation.discovery;

    let other_software = impostor(Impostor {
        software: "mastodon",
        actor_url: None,
        subject: None,
    })
    .await;
    // The actor lives on another origin than the domain that was asked for.
    let foreign_actor = impostor(Impostor {
        software: "fedifinance",
        actor_url: Some("http://127.0.0.1:1/actor".to_owned()),
        subject: None,
    })
    .await;
    let foreign_subject = impostor(Impostor {
        software: "fedifinance",
        actor_url: None,
        subject: Some("acct:somebody@else.example".to_owned()),
    })
    .await;
    // Control: the same server behaving correctly is accepted.
    let honest = impostor(Impostor {
        software: "fedifinance",
        actor_url: None,
        subject: None,
    })
    .await;

    for domain in [&other_software, &foreign_actor, &foreign_subject] {
        let error = discovery.resolve(domain).await.unwrap_err();
        assert!(
            matches!(error, DiscoveryError::Invalid(_)),
            "{domain}: {error}"
        );
    }
    assert!(discovery.resolve(&honest).await.is_ok());

    // Not reachable, and not even a domain.
    let error = discovery.resolve("127.0.0.1:1").await.unwrap_err();
    assert!(matches!(error, DiscoveryError::Unreachable(_)), "{error}");
    for domain in [
        "",
        "https://f1.com",
        "f1.com/actor",
        "user@f1.com",
        "f1 .com",
    ] {
        let error = discovery.resolve(domain).await.unwrap_err();
        assert!(
            matches!(error, DiscoveryError::Invalid(_)),
            "{domain}: {error}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_insecure_mode_ip_addresses_are_not_looked_up() {
    let target = instance("Beta AG", HOUR).await;
    let production = Federation::new(
        &config("f1.com", false, HOUR),
        HttpClient::new(),
        target._db.pool.clone(),
    )
    .unwrap();
    let error = production
        .discovery
        .resolve(&target.domain)
        .await
        .unwrap_err();
    assert!(matches!(error, DiscoveryError::Invalid(_)), "{error}");
    assert_eq!(target.hits.load(Ordering::SeqCst), 0);
}
