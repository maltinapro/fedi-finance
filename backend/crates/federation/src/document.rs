//! Documents between instances (E05-08): the rules for `ff:Invoice` and `ff:InvoiceStatus` without I/O.
//!
//! A received document is checked here before anything is stored or fetched: who it is from and to, that its URLs lie on
//! the origin of the sender (so nobody can make this instance fetch other servers), the limits of the schema
//! (`docs/ns/v1/schema/invoice.schema.json`, `invoice-status.schema.json`) and that the PDF is there. Calculations are not
//! checked (the schema checks the form, E06-06 the content). The status of a delivery follows the rules of
//! [`InvoiceStatus::may_follow`].
//!
//! ```text
//!                 ┌─► in_process ◄─► under_query ─┐
//!   (none) ─► received ─┼─► conditionally_accepted ─┼─► accepted ─► paid (final)
//!      │              └─────────────────────────────┴─► rejected (final)
//!      └─► rejected  (the invoice was refused on arrival, e.g. a checksum does not match)
//! ```

use serde_json::{Map, Value};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    Error,
    actor::{ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT},
    domain::is_on_origin,
};

/// Most attachments of an invoice.
pub const MAX_ATTACHMENTS: usize = 10;
/// Largest attachment in bytes. The recipient reads at most this much of an attachment.
pub const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
/// Largest sum of all attachments of one invoice in bytes. The recipient fetches all of them, so this bounds what
/// one `Create` makes it download and store.
pub const MAX_TOTAL_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
/// Most lines of an invoice.
pub const MAX_LINES: usize = 1000;
/// Longest URL.
pub const MAX_URL_LEN: usize = 2048;
const MAX_TEXT: usize = 1000;
const MAX_NUMBER: usize = 100;
const MAX_REFERENCE: usize = 140;

fn invalid<T>(what: &str, reason: &str) -> Result<T, Error> {
    Err(Error::InvalidDocument(format!("{what}: {reason}")))
}

/// How far a delivered invoice has come at the recipient (`ff:InvoiceStatus`, `docs/vocabulary.md` 3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceStatus {
    /// Receipt confirmed, the attachments were checked (Peppol `AB`).
    Received,
    /// In process (`IP`).
    InProcess,
    /// Query to the issuer (`UQ`).
    UnderQuery,
    /// Accepted under conditions (`CA`).
    ConditionallyAccepted,
    /// Accepted, released for payment (`AP`).
    Accepted,
    /// Rejected (`RE`), final.
    Rejected,
    /// Paid (`PD`), final.
    Paid,
}

impl InvoiceStatus {
    pub const ALL: [InvoiceStatus; 7] = [
        InvoiceStatus::Received,
        InvoiceStatus::InProcess,
        InvoiceStatus::UnderQuery,
        InvoiceStatus::ConditionallyAccepted,
        InvoiceStatus::Accepted,
        InvoiceStatus::Rejected,
        InvoiceStatus::Paid,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            InvoiceStatus::Received => "received",
            InvoiceStatus::InProcess => "in_process",
            InvoiceStatus::UnderQuery => "under_query",
            InvoiceStatus::ConditionallyAccepted => "conditionally_accepted",
            InvoiceStatus::Accepted => "accepted",
            InvoiceStatus::Rejected => "rejected",
            InvoiceStatus::Paid => "paid",
        }
    }

    /// Parses the code of a status; `None` for an unknown one (readers ignore those, `docs/vocabulary.md` 6).
    pub fn parse(code: &str) -> Option<InvoiceStatus> {
        Self::ALL.into_iter().find(|status| status.as_str() == code)
    }

    /// `rejected` and `paid` end the delivery: nothing follows.
    pub const fn is_final(self) -> bool {
        matches!(self, InvoiceStatus::Rejected | InvoiceStatus::Paid)
    }

    /// The statuses that have to give a reason.
    pub const fn needs_reason(self) -> bool {
        matches!(
            self,
            InvoiceStatus::Rejected
                | InvoiceStatus::UnderQuery
                | InvoiceStatus::ConditionallyAccepted
        )
    }

    /// Whether a recipient may report `self` after `current` (`None`: nothing was reported yet). The first report is
    /// `received` (the invoice arrived and its attachments are fine) or `rejected` (it was refused on arrival). After
    /// that every status but `received` may follow, as long as the delivery is not over (`rejected`, `paid`) and the
    /// status really changes.
    pub fn may_follow(self, current: Option<InvoiceStatus>) -> bool {
        match current {
            None => matches!(self, InvoiceStatus::Received | InvoiceStatus::Rejected),
            Some(current) => {
                !current.is_final() && self != InvoiceStatus::Received && self != current
            }
        }
    }
}

/// An attachment of an invoice as announced in the invoice; the recipient fetches it and checks size and checksum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub url: String,
    pub media_type: String,
    /// `pdf`, `xml` or `other`.
    pub role: String,
    /// SHA-256 of the content, lower-case hex.
    pub sha256: String,
    pub size: u64,
    pub name: Option<String>,
}

/// Who a document comes from and to: an object has to be `attributedTo` the sender, addressed to exactly the
/// recipient, and its own URLs lie on the origin of the sender.
#[derive(Debug, Clone, Copy)]
pub struct Route<'a> {
    pub sender_actor: &'a str,
    /// `https://f1.com`
    pub sender_origin: &'a str,
    pub recipient_actor: &'a str,
}

/// What an instance needs to know of a valid invoice; the full object is stored as received.
#[derive(Debug, Clone, PartialEq)]
pub struct InvoiceSummary {
    pub id: String,
    pub invoice_number: String,
    pub issue_date: String,
    pub currency: String,
    pub gross_total: String,
    pub published: OffsetDateTime,
    pub attachments: Vec<Attachment>,
}

/// A valid status report.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusSummary {
    pub id: String,
    pub invoice: String,
    pub invoice_number: String,
    pub status: InvoiceStatus,
    pub reason: Option<String>,
    pub payment_date: Option<String>,
    pub paid_amount: Option<String>,
    pub payment_reference: Option<String>,
    pub published: OffsetDateTime,
}

/// Checks an `ff:Invoice` received from (or about to be sent by) `route.sender_actor`.
pub fn parse_invoice(object: &Value, route: &Route<'_>) -> Result<InvoiceSummary, Error> {
    const WHAT: &str = "invoice";
    let invoice = object_of(object, WHAT)?;
    header(invoice, WHAT, "Invoice", route)?;
    let id = url_on(invoice, "id", WHAT, route.sender_origin)?;
    let published = datetime(invoice, "published", WHAT)?;
    for party in ["seller", "buyer"] {
        let value = invoice
            .get(party)
            .and_then(Value::as_object)
            .filter(|party| party.get("name").is_some_and(|name| text_ok(name, 1)));
        if value.is_none() {
            return invalid(WHAT, &format!("`{party}` needs a name"));
        }
    }
    let invoice_number = string(invoice, "invoiceNumber", WHAT, 1, MAX_NUMBER)?;
    let issue_date = date(invoice, "issueDate", WHAT)?;
    optional_date(invoice, "dueDate", WHAT)?;
    let delivery_date = optional_date(invoice, "deliveryDate", WHAT)?;
    let start = optional_date(invoice, "deliveryStart", WHAT)?;
    let end = optional_date(invoice, "deliveryEnd", WHAT)?;
    if delivery_date.is_none() && (start.is_none() || end.is_none()) {
        return invalid(
            WHAT,
            "`deliveryDate` or `deliveryStart` and `deliveryEnd` are required",
        );
    }
    let currency = string(invoice, "currency", WHAT, 3, 3)?;
    if !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
        return invalid(WHAT, "`currency` must be an ISO 4217 code");
    }
    match invoice.get("vatScheme").and_then(Value::as_str) {
        Some("regular" | "small_business") => {}
        _ => return invalid(WHAT, "`vatScheme` must be `regular` or `small_business`"),
    }
    lines(invoice)?;
    for field in ["netTotal", "taxTotal"] {
        amount_of(invoice, field, WHAT)?;
    }
    let gross_total = amount_of(invoice, "grossTotal", WHAT)?;
    if let Some(due) = invoice.get("amountDue")
        && !due.as_str().is_some_and(is_amount)
    {
        return invalid(WHAT, "`amountDue` must be a decimal string");
    }
    Ok(InvoiceSummary {
        id,
        invoice_number,
        issue_date,
        currency,
        gross_total,
        published,
        attachments: attachments(invoice, route.sender_origin)?,
    })
}

/// Checks an `ff:InvoiceStatus` received from (or about to be sent by) `route.sender_actor`.
pub fn parse_status(object: &Value, route: &Route<'_>) -> Result<StatusSummary, Error> {
    const WHAT: &str = "invoice status";
    let report = object_of(object, WHAT)?;
    header(report, WHAT, "InvoiceStatus", route)?;
    let id = url_on(report, "id", WHAT, route.sender_origin)?;
    let published = datetime(report, "published", WHAT)?;
    let invoice = string(report, "invoice", WHAT, 1, MAX_URL_LEN)?;
    let invoice_number = string(report, "invoiceNumber", WHAT, 1, MAX_NUMBER)?;
    let code = string(report, "status", WHAT, 1, 64)?;
    let Some(status) = InvoiceStatus::parse(&code) else {
        return invalid(WHAT, &format!("unknown status `{code}`"));
    };
    let reason = optional_string(report, "reason", WHAT, 1, MAX_TEXT)?;
    if status.needs_reason() && reason.is_none() {
        return invalid(WHAT, &format!("`{code}` needs a `reason`"));
    }
    let payment_date = optional_date(report, "paymentDate", WHAT)?;
    if status == InvoiceStatus::Paid && payment_date.is_none() {
        return invalid(WHAT, "`paid` needs a `paymentDate`");
    }
    let paid_amount = match report.get("paidAmount") {
        None => None,
        Some(value) if value.as_str().is_some_and(is_amount) => value.as_str().map(str::to_owned),
        Some(_) => return invalid(WHAT, "`paidAmount` must be a decimal string"),
    };
    let payment_reference = optional_string(report, "paymentReference", WHAT, 1, MAX_REFERENCE)?;
    Ok(StatusSummary {
        id,
        invoice,
        invoice_number,
        status,
        reason,
        payment_date,
        paid_amount,
        payment_reference,
        published,
    })
}

fn object_of<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>, Error> {
    value
        .as_object()
        .map_or_else(|| invalid(what, "not a JSON object"), Ok)
}

/// `@context`, `type`, `attributedTo` and `to`, which every document has.
fn header(
    object: &Map<String, Value>,
    what: &str,
    kind: &str,
    route: &Route<'_>,
) -> Result<(), Error> {
    if let Some(context) = object.get("@context") {
        let fixed = serde_json::json!([ACTIVITYSTREAMS_CONTEXT, FEDIFINANCE_CONTEXT]);
        if *context != fixed {
            return invalid(what, "`@context` must be the fixed FediFinance context");
        }
    }
    if object.get("type").and_then(Value::as_str) != Some(kind) {
        return invalid(what, &format!("`type` must be `{kind}`"));
    }
    if object.get("attributedTo").and_then(Value::as_str) != Some(route.sender_actor) {
        return invalid(what, "`attributedTo` must be the actor of the sender");
    }
    let to = object.get("to").and_then(Value::as_array);
    match to.map(Vec::as_slice) {
        Some([recipient]) if recipient.as_str() == Some(route.recipient_actor) => Ok(()),
        _ => invalid(
            what,
            "`to` must be the actor of the recipient and nobody else",
        ),
    }
}

fn lines(invoice: &Map<String, Value>) -> Result<(), Error> {
    const WHAT: &str = "invoice";
    let lines = invoice
        .get("lines")
        .and_then(Value::as_array)
        .filter(|lines| !lines.is_empty() && lines.len() <= MAX_LINES);
    let Some(lines) = lines else {
        return invalid(WHAT, &format!("`lines` needs 1 to {MAX_LINES} entries"));
    };
    for line in lines {
        let line = object_of(line, "invoice line")?;
        string(line, "description", "invoice line", 1, MAX_TEXT)?;
        for field in ["quantity", "unitPrice", "netAmount"] {
            amount_of(line, field, "invoice line")?;
        }
        match line.get("taxCategory").and_then(Value::as_str) {
            Some("standard" | "exempt" | "reverse-charge" | "intra-community" | "export") => {}
            _ => return invalid("invoice line", "unknown `taxCategory`"),
        }
        if !line
            .get("taxRate")
            .and_then(Value::as_str)
            .is_some_and(is_percent)
        {
            return invalid("invoice line", "`taxRate` must be a percentage string");
        }
    }
    Ok(())
}

fn attachments(invoice: &Map<String, Value>, origin: &str) -> Result<Vec<Attachment>, Error> {
    const WHAT: &str = "attachment";
    let list = invoice
        .get("attachment")
        .and_then(Value::as_array)
        .filter(|list| !list.is_empty() && list.len() <= MAX_ATTACHMENTS);
    let Some(list) = list else {
        return invalid(
            WHAT,
            &format!("`attachment` needs 1 to {MAX_ATTACHMENTS} entries"),
        );
    };
    let mut attachments = Vec::with_capacity(list.len());
    for entry in list {
        let entry = object_of(entry, WHAT)?;
        let media_type = string(entry, "mediaType", WHAT, 3, 127)?;
        if !is_media_type(&media_type) {
            return invalid(WHAT, "`mediaType` is not a media type");
        }
        let role = string(entry, "role", WHAT, 1, 16)?;
        if !matches!(role.as_str(), "pdf" | "xml" | "other") {
            return invalid(WHAT, "`role` must be `pdf`, `xml` or `other`");
        }
        let sha256 = string(entry, "sha256", WHAT, 64, 64)?;
        if !sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return invalid(WHAT, "`sha256` must be lower-case hex");
        }
        let size = entry
            .get("size")
            .and_then(Value::as_u64)
            .filter(|size| *size <= MAX_ATTACHMENT_BYTES);
        let Some(size) = size else {
            return invalid(
                WHAT,
                &format!("`size` must be at most {MAX_ATTACHMENT_BYTES} bytes"),
            );
        };
        attachments.push(Attachment {
            url: url_on(entry, "url", WHAT, origin)?,
            media_type,
            role,
            sha256,
            size,
            name: optional_string(entry, "name", WHAT, 1, 255)?,
        });
    }
    if attachments
        .iter()
        .map(|attachment| attachment.size)
        .sum::<u64>()
        > MAX_TOTAL_ATTACHMENT_BYTES
    {
        return invalid(
            WHAT,
            &format!("the attachments must be at most {MAX_TOTAL_ATTACHMENT_BYTES} bytes in total"),
        );
    }
    if !attachments
        .iter()
        .any(|attachment| attachment.role == "pdf")
    {
        return invalid(WHAT, "one attachment must be the `pdf`");
    }
    Ok(attachments)
}

fn text_ok(value: &Value, min: usize) -> bool {
    value
        .as_str()
        .is_some_and(|text| text.trim().chars().count() >= min && text.chars().count() <= MAX_TEXT)
}

fn string(
    object: &Map<String, Value>,
    field: &str,
    what: &str,
    min: usize,
    max: usize,
) -> Result<String, Error> {
    match object.get(field).and_then(Value::as_str) {
        Some(text) if (min..=max).contains(&text.chars().count()) && !text.trim().is_empty() => {
            Ok(text.to_owned())
        }
        _ => invalid(
            what,
            &format!("`{field}` is missing or not a text of {min} to {max} characters"),
        ),
    }
}

fn optional_string(
    object: &Map<String, Value>,
    field: &str,
    what: &str,
    min: usize,
    max: usize,
) -> Result<Option<String>, Error> {
    if object.contains_key(field) {
        string(object, field, what, min, max).map(Some)
    } else {
        Ok(None)
    }
}

/// A URL that lies on `origin`.
fn url_on(
    object: &Map<String, Value>,
    field: &str,
    what: &str,
    origin: &str,
) -> Result<String, Error> {
    let url = string(object, field, what, 1, MAX_URL_LEN)?;
    if !is_on_origin(&url, origin) || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return invalid(
            what,
            &format!("`{field}` must be a URL on the origin of the sender"),
        );
    }
    Ok(url)
}

fn datetime(object: &Map<String, Value>, field: &str, what: &str) -> Result<OffsetDateTime, Error> {
    object
        .get(field)
        .and_then(Value::as_str)
        .and_then(|text| OffsetDateTime::parse(text, &Rfc3339).ok())
        .map_or_else(
            || invalid(what, &format!("`{field}` must be an RFC 3339 timestamp")),
            Ok,
        )
}

fn date(object: &Map<String, Value>, field: &str, what: &str) -> Result<String, Error> {
    optional_date(object, field, what)?
        .map_or_else(|| invalid(what, &format!("`{field}` is required")), Ok)
}

fn optional_date(
    object: &Map<String, Value>,
    field: &str,
    what: &str,
) -> Result<Option<String>, Error> {
    match object.get(field) {
        None => Ok(None),
        Some(value) if value.as_str().is_some_and(is_date) => Ok(value.as_str().map(str::to_owned)),
        Some(_) => invalid(what, &format!("`{field}` must be a date (YYYY-MM-DD)")),
    }
}

fn amount_of(object: &Map<String, Value>, field: &str, what: &str) -> Result<String, Error> {
    match object.get(field).and_then(Value::as_str) {
        Some(amount) if is_amount(amount) => Ok(amount.to_owned()),
        _ => invalid(what, &format!("`{field}` must be a decimal string")),
    }
}

/// `YYYY-MM-DD` that exists in the calendar.
pub fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let number = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = text.get(range)?;
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (Some(year), Some(month), Some(day)) = (number(0..4), number(5..7), number(8..10)) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// `-?(0|[1-9][0-9]{0,11})(\.[0-9]{1,6})?`
pub fn is_amount(text: &str) -> bool {
    is_decimal(text.strip_prefix('-').unwrap_or(text), 12, 6)
}

/// `(0|[1-9][0-9]{0,2})(\.[0-9]{1,4})?`
fn is_percent(text: &str) -> bool {
    is_decimal(text, 3, 4)
}

fn is_decimal(text: &str, integer_digits: usize, fraction_digits: usize) -> bool {
    let (integer, fraction) = match text.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (text, None),
    };
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let integer_ok = !integer.is_empty()
        && integer.len() <= integer_digits
        && digits(integer)
        && (integer == "0" || !integer.starts_with('0'));
    let fraction_ok = fraction
        .is_none_or(|fraction| (1..=fraction_digits).contains(&fraction.len()) && digits(fraction));
    integer_ok && fraction_ok
}

/// `^[a-z]+/[a-z0-9.+-]+$`
pub fn is_media_type(text: &str) -> bool {
    text.split_once('/').is_some_and(|(kind, subtype)| {
        !kind.is_empty()
            && kind.bytes().all(|byte| byte.is_ascii_lowercase())
            && !subtype.is_empty()
            && subtype.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".+-".contains(&byte)
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ACME: &str = "https://acme.example/actor";
    const ACME_ORIGIN: &str = "https://acme.example";
    const BETA: &str = "https://beta.example/actor";
    const BETA_ORIGIN: &str = "https://beta.example";

    fn invoice_route() -> Route<'static> {
        Route {
            sender_actor: ACME,
            sender_origin: ACME_ORIGIN,
            recipient_actor: BETA,
        }
    }

    fn status_route() -> Route<'static> {
        Route {
            sender_actor: BETA,
            sender_origin: BETA_ORIGIN,
            recipient_actor: ACME,
        }
    }

    fn example_invoice() -> Value {
        let activity: Value = serde_json::from_str(include_str!(
            "../../../../docs/ns/v1/examples/create-invoice.json"
        ))
        .unwrap();
        activity["object"].clone()
    }

    #[test]
    fn the_documented_examples_are_valid() {
        let summary = parse_invoice(&example_invoice(), &invoice_route()).unwrap();
        assert_eq!(summary.invoice_number, "RE-2026-0043");
        assert_eq!(summary.gross_total, "595.00");
        assert_eq!(summary.attachments.len(), 1);
        assert_eq!(summary.attachments[0].role, "pdf");
        let standalone: Value =
            serde_json::from_str(include_str!("../../../../docs/ns/v1/examples/invoice.json"))
                .unwrap();
        let summary = parse_invoice(&standalone, &invoice_route()).unwrap();
        assert_eq!(summary.attachments.len(), 2);
        let status: Value = serde_json::from_str(include_str!(
            "../../../../docs/ns/v1/examples/invoice-status.json"
        ))
        .unwrap();
        let report = parse_status(&status, &status_route()).unwrap();
        assert_eq!(report.status, InvoiceStatus::Paid);
        assert_eq!(report.payment_date.as_deref(), Some("2026-12-20"));
    }

    fn broken(change: impl FnOnce(&mut Value)) -> Result<InvoiceSummary, Error> {
        let mut invoice = example_invoice();
        change(&mut invoice);
        parse_invoice(&invoice, &invoice_route())
    }

    #[test]
    fn an_invoice_must_be_from_the_sender_to_the_recipient() {
        for (name, change) in [
            (
                "issuer",
                Box::new(|v: &mut Value| v["attributedTo"] = json!(BETA))
                    as Box<dyn Fn(&mut Value)>,
            ),
            ("recipient", Box::new(|v| v["to"] = json!([ACME]))),
            (
                "two recipients",
                Box::new(|v| v["to"] = json!([BETA, ACME])),
            ),
            ("no recipient", Box::new(|v| v["to"] = json!([]))),
            ("type", Box::new(|v| v["type"] = json!("Note"))),
            (
                "context",
                Box::new(|v| v["@context"] = json!(["https://evil.example/ctx"])),
            ),
            (
                "foreign id",
                Box::new(|v| v["id"] = json!("https://beta.example/invoices/1")),
            ),
            (
                "prefix trick",
                Box::new(|v| v["id"] = json!("https://acme.example.evil.example/i/1")),
            ),
            ("not an object", Box::new(|v| *v = json!("text"))),
        ] {
            assert!(broken(change).is_err(), "{name}");
        }
    }

    #[test]
    fn the_form_of_an_invoice_is_checked() {
        for (name, change) in [
            (
                "number",
                Box::new(|v: &mut Value| v["invoiceNumber"] = json!("")) as Box<dyn Fn(&mut Value)>,
            ),
            ("date", Box::new(|v| v["issueDate"] = json!("2026-02-30"))),
            (
                "published",
                Box::new(|v| v["published"] = json!("yesterday")),
            ),
            ("currency", Box::new(|v| v["currency"] = json!("eur"))),
            ("vat scheme", Box::new(|v| v["vatScheme"] = json!("other"))),
            ("no lines", Box::new(|v| v["lines"] = json!([]))),
            ("number amount", Box::new(|v| v["grossTotal"] = json!(595))),
            ("amount format", Box::new(|v| v["netTotal"] = json!("1,5"))),
            (
                "no delivery",
                Box::new(|v| {
                    v.as_object_mut().unwrap().remove("deliveryDate");
                }),
            ),
            (
                "no seller name",
                Box::new(|v| v["seller"] = json!({"id": ACME})),
            ),
            (
                "line tax",
                Box::new(|v| v["lines"][0]["taxCategory"] = json!("magic")),
            ),
            (
                "line rate",
                Box::new(|v| v["lines"][0]["taxRate"] = json!("19%")),
            ),
        ] {
            assert!(broken(change).is_err(), "{name}");
        }
    }

    #[test]
    fn attachments_are_limited_and_stay_on_the_origin_of_the_sender() {
        for (name, change) in [
            (
                "foreign url",
                Box::new(|v: &mut Value| {
                    v["attachment"][0]["url"] = json!("https://evil.example/x.pdf");
                }) as Box<dyn Fn(&mut Value)>,
            ),
            (
                "checksum case",
                Box::new(|v| v["attachment"][0]["sha256"] = json!("A".repeat(64))),
            ),
            (
                "checksum length",
                Box::new(|v| v["attachment"][0]["sha256"] = json!("ab")),
            ),
            (
                "too large",
                Box::new(|v| v["attachment"][0]["size"] = json!(MAX_ATTACHMENT_BYTES + 1)),
            ),
            (
                "negative size",
                Box::new(|v| v["attachment"][0]["size"] = json!(-1)),
            ),
            (
                "role",
                Box::new(|v| v["attachment"][0]["role"] = json!("xml")),
            ),
            ("none", Box::new(|v| v["attachment"] = json!([]))),
            (
                "too many",
                Box::new(|v| {
                    let entry = v["attachment"][0].clone();
                    v["attachment"] = Value::Array(vec![entry; MAX_ATTACHMENTS + 1]);
                }),
            ),
            (
                "too large in total",
                Box::new(|v| {
                    let mut entry = v["attachment"][0].clone();
                    entry["size"] = json!(MAX_ATTACHMENT_BYTES);
                    v["attachment"] = Value::Array(vec![entry; 3]);
                }),
            ),
            (
                "media type",
                Box::new(|v| v["attachment"][0]["mediaType"] = json!("PDF")),
            ),
        ] {
            assert!(broken(change).is_err(), "{name}");
        }
    }

    fn report(change: impl FnOnce(&mut Value)) -> Result<StatusSummary, Error> {
        let mut status: Value = serde_json::from_str(include_str!(
            "../../../../docs/ns/v1/examples/invoice-status.json"
        ))
        .unwrap();
        change(&mut status);
        parse_status(&status, &status_route())
    }

    #[test]
    fn a_status_needs_what_its_code_requires() {
        assert!(report(|_| {}).is_ok());
        assert!(report(|v| v["status"] = json!("received")).is_ok());
        assert!(report(|v| v["status"] = json!("unheard_of")).is_err());
        assert!(report(|v| v["status"] = json!("rejected")).is_err());
        assert!(
            report(|v| {
                v["status"] = json!("rejected");
                v["reason"] = json!("wrong amount");
            })
            .is_ok()
        );
        assert!(
            report(|v| {
                v.as_object_mut().unwrap().remove("paymentDate");
            })
            .is_err()
        );
        assert!(report(|v| v["paidAmount"] = json!(12.5)).is_err());
        assert!(report(|v| v["attributedTo"] = json!(ACME)).is_err());
        assert!(report(|v| v["id"] = json!("https://acme.example/s/1")).is_err());
    }

    #[test]
    fn the_status_follows_the_state_machine() {
        use InvoiceStatus::*;
        assert!(Received.may_follow(None));
        assert!(Rejected.may_follow(None));
        for status in [InProcess, UnderQuery, ConditionallyAccepted, Accepted, Paid] {
            assert!(!status.may_follow(None), "{status:?} cannot come first");
        }
        for status in [
            InProcess,
            UnderQuery,
            ConditionallyAccepted,
            Accepted,
            Rejected,
            Paid,
        ] {
            assert!(status.may_follow(Some(Received)), "{status:?}");
        }
        assert!(Accepted.may_follow(Some(UnderQuery)));
        assert!(InProcess.may_follow(Some(UnderQuery)));
        assert!(!Received.may_follow(Some(InProcess)));
        assert!(!Accepted.may_follow(Some(Accepted)));
        for done in [Rejected, Paid] {
            assert!(done.is_final());
            for next in InvoiceStatus::ALL {
                assert!(!next.may_follow(Some(done)), "{next:?} after {done:?}");
            }
        }
        for status in InvoiceStatus::ALL {
            assert_eq!(InvoiceStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(InvoiceStatus::parse("AP"), None);
    }

    #[test]
    fn dates_and_numbers_follow_the_schema() {
        for ok in ["2026-12-15", "2024-02-29", "2000-02-29"] {
            assert!(is_date(ok), "{ok}");
        }
        for bad in [
            "2026-13-01",
            "2026-02-29",
            "1900-02-29",
            "2026-4-1",
            "2026-12-1x",
            "20261215",
            "2026-00-10",
            "+026-12-15",
        ] {
            assert!(!is_date(bad), "{bad}");
        }
        for ok in ["0", "-0.5", "1297.00", "999999999999.123456"] {
            assert!(is_amount(ok), "{ok}");
        }
        for bad in [
            "",
            "-",
            "01",
            "1.",
            ".5",
            "1,5",
            "1000000000000",
            "1.1234567",
            "--1",
            "1e3",
            " 1",
        ] {
            assert!(!is_amount(bad), "{bad}");
        }
        assert!(is_percent("19") && is_percent("7.5") && !is_percent("1000") && !is_percent("-1"));
    }
}
