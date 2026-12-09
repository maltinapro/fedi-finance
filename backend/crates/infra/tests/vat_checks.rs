use fedifinance_infra::{
    testing::TestDb,
    vat_checks::{NewVatCheck, VatChecks},
};
use uuid::Uuid;

fn check(vat_id: &str, partner_id: Option<Uuid>, outcome: &str) -> NewVatCheck {
    NewVatCheck {
        vat_id: vat_id.to_owned(),
        partner_id,
        checked_by: "user:anna".to_owned(),
        format_valid: true,
        checksum_valid: Some(true),
        vies_status: None,
        outcome: outcome.to_owned(),
    }
}

#[tokio::test]
async fn checks_are_logged_and_listed_newest_first() {
    let db = TestDb::start().await;
    let store = VatChecks::new(db.pool.clone());
    let partner = Uuid::new_v4();
    let first = store
        .record(&check("DE136695976", Some(partner), "unconfirmed"))
        .await
        .unwrap();
    let mut confirmed = check("DE136695976", Some(partner), "valid");
    confirmed.vies_status = Some("valid".to_owned());
    let second = store.record(&confirmed).await.unwrap();
    store
        .record(&check("ATU12345678", None, "unconfirmed"))
        .await
        .unwrap();

    let by_id = store.list(Some("DE136695976"), None, 10).await.unwrap();
    assert_eq!(
        by_id.iter().map(|c| c.id).collect::<Vec<_>>(),
        [second.id, first.id]
    );
    assert_eq!(by_id[0].vies_status.as_deref(), Some("valid"));
    assert_eq!(by_id[0].checked_by, "user:anna");

    assert_eq!(store.list(None, Some(partner), 10).await.unwrap().len(), 2);
    assert_eq!(store.list(None, None, 10).await.unwrap().len(), 3);
    assert_eq!(store.list(None, None, 1).await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_verdict_is_constrained() {
    let db = TestDb::start().await;
    let store = VatChecks::new(db.pool.clone());
    assert!(
        store
            .record(&check("DE136695976", None, "maybe"))
            .await
            .is_err()
    );
}
