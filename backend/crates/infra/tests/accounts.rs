use fedifinance_domain::accounts::{AccountType, StandardChart};
use fedifinance_infra::{
    accounts::{AccountChange, AccountFilter, Accounts, ImportOutcome, ResetOutcome, Updated},
    audit::AuditLog,
    testing::TestDb,
};

fn change(name: &str, account_type: AccountType, active: bool) -> AccountChange {
    AccountChange {
        name: name.to_owned(),
        account_type,
        active,
    }
}

#[tokio::test]
async fn importing_a_standard_chart_adds_its_accounts_once() {
    let db = TestDb::start().await;
    let accounts = Accounts::new(db.pool.clone());
    let expected = StandardChart::Skr03.accounts().len() as u64;

    let first = accounts
        .import_standard(StandardChart::Skr03, "owner")
        .await
        .unwrap();
    assert_eq!(
        first,
        ImportOutcome::Imported {
            added: expected,
            skipped: 0
        }
    );
    let (_, total) = accounts
        .list(&AccountFilter::default(), 1, 0)
        .await
        .unwrap();
    assert_eq!(total, expected);

    // Repeating the import changes nothing.
    let second = accounts
        .import_standard(StandardChart::Skr03, "owner")
        .await
        .unwrap();
    assert_eq!(
        second,
        ImportOutcome::Imported {
            added: 0,
            skipped: expected
        }
    );

    let bank = accounts.get("1200").await.unwrap().expect("bank");
    assert_eq!(bank.name, "Bank");
    assert_eq!(bank.kind().unwrap(), AccountType::Asset);
    assert_eq!(bank.chart.as_deref(), Some("skr03"));
    assert!(bank.active);
    // Leading zeros are kept.
    assert!(accounts.get("0027").await.unwrap().is_some());
}

#[tokio::test]
async fn the_two_standard_charts_are_never_mixed() {
    let db = TestDb::start().await;
    let accounts = Accounts::new(db.pool.clone());
    accounts
        .import_standard(StandardChart::Skr04, "owner")
        .await
        .unwrap();
    assert_eq!(
        accounts
            .import_standard(StandardChart::Skr03, "owner")
            .await
            .unwrap(),
        ImportOutcome::OtherChart(StandardChart::Skr04)
    );
    let (_, total) = accounts
        .list(&AccountFilter::default(), 1, 0)
        .await
        .unwrap();
    assert_eq!(total, StandardChart::Skr04.accounts().len() as u64);
}

#[tokio::test]
async fn existing_accounts_are_kept_when_a_chart_is_imported() {
    let db = TestDb::start().await;
    let accounts = Accounts::new(db.pool.clone());
    accounts
        .create("1200", "Girokonto", AccountType::Asset, "owner")
        .await
        .unwrap()
        .expect("created");
    let outcome = accounts
        .import_standard(StandardChart::Skr03, "owner")
        .await
        .unwrap();
    let total = StandardChart::Skr03.accounts().len() as u64;
    assert_eq!(
        outcome,
        ImportOutcome::Imported {
            added: total - 1,
            skipped: 1
        }
    );
    let kept = accounts.get("1200").await.unwrap().unwrap();
    assert_eq!(kept.name, "Girokonto");
    assert_eq!(kept.chart, None);
}

#[tokio::test]
async fn accounts_are_created_updated_and_audited() {
    let db = TestDb::start().await;
    let accounts = Accounts::new(db.pool.clone());

    let created = accounts
        .create("12000", "Sparkasse", AccountType::Asset, "owner")
        .await
        .unwrap()
        .expect("created");
    assert_eq!(created.chart, None);
    assert_eq!(created.created_by, "owner");
    // The number is taken.
    assert!(
        accounts
            .create("12000", "Other", AccountType::Asset, "owner")
            .await
            .unwrap()
            .is_none()
    );

    let Updated::Account(updated) = accounts
        .update(
            "12000",
            &change("Sparkasse Giro", AccountType::Asset, false),
            "accountant",
        )
        .await
        .unwrap()
    else {
        panic!("account exists");
    };
    assert_eq!(updated.name, "Sparkasse Giro");
    assert!(!updated.active);
    assert_eq!(updated.updated_by, "accountant");
    assert_eq!(updated.created_by, "owner");

    // An unchanged update writes nothing.
    accounts
        .update(
            "12000",
            &change("Sparkasse Giro", AccountType::Asset, false),
            "owner",
        )
        .await
        .unwrap();
    assert_eq!(
        accounts
            .update("99999", &change("x", AccountType::Asset, true), "owner")
            .await
            .unwrap(),
        Updated::NotFound
    );

    let records = AuditLog::new(db.pool.clone())
        .read_after(0, 100)
        .await
        .unwrap();
    let actions: Vec<_> = records.iter().map(|r| r.action.as_str()).collect();
    assert_eq!(actions, ["account.created", "account.updated"]);
    assert_eq!(records[1].entity_id.as_deref(), Some("12000"));
    assert_eq!(records[1].payload["from"]["active"], true);
    assert_eq!(records[1].payload["to"]["active"], false);
}

#[tokio::test]
async fn the_list_filters_and_pages_by_number() {
    let db = TestDb::start().await;
    let accounts = Accounts::new(db.pool.clone());
    accounts
        .import_standard(StandardChart::Skr03, "owner")
        .await
        .unwrap();
    accounts
        .update("1200", &change("Bank", AccountType::Asset, false), "owner")
        .await
        .unwrap();

    let all = AccountFilter {
        include_inactive: true,
        ..AccountFilter::default()
    };
    let (items, total) = accounts.list(&all, 5, 0).await.unwrap();
    assert_eq!(total, StandardChart::Skr03.accounts().len() as u64);
    assert_eq!(items.len(), 5);
    let numbers: Vec<_> = items.iter().map(|a| a.number.clone()).collect();
    let mut sorted = numbers.clone();
    sorted.sort();
    assert_eq!(numbers, sorted);

    // Inactive accounts are hidden by default.
    let (_, active_total) = accounts
        .list(&AccountFilter::default(), 1, 0)
        .await
        .unwrap();
    assert_eq!(active_total, total - 1);

    let by_prefix = AccountFilter {
        search: Some("84".to_owned()),
        ..all.clone()
    };
    let (items, _) = accounts.list(&by_prefix, 100, 0).await.unwrap();
    assert!(items.iter().any(|a| a.number == "8400"));

    let by_name = AccountFilter {
        search: Some("BANK".to_owned()),
        account_type: Some(AccountType::Asset),
        ..all.clone()
    };
    let (items, _) = accounts.list(&by_name, 100, 0).await.unwrap();
    assert!(items.iter().any(|a| a.number == "1200"));
    assert!(items.iter().all(|a| a.account_type == "asset"));

    let wildcard = AccountFilter {
        search: Some("_".to_owned()),
        ..all
    };
    let (_, matches) = accounts.list(&wildcard, 1, 0).await.unwrap();
    assert_eq!(matches, 0);
}

#[tokio::test]
async fn accounts_cannot_be_deleted_or_renumbered() {
    let db = TestDb::start().await;
    let accounts = Accounts::new(db.pool.clone());
    accounts
        .create("1200", "Bank", AccountType::Asset, "owner")
        .await
        .unwrap();

    assert!(
        sqlx::query("DELETE FROM accounts WHERE number = '1200'")
            .execute(&db.pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE accounts SET number = '1201' WHERE number = '1200'")
            .execute(&db.pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE accounts SET chart = 'skr03' WHERE number = '1200'")
            .execute(&db.pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("TRUNCATE accounts")
            .execute(&db.pool)
            .await
            .is_err()
    );
    // The editable columns can be changed.
    sqlx::query("UPDATE accounts SET name = 'Girokonto' WHERE number = '1200'")
        .execute(&db.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn the_chart_can_be_reset_while_no_account_is_in_use() {
    let db = TestDb::start().await;
    let accounts = Accounts::new(db.pool.clone());
    accounts
        .import_standard(StandardChart::Skr04, "owner")
        .await
        .unwrap();
    accounts
        .create("12000", "Sparkasse", AccountType::Asset, "owner")
        .await
        .unwrap();
    let total = StandardChart::Skr04.accounts().len() as u64 + 1;

    assert_eq!(
        accounts.reset("owner").await.unwrap(),
        ResetOutcome::Deleted(total)
    );
    let (_, left) = accounts
        .list(&AccountFilter::default(), 1, 0)
        .await
        .unwrap();
    assert_eq!(left, 0);

    // The other standard chart can be imported now.
    assert!(matches!(
        accounts
            .import_standard(StandardChart::Skr03, "owner")
            .await
            .unwrap(),
        ImportOutcome::Imported { skipped: 0, .. }
    ));

    // The reset is audited, a plain DELETE stays forbidden.
    let log = AuditLog::new(db.pool.clone())
        .read_after(0, 100)
        .await
        .unwrap();
    let reset = log
        .iter()
        .find(|record| record.action == "account.chart_reset")
        .unwrap();
    assert_eq!(reset.payload["deleted"], total);
    assert_eq!(reset.payload["charts"], serde_json::json!(["skr04"]));
    assert!(
        sqlx::query("DELETE FROM accounts")
            .execute(&db.pool)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_reset_is_refused_while_accounts_are_in_use() {
    let db = TestDb::start().await;
    let accounts = Accounts::new(db.pool.clone());
    accounts
        .create("1200", "Bank", AccountType::Asset, "owner")
        .await
        .unwrap();
    // Stands in for the postings of E06-02: they replace accounts_in_use() with a real check.
    sqlx::query("CREATE OR REPLACE FUNCTION accounts_in_use() RETURNS boolean LANGUAGE sql AS $$ SELECT true $$")
        .execute(&db.pool)
        .await
        .unwrap();

    assert_eq!(accounts.reset("owner").await.unwrap(), ResetOutcome::InUse);
    // The trigger refuses it even if the reset flag is set by someone else.
    let mut tx = db.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('fedifinance.account_reset', 'on', true)")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(
        sqlx::query("DELETE FROM accounts")
            .execute(&mut *tx)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_database_rejects_invalid_accounts() {
    let db = TestDb::start().await;
    for (number, name, kind) in [
        ("120", "Bank", "asset"),
        ("12a0", "Bank", "asset"),
        ("1200", "", "asset"),
        ("1200", "Bank", "unknown"),
    ] {
        let result = sqlx::query(
            "INSERT INTO accounts (number, name, account_type, created_by, updated_by) \
             VALUES ($1, $2, $3, 'x', 'x')",
        )
        .bind(number)
        .bind(name)
        .bind(kind)
        .execute(&db.pool)
        .await;
        assert!(result.is_err(), "{number} {name:?} {kind}");
    }
}
