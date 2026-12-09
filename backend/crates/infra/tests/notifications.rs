use fedifinance_infra::{
    notifications::{NewNotification, Notifications},
    testing::TestDb,
};
use time::{Duration, OffsetDateTime};

fn roles(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[tokio::test]
async fn notifications_respect_the_recipient_role_and_the_read_state_per_user() {
    let db = TestDb::start().await;
    let store = Notifications::new(db.pool.clone());
    let everyone = store
        .create(&NewNotification::new("export.ready", "Export ready"))
        .await
        .unwrap();
    let owners = store
        .create(
            &NewNotification::new("vat_check.invalid", "VAT id invalid")
                .entity("partner", "p1")
                .for_role("owner"),
        )
        .await
        .unwrap();

    let owner = roles(&["owner"]);
    let clerk = roles(&["clerk"]);
    let (items, total, unread) = store.list("anna", &owner, 25, 0).await.unwrap();
    assert_eq!((total, unread), (2, 2));
    assert_eq!(items.len(), 2);
    let invalid = items.iter().find(|n| n.id == owners).unwrap();
    assert_eq!(invalid.entity_type.as_deref(), Some("partner"));
    assert_eq!(invalid.entity_id.as_deref(), Some("p1"));
    assert!(!invalid.read);

    let (items, total, unread) = store.list("bob", &clerk, 25, 0).await.unwrap();
    assert_eq!((total, unread, items.len()), (1, 1, 1));
    assert_eq!(items[0].id, everyone);
    // A clerk cannot mark (or even find out about) a notification meant for owners.
    assert!(!store.mark_read("bob", &clerk, owners).await.unwrap());

    assert!(store.mark_read("anna", &owner, owners).await.unwrap());
    assert!(store.mark_read("anna", &owner, owners).await.unwrap());
    assert_eq!(store.unread("anna", &owner).await.unwrap(), 1);
    assert_eq!(store.unread("bob", &clerk).await.unwrap(), 1);

    assert_eq!(store.mark_all_read("anna", &owner).await.unwrap(), 1);
    assert_eq!(store.unread("anna", &owner).await.unwrap(), 0);
    let (items, _, _) = store.list("anna", &owner, 25, 0).await.unwrap();
    assert!(items.iter().all(|n| n.read));
    assert!(
        !store
            .mark_read("anna", &owner, uuid::Uuid::new_v4())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn lists_are_paged_and_old_notifications_are_purged() {
    let db = TestDb::start().await;
    let store = Notifications::new(db.pool.clone());
    for n in 0..3 {
        store
            .create(&NewNotification::new("test", format!("n{n}")))
            .await
            .unwrap();
    }
    let all = roles(&[]);
    let (items, total, _) = store.list("anna", &all, 2, 0).await.unwrap();
    assert_eq!((items.len(), total), (2, 3));
    let (items, _, _) = store.list("anna", &all, 2, 2).await.unwrap();
    assert_eq!(items.len(), 1);

    assert_eq!(
        store
            .purge_before(OffsetDateTime::now_utc() - Duration::days(1))
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        store
            .purge_before(OffsetDateTime::now_utc() + Duration::minutes(1))
            .await
            .unwrap(),
        3
    );
    assert_eq!(store.unread("anna", &all).await.unwrap(), 0);
}
