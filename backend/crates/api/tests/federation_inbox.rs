//! Inbox, outbox and signatures of the federation (E05-05): two instances deliver signed activities to each other
//! over real HTTP on the loopback interface, and every way of getting a request wrong is rejected. Needs Docker
//! (one PostgreSQL per instance, started with Testcontainers).

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use fedifinance_api::{
    AppState, app,
    auth::http::{HttpClient, Method},
    federation::{DeliveryError, Federation},
};
use fedifinance_common::config::{FederationConfig, HttpConfig, Secret};
use fedifinance_federation::{
    Domain,
    keys::SigningKey,
    signature::{self, SigningParams},
};
use fedifinance_infra::{
    masterdata::{COMPANY_ID, EntityType, MasterData, Snapshot},
    testing::TestDb,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::net::TcpListener;
use tower::ServiceExt;

/// A test value for the key that encrypts the private signing keys (not a secret).
const KEK: &str = "fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0efeeedecebeae9e8e7e6e5e4e3e2e1e0";
const HOUR: Duration = Duration::from_secs(3600);
const WEEK: Duration = Duration::from_secs(7 * 24 * 3600);

fn http_config() -> HttpConfig {
    HttpConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        cors_allowed_origins: Vec::new(),
        max_body_bytes: 65536,
        request_timeout: Duration::from_secs(10),
    }
}

fn config(domain: &str, cache: Duration) -> FederationConfig {
    FederationConfig {
        domain: Domain::parse(domain).unwrap(),
        allow_insecure_http: true,
        cache,
        key_encryption_key: Secret::new(KEK),
    }
}

async fn save_company(db: &TestDb, name: &str) {
    MasterData::new(db.pool.clone())
        .save(
            EntityType::Company,
            COMPANY_ID,
            &Snapshot {
                title: name.to_owned(),
                search: name.to_lowercase(),
                archived: false,
                data: json!({
                    "name": name,
                    "legal_form": "gmbh",
                    "address": {"street": "Hauptstr. 1", "postal_code": "80331", "city": "München", "country": "DE"},
                    "email": "info@acme.example",
                    "visibility": {"email": "public", "address": "public"},
                }),
            },
            "test",
            true,
        )
        .await
        .unwrap();
}

/// One instance with a real listener.
struct Instance {
    domain: String,
    federation: Arc<Federation>,
    db: TestDb,
}

impl Instance {
    async fn start(name: &str, cache: Duration) -> Self {
        let db = TestDb::start().await;
        save_company(&db, name).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let domain = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let federation = Arc::new(
            Federation::new(&config(&domain, cache), HttpClient::new(), db.pool.clone()).unwrap(),
        );
        let router = app(
            AppState::new(db.pool.clone()).with_federation(federation.clone()),
            &http_config(),
        );
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self {
            domain,
            federation,
            db,
        }
    }

    fn inbox_url(&self) -> String {
        format!("http://{}/inbox", self.domain)
    }

    fn actor_url(&self) -> String {
        format!("http://{}/actor", self.domain)
    }

    /// A well-formed activity of this instance.
    fn activity(&self, number: u32) -> Vec<u8> {
        json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("http://{}/activities/{number}", self.domain),
            "type": "Create",
            "actor": self.actor_url(),
        })
        .to_string()
        .into_bytes()
    }

    async fn stored(&self) -> usize {
        self.federation.inbox.list(100).await.unwrap().len()
    }
}

fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

/// The headers of a signed `POST` with the given (possibly wrong) parameters.
struct Signed<'a> {
    key: &'a SigningKey,
    key_id: String,
    target: String,
    method: &'a str,
    created: i64,
    nonce: String,
}

impl<'a> Signed<'a> {
    fn new(key: &'a SigningKey, key_id: &str, target: &str) -> Self {
        Self {
            key,
            key_id: key_id.to_owned(),
            target: target.to_owned(),
            method: "POST",
            created: now(),
            nonce: signature::new_nonce().unwrap(),
        }
    }

    fn headers(&self, body: &[u8]) -> Vec<(String, String)> {
        let signed = signature::sign(
            self.key,
            &SigningParams {
                key_id: &self.key_id,
                method: self.method,
                target_uri: &self.target,
                body: Some(body),
                created: self.created,
                nonce: &self.nonce,
            },
        )
        .unwrap();
        vec![
            (
                "content-type".to_owned(),
                "application/activity+json".to_owned(),
            ),
            ("content-digest".to_owned(), signed.content_digest.unwrap()),
            ("signature-input".to_owned(), signed.signature_input),
            ("signature".to_owned(), signed.signature),
        ]
    }
}

fn without(mut headers: Vec<(String, String)>, name: &str) -> Vec<(String, String)> {
    headers.retain(|(header, _)| header != name);
    headers
}

fn replacing(mut headers: Vec<(String, String)>, name: &str, value: &str) -> Vec<(String, String)> {
    for (header, current) in &mut headers {
        if header == name {
            *current = value.to_owned();
        }
    }
    headers
}

/// Posts to an inbox; returns the status and the problem document.
async fn post(url: &str, headers: Vec<(String, String)>, body: &[u8]) -> (u16, Value) {
    let response = HttpClient::new()
        .exchange(Method::Post, url.to_owned(), headers, body.to_vec(), 65536)
        .await
        .unwrap();
    let problem = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
    (response.status, problem)
}

/// Sends the request and expects the rejection `status`; nothing may have been stored.
async fn rejected(
    beta: &Instance,
    status: u16,
    headers: Vec<(String, String)>,
    body: &[u8],
    why: &str,
) {
    let before = beta.stored().await;
    let (actual, problem) = post(&beta.inbox_url(), headers, body).await;
    assert_eq!(actual, status, "{why}: {problem}");
    assert_eq!(beta.stored().await, before, "{why}: stored");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_delivery_is_stored_once() {
    let acme = Instance::start("Acme GmbH", HOUR).await;
    let beta = Instance::start("Beta AG", HOUR).await;

    let first = acme.activity(1);
    acme.federation
        .deliver(&beta.inbox_url(), &first)
        .await
        .unwrap();
    let stored = beta.federation.inbox.list(10).await.unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].activity_id,
        format!("http://{}/activities/1", acme.domain)
    );
    assert_eq!(stored[0].actor, acme.actor_url());
    assert_eq!(stored[0].key_id, format!("{}#key-1", acme.actor_url()));
    assert_eq!(stored[0].body, first);

    // The same activity again (another request, another nonce) is acknowledged and stored once.
    acme.federation
        .deliver(&beta.inbox_url(), &first)
        .await
        .unwrap();
    acme.federation
        .deliver(&beta.inbox_url(), &acme.activity(2))
        .await
        .unwrap();
    assert_eq!(beta.stored().await, 2);
    // and the other way round
    beta.federation
        .deliver(&acme.inbox_url(), &beta.activity(1))
        .await
        .unwrap();
    assert_eq!(acme.stored().await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn deliveries_only_go_to_other_instances_and_report_refusals() {
    let acme = Instance::start("Acme GmbH", HOUR).await;
    let beta = Instance::start("Beta AG", HOUR).await;
    let activity = acme.activity(1);

    for url in [
        acme.inbox_url(),
        format!("https://{}/inbox", beta.domain),
        "ftp://f2.com/inbox".to_owned(),
    ] {
        assert!(
            matches!(
                acme.federation.deliver(&url, &activity).await,
                Err(DeliveryError::InvalidTarget(_))
            ),
            "{url}"
        );
    }
    // An activity that is not from the sender is refused by the recipient, and the sender learns about it.
    let foreign = beta.activity(1);
    assert!(matches!(
        acme.federation.deliver(&beta.inbox_url(), &foreign).await,
        Err(DeliveryError::Rejected(403))
    ));
    // Nobody is there.
    assert!(matches!(
        acme.federation
            .deliver("http://127.0.0.1:1/inbox", &activity)
            .await,
        Err(DeliveryError::Unreachable(_))
    ));
    assert_eq!(beta.stored().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_with_a_missing_or_broken_signature_are_rejected() {
    let acme = Instance::start("Acme GmbH", HOUR).await;
    let beta = Instance::start("Beta AG", HOUR).await;
    let key = acme.federation.keys.active().await.unwrap();
    let body = acme.activity(1);
    let signed = Signed::new(&key.key, &key.key_id, &beta.inbox_url());
    let good = signed.headers(&body);

    rejected(&beta, 401, vec![good[0].clone()], &body, "unsigned").await;
    for name in ["content-digest", "signature-input", "signature"] {
        rejected(&beta, 401, without(good.clone(), name), &body, name).await;
    }
    let mut twice = good.clone();
    twice.push(good[3].clone());
    rejected(&beta, 401, twice, &body, "two signatures").await;
    rejected(
        &beta,
        401,
        replacing(good.clone(), "signature", "sig=:AAAA:"),
        &body,
        "short signature",
    )
    .await;
    rejected(
        &beta,
        401,
        replacing(good.clone(), "signature", "garbage"),
        &body,
        "garbage signature",
    )
    .await;
    rejected(
        &beta,
        401,
        replacing(good.clone(), "signature-input", "sig=();created=1"),
        &body,
        "empty covered components",
    )
    .await;

    // A body that is not the signed one: with the digest of the signed body, and with a recomputed digest.
    let tampered = acme.activity(2);
    rejected(&beta, 401, good.clone(), &tampered, "tampered body").await;
    rejected(
        &beta,
        401,
        replacing(
            good.clone(),
            "content-digest",
            &signature::content_digest(&tampered),
        ),
        &tampered,
        "recomputed digest",
    )
    .await;
    rejected(
        &beta,
        401,
        replacing(good.clone(), "content-digest", "sha-512=:AAAA:"),
        &body,
        "no sha-256 digest",
    )
    .await;

    // A signature made for another target, path, query or method does not work here.
    for target in [
        format!("http://{}/inbox", acme.domain),
        format!("http://{}/outbox", beta.domain),
        format!("http://{}/inbox?x=1", beta.domain),
        format!("https://{}/inbox", beta.domain),
    ] {
        let headers = Signed::new(&key.key, &key.key_id, &target).headers(&body);
        rejected(&beta, 401, headers, &body, &target).await;
    }
    let mut put = Signed::new(&key.key, &key.key_id, &beta.inbox_url());
    put.method = "PUT";
    rejected(&beta, 401, put.headers(&body), &body, "method").await;

    // Nothing of that was valid, so the good request still is.
    let (status, problem) = post(&beta.inbox_url(), good, &body).await;
    assert_eq!(status, 202, "{problem}");
    assert_eq!(beta.stored().await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn signatures_outside_of_their_time_window_are_rejected() {
    let acme = Instance::start("Acme GmbH", HOUR).await;
    let beta = Instance::start("Beta AG", HOUR).await;
    let key = acme.federation.keys.active().await.unwrap();
    let body = acme.activity(1);

    for (created, why) in [
        (now() - 3600, "expired"),
        (now() - 400, "expired a while ago"),
        (now() + 3600, "from the future"),
        (now() + 120, "beyond the clock skew"),
    ] {
        let mut signed = Signed::new(&key.key, &key.key_id, &beta.inbox_url());
        signed.created = created;
        rejected(&beta, 401, signed.headers(&body), &body, why).await;
    }
    // Small clock differences are tolerated.
    for created in [now() - 280, now() + 30] {
        let mut signed = Signed::new(&key.key, &key.key_id, &beta.inbox_url());
        signed.created = created;
        let (status, problem) = post(&beta.inbox_url(), signed.headers(&body), &body).await;
        assert_eq!(status, 202, "{created}: {problem}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_is_accepted_only_once() {
    let acme = Instance::start("Acme GmbH", HOUR).await;
    let beta = Instance::start("Beta AG", HOUR).await;
    let key = acme.federation.keys.active().await.unwrap();
    let body = acme.activity(1);

    let signed = Signed::new(&key.key, &key.key_id, &beta.inbox_url());
    let headers = signed.headers(&body);
    let (status, problem) = post(&beta.inbox_url(), headers.clone(), &body).await;
    assert_eq!(status, 202, "{problem}");
    // Recorded and replayed byte by byte, e.g. by somebody who watched the connection.
    let (status, problem) = post(&beta.inbox_url(), headers, &body).await;
    assert_eq!(status, 401, "{problem}");
    assert!(
        problem["detail"].as_str().unwrap().contains("replay"),
        "{problem}"
    );

    // The nonce is used up for this key, whatever the request is.
    let other = acme.activity(2);
    let mut again = Signed::new(&key.key, &key.key_id, &beta.inbox_url());
    again.nonce = signed.nonce.clone();
    rejected(&beta, 401, again.headers(&other), &other, "same nonce").await;
    assert_eq!(beta.stored().await, 1);

    // A new nonce is a new request.
    let fresh = Signed::new(&key.key, &key.key_id, &beta.inbox_url());
    let (status, problem) = post(&beta.inbox_url(), fresh.headers(&other), &other).await;
    assert_eq!(status, 202, "{problem}");
    assert_eq!(beta.stored().await, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_that_do_not_belong_to_the_sender_are_rejected() {
    let acme = Instance::start("Acme GmbH", HOUR).await;
    let beta = Instance::start("Beta AG", HOUR).await;
    let key = acme.federation.keys.active().await.unwrap();
    let body = acme.activity(1);
    let target = beta.inbox_url();
    let (stranger, _) = SigningKey::generate().unwrap();

    // The key id of acme, signed with a key of somebody else.
    rejected(
        &beta,
        401,
        Signed::new(&stranger, &key.key_id, &target).headers(&body),
        &body,
        "wrong key",
    )
    .await;
    // A key id that acme does not publish.
    rejected(
        &beta,
        401,
        Signed::new(&key.key, &format!("{}#key-99", acme.actor_url()), &target).headers(&body),
        &body,
        "unknown key",
    )
    .await;
    // Key ids that do not have the form of an instance key.
    for key_id in [
        "key-1".to_owned(),
        format!("{}#main-key", acme.actor_url()),
        format!("http://{}/users/acme#key-1", acme.domain),
        format!("https://{}/actor#key-1", acme.domain),
        format!("http://{}@evil.example/actor#key-1", acme.domain),
    ] {
        rejected(
            &beta,
            401,
            Signed::new(&key.key, &key_id, &target).headers(&body),
            &body,
            &key_id,
        )
        .await;
    }
    // Beta's own key: nobody is let in under the name of the recipient.
    let own = beta.federation.keys.active().await.unwrap();
    rejected(
        &beta,
        401,
        Signed::new(&own.key, &own.key_id, &target).headers(&body),
        &body,
        "own key",
    )
    .await;
    // An instance that is not there cannot vouch for a key.
    rejected(
        &beta,
        502,
        Signed::new(&key.key, "http://127.0.0.1:1/actor#key-1", &target).headers(&body),
        &body,
        "unreachable sender",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn activities_must_come_from_the_signer() {
    let acme = Instance::start("Acme GmbH", HOUR).await;
    let beta = Instance::start("Beta AG", HOUR).await;
    let key = acme.federation.keys.active().await.unwrap();
    let target = beta.inbox_url();
    let activity = |id: &str, actor: &str| {
        json!({"id": id, "type": "Create", "actor": actor})
            .to_string()
            .into_bytes()
    };
    let own = |number: u32| format!("http://{}/activities/{number}", acme.domain);

    // Valid signatures, wrong content.
    let cases: Vec<(u16, Vec<u8>, &str)> = vec![
        (
            403,
            activity(&own(1), &beta.actor_url()),
            "actor of somebody else",
        ),
        (
            403,
            activity(&own(2), "http://evil.example/actor"),
            "foreign actor",
        ),
        (
            400,
            activity(
                &format!("http://{}/activities/3", beta.domain),
                &acme.actor_url(),
            ),
            "id on the origin of the recipient",
        ),
        (
            400,
            activity("http://evil.example/activities/4", &acme.actor_url()),
            "id on a foreign origin",
        ),
        (
            400,
            activity(
                &format!("http://{}.evil.example/a", acme.domain),
                &acme.actor_url(),
            ),
            "id on a similar origin",
        ),
        (400, b"[]".to_vec(), "not an object"),
        (400, b"not json".to_vec(), "not json"),
        (400, b"{}".to_vec(), "no fields"),
        (
            400,
            json!({"id": own(5), "type": "Create"})
                .to_string()
                .into_bytes(),
            "no actor",
        ),
        (
            400,
            json!({"id": own(6), "type": "", "actor": acme.actor_url()})
                .to_string()
                .into_bytes(),
            "empty type",
        ),
        (
            400,
            json!({"id": own(7), "type": "Create", "actor": {"id": acme.actor_url()}})
                .to_string()
                .into_bytes(),
            "actor as object",
        ),
    ];
    for (status, body, why) in cases {
        let headers = Signed::new(&key.key, &key.key_id, &target).headers(&body);
        rejected(&beta, status, headers, &body, why).await;
    }

    let body = activity(&own(8), &acme.actor_url());
    let headers = Signed::new(&key.key, &key.key_id, &target).headers(&body);
    let (status, problem) = post(&target, headers.clone(), &body).await;
    assert_eq!(status, 202, "{problem}");

    // The content type is part of the contract.
    for content_type in ["application/json", "text/plain", ""] {
        let body = acme.activity(9);
        let headers = replacing(
            Signed::new(&key.key, &key.key_id, &target).headers(&body),
            "content-type",
            content_type,
        );
        rejected(&beta, 415, headers, &body, content_type).await;
    }
    let body = acme.activity(10);
    let headers = replacing(
        Signed::new(&key.key, &key.key_id, &target).headers(&body),
        "content-type",
        "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"",
    );
    let (status, problem) = post(&target, headers, &body).await;
    assert_eq!(status, 202, "{problem}");
}

#[tokio::test(flavor = "multi_thread")]
async fn rotated_keys_vouch_for_what_was_signed_before_the_rotation_only() {
    let acme = Instance::start("Acme GmbH", Duration::ZERO).await;
    let beta = Instance::start("Beta AG", Duration::ZERO).await;
    let old = acme.federation.keys.active().await.unwrap();
    let target = beta.inbox_url();
    let before = acme.activity(1);
    let mut earlier = Signed::new(&old.key, &old.key_id, &target);
    earlier.created = now() - 10;
    let earlier = earlier.headers(&before);

    acme.federation.keys.rotate(WEEK).await.unwrap();
    let new = acme.federation.keys.active().await.unwrap();
    assert_ne!(new.key_id, old.key_id);

    // Signed before the rotation: still valid. Signed (by a thief, say) after it: not.
    let (status, problem) = post(&target, earlier, &before).await;
    assert_eq!(status, 202, "{problem}");
    let after = acme.activity(2);
    rejected(
        &beta,
        401,
        Signed::new(&old.key, &old.key_id, &target).headers(&after),
        &after,
        "retired key",
    )
    .await;
    // The new key works at once.
    acme.federation.deliver(&target, &after).await.unwrap();
    assert_eq!(beta.stored().await, 2);

    // Without a grace period the old key is gone from the actor, also for what it signed before.
    let third = acme.activity(3);
    let mut earlier = Signed::new(&new.key, &new.key_id, &target);
    earlier.created = now() - 10;
    let earlier = earlier.headers(&third);
    acme.federation.keys.rotate(Duration::ZERO).await.unwrap();
    rejected(&beta, 401, earlier, &third, "removed key").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_key_is_found_although_the_actor_is_cached() {
    let acme = Instance::start("Acme GmbH", HOUR).await;
    let beta = Instance::start("Beta AG", HOUR).await;
    acme.federation
        .deliver(&beta.inbox_url(), &acme.activity(1))
        .await
        .unwrap();
    // Beta has acme's actor with the first key in its cache now.
    acme.federation.keys.rotate(WEEK).await.unwrap();
    acme.federation
        .deliver(&beta.inbox_url(), &acme.activity(2))
        .await
        .unwrap();
    let stored = beta.federation.inbox.list(10).await.unwrap();
    assert_eq!(stored[1].key_id, format!("{}#key-2", acme.actor_url()));
    // The nonces are remembered per key and cleaned up; the database is the only state.
    drop(beta.db);
}

async fn local(federation: bool) -> (Router, TestDb) {
    let db = TestDb::start().await;
    let mut state = AppState::new(db.pool.clone());
    if federation {
        state = state.with_federation(Arc::new(
            Federation::new(&config("f1.com", HOUR), HttpClient::new(), db.pool.clone()).unwrap(),
        ));
    }
    (app(state, &http_config()), db)
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn inbox_request(body: Vec<u8>) -> Request<Body> {
    Request::post("/inbox")
        .header(header::CONTENT_TYPE, "application/activity+json")
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test]
async fn the_inbox_challenges_for_a_signature_and_limits_the_size() {
    let (app, _db) = local(true).await;

    let (status, headers, problem) = send(&app, inbox_request(b"{}".to_vec())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        headers[header::WWW_AUTHENTICATE],
        "Signature realm=\"federation\""
    );
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert_eq!(problem["status"], 401);

    // The inbox takes no GET and no other media type.
    let (status, _, _) = send(&app, Request::get("/inbox").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let (status, _, _) = send(
        &app,
        Request::post("/inbox").body(Body::from("{}")).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // More than 1 MiB is refused before anybody looks at it, less (but more than the general limit) is read.
    let (status, _, _) = send(&app, inbox_request(vec![b' '; 1024 * 1024 + 1])).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let (status, _, _) = send(&app, inbox_request(vec![b' '; 512 * 1024])).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_outbox_is_empty_and_inbox_and_outbox_need_the_federation() {
    let (app, _db) = local(true).await;
    let (status, headers, outbox) =
        send(&app, Request::get("/outbox").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/activity+json");
    assert_eq!(outbox["type"], "OrderedCollection");
    assert_eq!(outbox["id"], "http://f1.com/outbox");
    assert_eq!(outbox["totalItems"], 0);
    assert_eq!(outbox["orderedItems"], json!([]));

    let (app, _db) = local(false).await;
    let (status, _, problem) =
        send(&app, Request::get("/outbox").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(problem["status"], 404);
    let (status, _, _) = send(&app, inbox_request(b"{}".to_vec())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
