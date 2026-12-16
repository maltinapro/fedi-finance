use fedifinance_infra::{
    federation_documents::{FederationDocuments, NewDocument, NewFile, NewStatus},
    testing::TestDb,
};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

fn document(direction: &str, object_id: &str) -> NewDocument {
    NewDocument {
        id: Uuid::new_v4(),
        direction: direction.to_owned(),
        partner_domain: "acme.example".to_owned(),
        partner_actor: "https://acme.example/actor".to_owned(),
        object_id: object_id.to_owned(),
        invoice_number: "RE-1".to_owned(),
        issue_date: "2026-12-15".to_owned(),
        currency: "EUR".to_owned(),
        gross_total: "119.00".to_owned(),
        invoice: json!({"type": "Invoice"}),
        state: if direction == "outgoing" {
            "pending"
        } else {
            "draft"
        }
        .to_owned(),
        files: vec![
            NewFile {
                role: "pdf".to_owned(),
                media_type: "application/pdf".to_owned(),
                name: Some("RE-1.pdf".to_owned()),
                sha256: "a".repeat(64),
                size: 12,
                storage_key: "documents/x/0".to_owned(),
            },
            NewFile {
                role: "xml".to_owned(),
                media_type: "application/xml".to_owned(),
                name: None,
                sha256: "b".repeat(64),
                size: 3,
                storage_key: "documents/x/1".to_owned(),
            },
        ],
    }
}

fn status(id: &str, code: &str, published: OffsetDateTime) -> NewStatus {
    NewStatus {
        status_id: id.to_owned(),
        direction: "received".to_owned(),
        status: code.to_owned(),
        reason: None,
        payment_date: None,
        paid_amount: None,
        payment_reference: None,
        published,
        delivered: true,
    }
}

#[tokio::test]
async fn a_document_is_stored_once_with_its_files() {
    let db = TestDb::start().await;
    let documents = FederationDocuments::new(db.pool.clone());
    let incoming = document("incoming", "https://acme.example/invoices/1");

    assert!(documents.insert(&incoming).await.unwrap());
    // The same invoice again, and a delivery in the other direction with the same id.
    assert!(
        !documents
            .insert(&document("incoming", "https://acme.example/invoices/1"))
            .await
            .unwrap()
    );
    assert!(
        documents
            .insert(&document("outgoing", "https://acme.example/invoices/1"))
            .await
            .unwrap()
    );

    let stored = documents.get(incoming.id).await.unwrap().expect("stored");
    assert_eq!(
        (stored.state.as_str(), stored.status.clone()),
        ("draft", None)
    );
    let files = documents.files(incoming.id).await.unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(
        documents
            .file(incoming.id, 1)
            .await
            .unwrap()
            .unwrap()
            .media_type,
        "application/xml"
    );
    assert!(documents.file(incoming.id, 2).await.unwrap().is_none());
    assert_eq!(
        documents
            .find("incoming", &incoming.object_id)
            .await
            .unwrap()
            .unwrap()
            .id,
        incoming.id
    );

    let (items, total) = documents.list(Some("incoming"), 10, 0).await.unwrap();
    assert_eq!((items.len(), total), (1, 1));
    let (_, all) = documents.list(None, 10, 0).await.unwrap();
    assert_eq!(all, 2);
}

#[tokio::test]
async fn the_delivery_of_an_outgoing_invoice_is_recorded() {
    let db = TestDb::start().await;
    let documents = FederationDocuments::new(db.pool.clone());
    let outgoing = document("outgoing", "https://f1.example/invoices/1");
    documents.insert(&outgoing).await.unwrap();

    documents
        .set_delivery(outgoing.id, "failed", Some("partner unreachable"))
        .await
        .unwrap();
    let failed = documents.get(outgoing.id).await.unwrap().unwrap();
    assert_eq!(failed.state, "failed");
    assert_eq!(
        failed.delivery_error.as_deref(),
        Some("partner unreachable")
    );

    documents
        .set_delivery(outgoing.id, "delivered", None)
        .await
        .unwrap();
    let delivered = documents.get(outgoing.id).await.unwrap().unwrap();
    assert_eq!(
        (delivered.state.as_str(), delivered.delivery_error),
        ("delivered", None)
    );
}

#[tokio::test]
async fn only_a_newer_report_becomes_the_current_status_and_a_final_one_stays() {
    let db = TestDb::start().await;
    let documents = FederationDocuments::new(db.pool.clone());
    let outgoing = document("outgoing", "https://f1.example/invoices/2");
    documents.insert(&outgoing).await.unwrap();
    let now = OffsetDateTime::now_utc();

    let first = documents
        .record_status(outgoing.id, &status("s1", "received", now))
        .await
        .unwrap();
    assert!(first.stored && first.current);

    // The same report again changes nothing.
    let again = documents
        .record_status(outgoing.id, &status("s1", "received", now))
        .await
        .unwrap();
    assert!(!again.stored && !again.current);

    // A report that was published earlier arrives late: kept, but not current.
    let late = documents
        .record_status(
            outgoing.id,
            &status("s0", "in_process", now - Duration::minutes(5)),
        )
        .await
        .unwrap();
    assert!(late.stored && !late.current);
    assert_eq!(
        documents
            .get(outgoing.id)
            .await
            .unwrap()
            .unwrap()
            .status
            .as_deref(),
        Some("received")
    );

    let paid = documents
        .record_status(
            outgoing.id,
            &status("s2", "paid", now + Duration::minutes(5)),
        )
        .await
        .unwrap();
    assert!(paid.current);

    // Nothing replaces a final status, however new it is.
    let after = documents
        .record_status(
            outgoing.id,
            &status("s3", "accepted", now + Duration::minutes(10)),
        )
        .await
        .unwrap();
    assert!(after.stored && !after.current);
    assert_eq!(
        documents
            .get(outgoing.id)
            .await
            .unwrap()
            .unwrap()
            .status
            .as_deref(),
        Some("paid")
    );

    let history: Vec<String> = documents
        .statuses(outgoing.id)
        .await
        .unwrap()
        .into_iter()
        .map(|status| status.status_id)
        .collect();
    assert_eq!(history, ["s0", "s1", "s2", "s3"]);

    // An unknown document has no reports.
    let unknown = documents
        .record_status(Uuid::new_v4(), &status("s9", "received", now))
        .await
        .unwrap();
    assert!(!unknown.stored);
}
