//! The journal and the classification rules (E06-02) against a real PostgreSQL (Testcontainers, Docker must be
//! running).

use fedifinance_domain::{
    accounts::{AccountType, StandardChart},
    classification::Subject,
    posting::{Line, Side, parse_date},
};
use fedifinance_infra::{
    accounts::{AccountChange, Accounts, ResetOutcome, Updated},
    audit::AuditLog,
    masterdata::{MasterData, Snapshot},
    posting_rules::{CreateRuleOutcome, DecideOutcome, Decision, PostingRules},
    postings::{EntryFilter, NewEntry, PostOutcome, Postings, StoredEntry},
    testing::TestDb,
};

async fn setup() -> (TestDb, Postings, PostingRules) {
    let db = TestDb::start().await;
    Accounts::new(db.pool.clone())
        .import_standard(StandardChart::Skr03, "owner")
        .await
        .unwrap();
    let postings = Postings::new(db.pool.clone());
    let rules = PostingRules::new(db.pool.clone());
    (db, postings, rules)
}

fn line(account: &str, side: Side, cents: i64) -> Line {
    Line {
        account: account.to_owned(),
        side,
        cents,
    }
}

/// An expense paid from the bank account 1200.
fn expense(date: &str, counterparty: &str, text: &str, account: &str) -> NewEntry {
    NewEntry {
        booking_date: parse_date(date).unwrap(),
        reference: "ER-1".to_owned(),
        text: text.to_owned(),
        counterparty: Some(counterparty.to_owned()),
        lines: vec![
            line(account, Side::Debit, 4_000),
            line("1200", Side::Credit, 4_000),
        ],
    }
}

async fn post(postings: &Postings, entry: &NewEntry) -> StoredEntry {
    match postings.post(entry, "owner").await.unwrap() {
        PostOutcome::Posted(posted) => *posted,
        PostOutcome::UnusableAccounts(accounts) => panic!("unusable {accounts:?}"),
    }
}

#[tokio::test]
async fn posting_waits_for_a_company_update_and_uses_its_fiscal_year() {
    let (db, postings, _) = setup().await;
    let company = MasterData::new(db.pool.clone());

    // Holds the company lock like a company update that is not committed yet.
    let mut update = db.pool.begin().await.unwrap();
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('company:00000000-0000-0000-0000-000000000000', 0))",
    )
    .execute(&mut *update)
    .await
    .unwrap();
    let pending = tokio::spawn({
        let postings = postings.clone();
        async move { post(&postings, &expense("2026-03-15", "Post", "Porto", "4910")).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!pending.is_finished(), "posting did not wait");
    sqlx::query(
        "INSERT INTO masterdata_versions (entity_type, entity_id, version, valid_from, changed_by, title, search, \
         archived, data) VALUES ('company', '00000000-0000-0000-0000-000000000000', 1, now(), 'owner', 'Acme', \
         'acme', false, '{\"fiscal_year_start_month\": 7}')",
    )
    .execute(&mut *update)
    .await
    .unwrap();
    update.commit().await.unwrap();

    let posted = pending.await.unwrap();
    assert_eq!((posted.header.fiscal_year, posted.header.period), (2025, 9));

    // The next company update knows that something is posted.
    company
        .update_company::<fedifinance_infra::InfraError, _>("owner", |current, posted| {
            assert!(posted);
            Ok(Snapshot {
                title: "Acme".to_owned(),
                search: "acme".to_owned(),
                archived: false,
                data: current.unwrap().data.clone(),
            })
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn entries_are_numbered_per_fiscal_year_without_gaps() {
    let (db, postings, _) = setup().await;
    let first = post(&postings, &expense("2026-03-31", "Post", "Porto", "4910")).await;
    assert_eq!(
        (
            first.header.fiscal_year,
            first.header.period,
            first.header.number
        ),
        (2026, 3, 1)
    );
    assert_eq!(first.lines.len(), 2);
    assert_eq!(first.lines[1].account_name, "Bank");

    // A refused entry uses no number.
    assert!(matches!(
        postings
            .post(&expense("2026-04-01", "Post", "Porto", "9999"), "owner")
            .await
            .unwrap(),
        PostOutcome::UnusableAccounts(accounts) if accounts == ["9999"]
    ));

    // Concurrent postings get consecutive numbers.
    let tasks: Vec<_> = (0..8)
        .map(|_| {
            let postings = postings.clone();
            tokio::spawn(async move {
                post(&postings, &expense("2026-04-01", "Post", "Porto", "4910"))
                    .await
                    .header
                    .number
            })
        })
        .collect();
    let mut numbers = Vec::new();
    for task in tasks {
        numbers.push(task.await.unwrap());
    }
    numbers.sort_unstable();
    assert_eq!(numbers, (2..=9).collect::<Vec<_>>());

    let next_year = post(&postings, &expense("2027-01-02", "Post", "Porto", "4910")).await;
    assert_eq!(next_year.header.number, 1);

    let filter = EntryFilter {
        fiscal_year: Some(2026),
        period: Some(3),
        account: Some("4910".to_owned()),
    };
    let (items, total) = postings.list(&filter, 10, 0).await.unwrap();
    assert_eq!((items.len(), total), (1, 1));
    assert_eq!(items[0].header.id, first.header.id);
    let (items, total) = postings.list(&EntryFilter::default(), 2, 0).await.unwrap();
    assert_eq!(total, 10);
    assert_eq!(items[0].header.fiscal_year, 2027);
    assert_eq!(items[1].header.number, 9);

    let records = AuditLog::new(db.pool.clone())
        .read_after(0, 100)
        .await
        .unwrap();
    let audited = records
        .iter()
        .find(|r| r.entity_id == Some(first.header.id.to_string()))
        .unwrap();
    assert_eq!(audited.action, "posting.created");
    assert_eq!(audited.payload["lines"][0]["amount"], "40.00");
    assert!(AuditLog::new(db.pool.clone()).verify().await.is_ok());
}

#[tokio::test]
async fn the_database_keeps_the_journal_balanced_and_immutable() {
    let (db, postings, _) = setup().await;
    let posted = post(&postings, &expense("2026-03-31", "Post", "Porto", "4910")).await;
    let id = posted.header.id;

    for sql in [
        "UPDATE journal_entries SET text = 'x'",
        "DELETE FROM journal_entries",
        "UPDATE journal_lines SET amount_cents = 1",
        "DELETE FROM journal_lines",
        "TRUNCATE journal_lines",
        "TRUNCATE journal_entries CASCADE",
    ] {
        assert!(sqlx::query(sql).execute(&db.pool).await.is_err(), "{sql}");
    }

    // Lines cannot be added to an existing entry, not even balanced ones.
    let mut tx = db.pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO journal_lines (entry_id, position, account, side, amount_cents) \
         VALUES ($1, 3, '4910', 'debit', 1), ($1, 4, '1200', 'credit', 1)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await
    .unwrap();
    assert!(tx.commit().await.is_err());

    // Neither an unbalanced entry nor one without lines can be committed.
    for lines in [
        "($1, 1, '4910', 'debit', 100), ($1, 2, '1200', 'credit', 99)",
        "",
    ] {
        let mut tx = db.pool.begin().await.unwrap();
        let id = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO journal_entries (id, fiscal_year, period, number, booking_date, reference, text, \
             line_count, main_debit, main_credit, words, created_by) \
             VALUES ($1, 2026, 3, 99, '2026-03-31', 'r', 't', 2, '4910', '1200', '{}', 'x')",
        )
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
        match lines {
            "" => {}
            _ => {
                sqlx::query(
                    "INSERT INTO journal_lines (entry_id, position, account, side, amount_cents) \
                     VALUES ($1, 1, '4910', 'debit', 100), ($1, 2, '1200', 'credit', 99)",
                )
                .bind(id)
                .execute(&mut *tx)
                .await
                .unwrap();
            }
        }
        assert!(tx.commit().await.is_err(), "{lines:?}");
    }
    let (_, total) = postings.list(&EntryFilter::default(), 1, 0).await.unwrap();
    assert_eq!(total, 1);
}

#[tokio::test]
async fn posted_accounts_keep_their_type_and_the_chart_cannot_be_reset() {
    let (db, postings, rules) = setup().await;
    let accounts = Accounts::new(db.pool.clone());
    // Rules without postings are deleted together with the chart.
    let created = rules
        .create("porto", "4910", "1200", "owner")
        .await
        .unwrap();
    assert!(matches!(created, CreateRuleOutcome::Created(_)));
    assert!(matches!(
        accounts.reset("owner").await.unwrap(),
        ResetOutcome::Deleted(_)
    ));
    let (_, total) = rules.list(None, 1, 0).await.unwrap();
    assert_eq!(total, 0);
    accounts
        .import_standard(StandardChart::Skr03, "owner")
        .await
        .unwrap();

    post(&postings, &expense("2026-03-31", "Post", "Porto", "4910")).await;
    assert_eq!(accounts.reset("owner").await.unwrap(), ResetOutcome::InUse);

    let mut change = AccountChange {
        name: "Porto".to_owned(),
        account_type: AccountType::Asset,
        active: true,
    };
    assert_eq!(
        accounts.update("4910", &change, "owner").await.unwrap(),
        Updated::TypeLocked
    );
    assert!(
        sqlx::query("UPDATE accounts SET account_type = 'asset' WHERE number = '4910'")
            .execute(&db.pool)
            .await
            .is_err()
    );
    // Renaming and deactivating stay possible, and an inactive account takes no postings.
    change.account_type = AccountType::Expense;
    change.active = false;
    assert!(matches!(
        accounts.update("4910", &change, "owner").await.unwrap(),
        Updated::Account(_)
    ));
    assert!(matches!(
        postings
            .post(&expense("2026-03-31", "Post", "Porto", "4910"), "owner")
            .await
            .unwrap(),
        PostOutcome::UnusableAccounts(_)
    ));
}

/// Posts and lets the model learn, as the API does.
async fn book(postings: &Postings, rules: &PostingRules, account: &str) -> StoredEntry {
    let entry = expense("2026-05-01", "Deutsche Telekom AG", "Mobilfunk", account);
    let posted = post(postings, &entry).await;
    rules.learn(posted.header.id, "system").await.unwrap();
    posted
}

#[tokio::test]
async fn rules_are_proposed_from_bookings_and_apply_after_approval() {
    let (db, postings, rules) = setup().await;
    let subject = Subject::new(Some("Deutsche Telekom"), "Mobilfunk");
    for _ in 0..3 {
        let posted = book(&postings, &rules, "4920").await;
        assert_eq!(posted.header.rule_id, None);
    }
    let (items, total) = rules.list(Some("proposed"), 10, 0).await.unwrap();
    assert_eq!(total, 1);
    let proposal = &items[0];
    assert_eq!(proposal.pattern, "deutsche telekom");
    assert_eq!(
        (
            proposal.debit_account.as_str(),
            proposal.credit_account.as_str()
        ),
        ("4920", "1200")
    );
    assert_eq!((proposal.support, proposal.total), (3, 3));
    assert_eq!(proposal.origin, "learned");
    // A proposal classifies nothing.
    assert!(rules.matching(&subject).await.unwrap().is_none());

    let DecideOutcome::Decided(approved) = rules
        .decide(proposal.id, Decision::Approve, "accountant")
        .await
        .unwrap()
    else {
        panic!("approved");
    };
    assert_eq!(approved.status, "active");
    assert_eq!(approved.decided_by.as_deref(), Some("accountant"));
    assert_eq!(
        rules.matching(&subject).await.unwrap().map(|r| r.id),
        Some(approved.id)
    );
    assert!(matches!(
        rules
            .decide(approved.id, Decision::Reject, "owner")
            .await
            .unwrap(),
        DecideOutcome::WrongStatus(status) if status == "active"
    ));

    // Following the rule is recorded. Corrections propose a replacement once they are 80 % of the bookings since the
    // approval.
    let followed = book(&postings, &rules, "4920").await;
    assert_eq!(followed.header.rule_id, Some(approved.id));
    assert_eq!(followed.header.rule_followed, Some(true));
    for i in 1..=4 {
        let corrected = book(&postings, &rules, "4930").await;
        assert_eq!(corrected.header.rule_followed, Some(false));
        let (_, open) = rules.list(Some("proposed"), 10, 0).await.unwrap();
        assert_eq!(open > 0, i == 4, "correction {i}");
    }
    let (items, _) = rules.list(Some("proposed"), 10, 0).await.unwrap();
    let replacement = items
        .iter()
        .find(|r| r.pattern == "deutsche telekom")
        .expect("replacement proposed");
    assert_eq!(replacement.debit_account, "4930");
    assert_eq!(replacement.replaces, Some(approved.id));
    let used = rules.get(approved.id).await.unwrap().unwrap();
    assert_eq!((used.applied, used.corrected), (1, 4));

    rules
        .decide(replacement.id, Decision::Approve, "accountant")
        .await
        .unwrap();
    assert_eq!(
        rules.get(approved.id).await.unwrap().unwrap().status,
        "retired"
    );
    assert_eq!(
        rules.matching(&subject).await.unwrap().map(|r| r.id),
        Some(replacement.id)
    );

    let actions: Vec<String> = AuditLog::new(db.pool.clone())
        .read_after(0, 100)
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.action.starts_with("posting_rule."))
        .map(|r| r.action)
        .collect();
    assert_eq!(
        actions,
        [
            "posting_rule.proposed",
            "posting_rule.approved",
            "posting_rule.proposed",
            "posting_rule.retired",
            "posting_rule.approved",
        ]
    );
}

#[tokio::test]
async fn rejected_proposals_stay_rejected_and_rules_are_unique() {
    let (db, postings, rules) = setup().await;
    for _ in 0..3 {
        book(&postings, &rules, "4920").await;
    }
    let (items, _) = rules.list(Some("proposed"), 10, 0).await.unwrap();
    rules
        .decide(items[0].id, Decision::Reject, "owner")
        .await
        .unwrap();
    book(&postings, &rules, "4920").await;
    let (_, proposed) = rules.list(Some("proposed"), 10, 0).await.unwrap();
    assert_eq!(proposed, 0);

    let CreateRuleOutcome::Created(manual) = rules
        .create("telekom", "4920", "1200", "owner")
        .await
        .unwrap()
    else {
        panic!("created");
    };
    assert_eq!(manual.status, "active");
    assert!(matches!(
        rules
            .create("telekom", "4930", "1200", "owner")
            .await
            .unwrap(),
        CreateRuleOutcome::Exists
    ));
    assert!(matches!(
        rules.create("porto", "9999", "1200", "owner").await.unwrap(),
        CreateRuleOutcome::UnusableAccounts(accounts) if accounts == ["9999"]
    ));

    // The content of a rule cannot change, only its status.
    assert!(
        sqlx::query("UPDATE posting_rules SET debit_account = '4930' WHERE id = $1")
            .bind(manual.id)
            .execute(&db.pool)
            .await
            .is_err()
    );
    rules
        .decide(manual.id, Decision::Retire, "owner")
        .await
        .unwrap();
    assert!(
        sqlx::query("UPDATE posting_rules SET status = 'active' WHERE id = $1")
            .bind(manual.id)
            .execute(&db.pool)
            .await
            .is_err()
    );
}
