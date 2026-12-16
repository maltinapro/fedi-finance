use fedifinance_infra::{
    audit::AuditLog,
    masterdata::{COMPANY_ID, EntityType, ListFilter, MasterData, Snapshot},
    testing::TestDb,
};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

const ACTOR: &str = "user:anna";

fn snapshot(name: &str, extra: i64) -> Snapshot {
    Snapshot {
        title: name.to_owned(),
        search: name.to_lowercase(),
        archived: false,
        data: json!({"name": name, "customer": true, "supplier": false, "extra": extra}),
    }
}

async fn create(store: &MasterData, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    let saved = store
        .save(EntityType::Partner, id, &snapshot(name, 0), ACTOR, true)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.changed);
    id
}

#[tokio::test]
async fn every_change_creates_a_new_version_and_closes_the_previous_one() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = create(&store, "Acme GmbH").await;

    let first = store
        .get(EntityType::Partner, id, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((first.version, first.valid_to), (1, None));

    let saved = store
        .save(
            EntityType::Partner,
            id,
            &snapshot("Acme AG", 1),
            "user:bob",
            false,
        )
        .await
        .unwrap()
        .unwrap();
    assert!(saved.changed);
    assert_eq!(saved.version.version, 2);
    assert_eq!(saved.version.changed_by, "user:bob");

    let history = store.history(EntityType::Partner, id).await.unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0], saved.version);
    assert_eq!(history[1].title, "Acme GmbH");
    // The old version ends exactly when the new one starts: there is no gap and no overlap.
    assert_eq!(history[1].valid_to, Some(history[0].valid_from));
}

#[tokio::test]
async fn versions_are_read_as_of_a_point_in_time() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = create(&store, "Old Name").await;
    let before_change = OffsetDateTime::now_utc();
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    store
        .save(
            EntityType::Partner,
            id,
            &snapshot("New Name", 1),
            ACTOR,
            false,
        )
        .await
        .unwrap();

    let current = store
        .get(EntityType::Partner, id, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current.title, "New Name");
    let past = store
        .get(EntityType::Partner, id, Some(before_change))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((past.version, past.title.as_str()), (1, "Old Name"));
    let at_change = store
        .get(EntityType::Partner, id, Some(current.valid_from))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(at_change.version, 2);
    let before_creation = past.valid_from - Duration::seconds(1);
    assert!(
        store
            .get(EntityType::Partner, id, Some(before_creation))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn saving_identical_content_creates_no_version() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = create(&store, "Acme").await;
    let saved = store
        .save(EntityType::Partner, id, &snapshot("Acme", 0), ACTOR, false)
        .await
        .unwrap()
        .unwrap();
    assert!(!saved.changed);
    assert_eq!(saved.version.version, 1);
    assert_eq!(
        store.history(EntityType::Partner, id).await.unwrap().len(),
        1
    );
    assert_eq!(AuditLog::new(db.pool.clone()).verify().await.unwrap(), 1);
}

#[tokio::test]
async fn updating_a_missing_entity_does_nothing_unless_creation_is_requested() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = Uuid::new_v4();
    assert!(
        store
            .save(EntityType::Article, id, &snapshot("x", 0), ACTOR, false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .get(EntityType::Article, id, None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .history(EntityType::Article, id)
            .await
            .unwrap()
            .is_empty()
    );
    // The same id under another type is a different entity.
    create_with_id(&store, id).await;
    assert!(
        store
            .get(EntityType::Article, id, None)
            .await
            .unwrap()
            .is_none()
    );
}

async fn create_with_id(store: &MasterData, id: Uuid) {
    store
        .save(EntityType::Partner, id, &snapshot("p", 0), ACTOR, true)
        .await
        .unwrap();
}

#[tokio::test]
async fn changes_are_audited_without_the_content() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = create(&store, "Secret Customer").await;
    let mut archived = snapshot("Secret Customer", 0);
    archived.archived = true;
    store
        .save(EntityType::Partner, id, &archived, ACTOR, false)
        .await
        .unwrap();
    store
        .save(
            EntityType::Partner,
            id,
            &snapshot("Secret Customer", 0),
            ACTOR,
            false,
        )
        .await
        .unwrap();
    store
        .save(
            EntityType::Partner,
            id,
            &snapshot("Renamed", 0),
            ACTOR,
            false,
        )
        .await
        .unwrap();

    let log = AuditLog::new(db.pool.clone());
    let records = log.read_after(0, 10).await.unwrap();
    let actions: Vec<_> = records.iter().map(|r| r.action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "partner.created",
            "partner.archived",
            "partner.restored",
            "partner.updated"
        ]
    );
    assert!(records.iter().all(|r| r.actor == ACTOR));
    assert_eq!(
        records[3].entity_id.as_deref(),
        Some(id.to_string().as_str())
    );
    assert_eq!(records[3].payload, json!({"version": 4}));
    assert!(!format!("{records:?}").contains("Secret Customer"));
    assert_eq!(log.verify().await.unwrap(), 4);
}

#[tokio::test]
async fn the_company_is_a_singleton() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    store
        .save(
            EntityType::Company,
            COMPANY_ID,
            &snapshot("Acme", 0),
            ACTOR,
            true,
        )
        .await
        .unwrap();
    let other = sqlx::query(
        "INSERT INTO masterdata_versions (entity_type, entity_id, version, valid_from, changed_by, title, search, data) \
         VALUES ('company', gen_random_uuid(), 1, now(), 'x', 'x', 'x', '{}')",
    )
    .execute(&db.pool)
    .await;
    assert!(other.is_err());
}

#[tokio::test]
async fn versions_are_immutable() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = create(&store, "Acme").await;
    store
        .save(
            EntityType::Partner,
            id,
            &snapshot("Acme 2", 1),
            ACTOR,
            false,
        )
        .await
        .unwrap();

    for sql in [
        "UPDATE masterdata_versions SET title = 'changed'",
        "UPDATE masterdata_versions SET data = '{}'",
        "UPDATE masterdata_versions SET valid_to = NULL WHERE version = 1",
        "UPDATE masterdata_versions SET valid_to = now() WHERE version = 1",
        "DELETE FROM masterdata_versions",
        "TRUNCATE masterdata_versions",
    ] {
        let result = sqlx::query(sql).execute(&db.pool).await;
        assert!(result.is_err(), "{sql}");
    }
    assert_eq!(
        store.history(EntityType::Partner, id).await.unwrap().len(),
        2
    );
}

#[tokio::test]
async fn lists_are_searchable_filterable_and_paged() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let _ = create(&store, "Müller & Söhne").await;
    let _ = create(&store, "alpha 100%").await;
    let _ = create(&store, "Beta").await;
    let archived = create(&store, "Archived Ltd").await;
    let mut gone = snapshot("Archived Ltd", 0);
    gone.archived = true;
    store
        .save(EntityType::Partner, archived, &gone, ACTOR, false)
        .await
        .unwrap();
    let supplier = Uuid::new_v4();
    let mut data = snapshot("Supplier Inc", 0);
    data.data["customer"] = json!(false);
    data.data["supplier"] = json!(true);
    store
        .save(EntityType::Partner, supplier, &data, ACTOR, true)
        .await
        .unwrap();

    let titles = |items: &[fedifinance_infra::masterdata::Version]| -> Vec<String> {
        items.iter().map(|v| v.title.clone()).collect()
    };
    let (items, total) = store
        .list(EntityType::Partner, &ListFilter::default(), 10, 0)
        .await
        .unwrap();
    assert_eq!(total, 4);
    assert_eq!(
        titles(&items),
        ["alpha 100%", "Beta", "Müller & Söhne", "Supplier Inc"]
    );

    let (items, total) = store
        .list(
            EntityType::Partner,
            &ListFilter {
                include_archived: true,
                ..ListFilter::default()
            },
            10,
            0,
        )
        .await
        .unwrap();
    assert_eq!((items.len(), total), (5, 5));

    let search = |term: &str| ListFilter {
        search: Some(term.to_owned()),
        ..ListFilter::default()
    };
    let (items, _) = store
        .list(EntityType::Partner, &search("müller"), 10, 0)
        .await
        .unwrap();
    assert_eq!(titles(&items), ["Müller & Söhne"]);
    // `%` and `_` are literal characters, not wildcards.
    let (items, total) = store
        .list(EntityType::Partner, &search("100%"), 10, 0)
        .await
        .unwrap();
    assert_eq!((titles(&items), total), (vec!["alpha 100%".to_owned()], 1));
    let (_, total) = store
        .list(EntityType::Partner, &search("%"), 10, 0)
        .await
        .unwrap();
    assert_eq!(total, 1);
    let (_, total) = store
        .list(EntityType::Partner, &search("_"), 10, 0)
        .await
        .unwrap();
    assert_eq!(total, 0);

    let suppliers = ListFilter {
        flag: Some("supplier".to_owned()),
        ..ListFilter::default()
    };
    let (items, total) = store
        .list(EntityType::Partner, &suppliers, 10, 0)
        .await
        .unwrap();
    assert_eq!(
        (titles(&items), total),
        (vec!["Supplier Inc".to_owned()], 1)
    );

    let by_property = |name: &str, value: &str| ListFilter {
        property: Some((name.to_owned(), value.to_owned())),
        ..ListFilter::default()
    };
    let mut federated = snapshot("Federated AG", 0);
    federated.data["source"] = json!("federated");
    store
        .save(EntityType::Partner, Uuid::new_v4(), &federated, ACTOR, true)
        .await
        .unwrap();
    let (items, total) = store
        .list(
            EntityType::Partner,
            &by_property("source", "federated"),
            10,
            0,
        )
        .await
        .unwrap();
    assert_eq!(
        (titles(&items), total),
        (vec!["Federated AG".to_owned()], 1)
    );
    let (_, total) = store
        .list(EntityType::Partner, &by_property("source", "other"), 10, 0)
        .await
        .unwrap();
    assert_eq!(total, 0);
    let (items, total) = store
        .list(EntityType::Partner, &ListFilter::default(), 2, 2)
        .await
        .unwrap();
    assert_eq!(
        (titles(&items), total),
        (
            vec!["Federated AG".to_owned(), "Müller & Söhne".to_owned()],
            5
        )
    );
    let (_, total) = store
        .list(EntityType::Article, &ListFilter::default(), 10, 0)
        .await
        .unwrap();
    assert_eq!(total, 0);
}

#[tokio::test]
async fn concurrent_changes_keep_a_gapless_version_sequence() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = create(&store, "Acme").await;
    let tasks: Vec<_> = (1..=8)
        .map(|n| {
            let store = store.clone();
            tokio::spawn(async move {
                store
                    .save(EntityType::Partner, id, &snapshot("Acme", n), ACTOR, false)
                    .await
                    .unwrap()
                    .unwrap()
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    let history = store.history(EntityType::Partner, id).await.unwrap();
    let versions: Vec<_> = history.iter().map(|v| v.version).collect();
    assert_eq!(versions, (1..=9).rev().collect::<Vec<_>>());
    assert_eq!(history.iter().filter(|v| v.valid_to.is_none()).count(), 1);
}

#[tokio::test]
async fn concurrent_updates_derive_from_the_latest_version() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = create(&store, "Acme").await;
    let tasks: Vec<_> = (1..=8)
        .map(|n| {
            let store = store.clone();
            tokio::spawn(async move {
                store
                    .update(EntityType::Partner, id, ACTOR, false, |current| {
                        let mut snapshot = snapshot("Acme", 0);
                        snapshot.data = current.expect("the partner exists").data.clone();
                        snapshot.data[format!("field{n}")] = json!(n);
                        Ok::<_, fedifinance_infra::InfraError>(snapshot)
                    })
                    .await
                    .unwrap()
                    .unwrap()
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    let current = store
        .get(EntityType::Partner, id, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current.version, 9);
    for n in 1..=8 {
        assert_eq!(
            current.data[format!("field{n}")],
            json!(n),
            "field{n} was lost"
        );
    }
}

#[tokio::test]
async fn update_does_not_derive_without_a_version_unless_creation_is_requested() {
    let db = TestDb::start().await;
    let store = MasterData::new(db.pool.clone());
    let id = Uuid::new_v4();
    let missing = store
        .update(
            EntityType::Partner,
            id,
            ACTOR,
            false,
            |_| -> Result<Snapshot, fedifinance_infra::InfraError> { panic!("must not be called") },
        )
        .await
        .unwrap();
    assert!(missing.is_none());
    let created = store
        .update(EntityType::Partner, id, ACTOR, true, |current| {
            assert!(current.is_none());
            Ok::<_, fedifinance_infra::InfraError>(snapshot("Acme", 0))
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(created.version.version, 1);
}
