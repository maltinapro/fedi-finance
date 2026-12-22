//! Import and export of master data (E04-08, E04-11): partners as CSV and the master data of a PDFCraft backup.
//!
//! Both imports work the same way: every row is validated like a normal create request, rows that match an existing
//! partner or article (or an earlier row of the same file) are reported as duplicates and skipped, invalid rows are
//! reported with their field errors and skipped, the rest is created. With `dry_run` nothing is written, so the
//! report is the preview. Importing needs `masterdata.write`; the company of a PDFCraft backup additionally needs
//! `settings.manage`.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{DefaultBodyLimit, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use fedifinance_domain::{
    audit::NewAuditEntry,
    auth::Permission,
    csv::{self, CsvError},
};
use fedifinance_infra::{
    audit::AuditLog,
    masterdata::{COMPANY_ID, EntityType, MasterData},
    postings::Postings,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    articles::{self, ArticleData},
    auth::Authenticated,
    branding,
    company::{self, Appearance, BankAccount, CompanyData, LegalForm, TaxMode, TaxProfile},
    error::{ApiError, FieldError, Problem},
    extract::ApiJson,
    masterdata::{Address, restore},
    partners::{self, PartnerData, PartnerSource},
};

/// Size limit of the CSV import (the global body limit is too small for a long customer list).
pub const CSV_BODY_LIMIT: usize = 4 * 1024 * 1024;
/// Size limit of a PDFCraft backup (it may contain the logo and issued documents).
pub const BACKUP_BODY_LIMIT: usize = 32 * 1024 * 1024;
const MAX_ROWS: usize = 5000;
const MAX_FIELD_ERRORS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RowStatus {
    /// The row is (or, in a dry run, would be) created.
    Created,
    /// The row matches an existing entry or an earlier row and is skipped.
    Duplicate,
    /// The row is invalid and skipped.
    Error,
}

/// The outcome for one row of the file.
#[derive(Debug, Serialize, ToSchema)]
pub struct RowReport {
    /// Line in the CSV file, or 1-based position in the backup list.
    pub line: u32,
    pub name: Option<String>,
    pub status: RowStatus,
    /// Existing entry that matched (duplicates only).
    pub duplicate_of: Option<Uuid>,
    /// Earlier line of the same file that matched (duplicates only).
    pub duplicate_of_line: Option<u32>,
    /// What matched: `vat_id`, `number`, `name_and_place` (partners) or `name_unit_tax_rate` (articles).
    pub duplicate_reason: Option<String>,
    /// Field errors (invalid rows only).
    pub errors: Vec<FieldError>,
}

/// Result of an import or its preview.
#[derive(Debug, Serialize, ToSchema)]
pub struct ImportReport {
    /// Nothing was written.
    pub dry_run: bool,
    pub created: u32,
    pub duplicates: u32,
    pub errors: u32,
    /// Columns of the CSV file that are not known and were ignored.
    pub ignored_columns: Vec<String>,
    pub rows: Vec<RowReport>,
}

impl ImportReport {
    fn new(dry_run: bool, rows: Vec<RowReport>, ignored_columns: Vec<String>) -> Self {
        let count = |status| rows.iter().filter(|row| row.status == status).count() as u32;
        Self {
            dry_run,
            created: count(RowStatus::Created),
            duplicates: count(RowStatus::Duplicate),
            errors: count(RowStatus::Error),
            ignored_columns,
            rows,
        }
    }
}

/// What a row turned out to be.
enum Decision<T> {
    Create(T),
    Duplicate {
        of: Option<Uuid>,
        of_line: Option<u32>,
        reason: &'static str,
    },
    Invalid(Vec<FieldError>),
}

struct Candidate<T> {
    line: u32,
    name: Option<String>,
    decision: Decision<T>,
}

/// Builds the report and returns the entries to create.
fn settle<T>(
    candidates: Vec<Candidate<T>>,
    dry_run: bool,
    ignored_columns: Vec<String>,
) -> (ImportReport, Vec<T>) {
    let mut rows = Vec::with_capacity(candidates.len());
    let mut to_create = Vec::new();
    for Candidate {
        line,
        name,
        decision,
    } in candidates
    {
        let mut row = RowReport {
            line,
            name,
            status: RowStatus::Created,
            duplicate_of: None,
            duplicate_of_line: None,
            duplicate_reason: None,
            errors: Vec::new(),
        };
        match decision {
            Decision::Create(entry) => to_create.push(entry),
            Decision::Duplicate {
                of,
                of_line,
                reason,
            } => {
                row.status = RowStatus::Duplicate;
                row.duplicate_of = of;
                row.duplicate_of_line = of_line;
                row.duplicate_reason = Some(reason.to_owned());
            }
            Decision::Invalid(errors) => {
                row.status = RowStatus::Error;
                row.errors = errors;
            }
        }
        rows.push(row);
    }
    (ImportReport::new(dry_run, rows, ignored_columns), to_create)
}

/// Where a key was seen first.
#[derive(Clone, Copy)]
enum Seen {
    Existing(Uuid),
    Line(u32),
}

impl Seen {
    fn decision<T>(self, reason: &'static str) -> Decision<T> {
        match self {
            Seen::Existing(id) => Decision::Duplicate {
                of: Some(id),
                of_line: None,
                reason,
            },
            Seen::Line(line) => Decision::Duplicate {
                of: None,
                of_line: Some(line),
                reason,
            },
        }
    }
}

/// Lower case letters and digits only, so that `Müller GmbH`, `müller-gmbh` and `MÜLLER GMBH.` are the same.
fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn opt_normalize(text: Option<&str>) -> String {
    text.map(normalize).unwrap_or_default()
}

/// Remembers which partners exist, by VAT id, number and name with place.
#[derive(Default)]
struct PartnerIndex {
    vat_id: HashMap<String, Seen>,
    number: HashMap<String, Seen>,
    name_place: HashMap<String, Seen>,
}

impl PartnerIndex {
    fn keys(data: &PartnerData) -> (Option<String>, Option<String>, String) {
        let vat = data
            .vat_id
            .as_deref()
            .map(normalize)
            .filter(|v| !v.is_empty());
        let number = data
            .number
            .as_deref()
            .map(normalize)
            .filter(|n| !n.is_empty());
        let name_place = format!(
            "{}|{}|{}",
            normalize(&data.name),
            opt_normalize(data.address.postal_code.as_deref()),
            opt_normalize(data.address.city.as_deref())
        );
        (vat, number, name_place)
    }

    fn insert(&mut self, data: &PartnerData, seen: Seen) {
        let (vat, number, name_place) = Self::keys(data);
        if let Some(vat) = vat {
            self.vat_id.entry(vat).or_insert(seen);
        }
        if let Some(number) = number {
            self.number.entry(number).or_insert(seen);
        }
        self.name_place.entry(name_place).or_insert(seen);
    }

    fn find(&self, data: &PartnerData) -> Option<(Seen, &'static str)> {
        let (vat, number, name_place) = Self::keys(data);
        vat.and_then(|vat| self.vat_id.get(&vat))
            .map(|seen| (*seen, "vat_id"))
            .or_else(|| {
                number
                    .and_then(|number| self.number.get(&number))
                    .map(|seen| (*seen, "number"))
            })
            .or_else(|| {
                self.name_place
                    .get(&name_place)
                    .map(|seen| (*seen, "name_and_place"))
            })
    }
}

async fn partner_index(master: &MasterData) -> Result<PartnerIndex, ApiError> {
    let mut index = PartnerIndex::default();
    for version in master.list_all(EntityType::Partner).await? {
        let data: PartnerData = restore(&version)?;
        index.insert(&data, Seen::Existing(version.entity_id));
    }
    Ok(index)
}

async fn article_index(master: &MasterData) -> Result<HashMap<String, Seen>, ApiError> {
    let mut index = HashMap::new();
    for version in master.list_all(EntityType::Article).await? {
        let data: ArticleData = restore(&version)?;
        index
            .entry(article_key(&data))
            .or_insert(Seen::Existing(version.entity_id));
    }
    Ok(index)
}

/// Decimal text without insignificant zeros: `19.00`, `19.0` and `19` are the same rate.
fn canonical_decimal(value: &str) -> String {
    let value = value.trim();
    if value.contains('.') {
        value.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        value.to_owned()
    }
}

fn article_key(data: &ArticleData) -> String {
    format!(
        "{}|{}|{}",
        normalize(&data.name),
        normalize(&data.unit),
        canonical_decimal(&data.tax_rate)
    )
}

/// Validates the candidates of a partner file and finds duplicates among the existing partners and the earlier rows.
fn decide_partners(
    mut index: PartnerIndex,
    rows: Vec<(u32, Result<PartnerData, Vec<FieldError>>)>,
) -> Vec<Candidate<PartnerData>> {
    rows.into_iter()
        .map(|(line, row)| {
            let name;
            let decision = match row.and_then(|data| {
                partners::validate(data).map_err(|error| field_errors(error, "partner"))
            }) {
                Err(errors) => {
                    name = None;
                    Decision::Invalid(errors)
                }
                Ok(data) => {
                    name = Some(data.name.clone());
                    match index.find(&data) {
                        Some((seen, reason)) => seen.decision(reason),
                        None => {
                            index.insert(&data, Seen::Line(line));
                            Decision::Create(data)
                        }
                    }
                }
            };
            Candidate {
                line,
                name,
                decision,
            }
        })
        .collect()
}

fn field_errors(error: ApiError, what: &str) -> Vec<FieldError> {
    let mut errors = error.into_field_errors();
    if errors.is_empty() {
        errors.push(FieldError::new(what, "is invalid"));
    }
    errors.truncate(MAX_FIELD_ERRORS);
    errors
}

async fn audit(
    state: &AppState,
    actor: &str,
    action: &str,
    payload: Value,
) -> Result<(), ApiError> {
    AuditLog::new(state.db.clone())
        .append(NewAuditEntry::new(actor, action).payload(payload))
        .await?;
    Ok(())
}

async fn create_partners(
    master: &MasterData,
    actor: &str,
    entries: &[PartnerData],
) -> Result<(), ApiError> {
    for data in entries {
        master
            .save(
                EntityType::Partner,
                Uuid::new_v4(),
                &partners::snapshot(data)?,
                actor,
                true,
            )
            .await?;
    }
    Ok(())
}

// --- CSV ----------------------------------------------------------------------------------------------------------

const PARTNER_COLUMNS: [&str; 13] = [
    "name",
    "number",
    "type",
    "street",
    "postal_code",
    "city",
    "country",
    "email",
    "phone",
    "vat_id",
    "buyer_reference",
    "payment_terms_days",
    "notes",
];

/// Maps the header of a file (English or German, any case, spaces and dashes ignored) to a canonical column.
fn canonical_column(header: &str) -> Option<&'static str> {
    let key: String = header
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    Some(match key.as_str() {
        "name" | "firma" | "firmenname" | "company" | "bezeichnung" => "name",
        "number" | "nummer" | "nr" | "kundennummer" | "lieferantennummer" | "customernumber" => {
            "number"
        }
        "type" | "typ" | "art" | "kind" => "type",
        "street" | "strasse" | "straße" | "anschrift" | "address" => "street",
        "postalcode" | "plz" | "zip" | "zipcode" | "postleitzahl" => "postal_code",
        "city" | "ort" | "stadt" => "city",
        "country" | "land" => "country",
        "email" | "mail" | "emailadresse" => "email",
        "phone" | "telefon" | "tel" => "phone",
        "vatid" | "ustidnr" | "ustid" | "umsatzsteuerid" | "ustidentifikationsnummer" => "vat_id",
        "buyerreference" | "leitwegid" | "kaeuferreferenz" | "käuferreferenz" => "buyer_reference",
        "paymenttermsdays" | "zahlungsziel" | "zahlungszieltage" => "payment_terms_days",
        "notes" | "notizen" | "bemerkung" | "notiz" => "notes",
        _ => return None,
    })
}

/// A row of the file (line number) with its partner or the reasons why it is invalid.
type PartnerRow = (u32, Result<PartnerData, Vec<FieldError>>);

/// Reads the partners of a CSV file: the delimiter is detected, the header decides the columns.
fn parse_partner_csv(text: &str) -> Result<(Vec<PartnerRow>, Vec<String>), ApiError> {
    let delimiter = csv::detect_delimiter(text);
    let records = csv::parse(text, delimiter).map_err(|CsvError::UnterminatedQuote { line }| {
        ApiError::validation(vec![FieldError::new(
            "csv",
            format!("the quoted field starting in line {line} is not closed"),
        )])
    })?;
    let mut records = records.into_iter();
    let Some((_, header)) = records.next() else {
        return Err(ApiError::validation(vec![FieldError::new(
            "csv",
            "is empty, it needs a header line",
        )]));
    };
    let mut columns: Vec<Option<&'static str>> = Vec::new();
    let mut ignored = Vec::new();
    for title in &header {
        let column = canonical_column(title).filter(|column| !columns.contains(&Some(*column)));
        if column.is_none() && !title.trim().is_empty() {
            ignored.push(title.trim().to_owned());
        }
        columns.push(column);
    }
    if !columns.contains(&Some("name")) {
        return Err(ApiError::validation(vec![FieldError::new(
            "csv",
            "needs a `name` column (Name, Firma)",
        )]));
    }
    let records: Vec<_> = records.collect();
    if records.len() > MAX_ROWS {
        return Err(ApiError::validation(vec![FieldError::new(
            "csv",
            format!("must have at most {MAX_ROWS} rows"),
        )]));
    }
    let rows = records
        .into_iter()
        .map(|(line, fields)| {
            let line = u32::try_from(line).unwrap_or(u32::MAX);
            let mut values: HashMap<&str, &str> = HashMap::new();
            for (column, value) in columns.iter().zip(&fields) {
                if let Some(column) = column {
                    values.insert(column, csv::refuse(value.trim()));
                }
            }
            (line, partner_from_values(&values))
        })
        .collect();
    Ok((rows, ignored))
}

fn partner_from_values(values: &HashMap<&str, &str>) -> Result<PartnerData, Vec<FieldError>> {
    let text = |column: &str| {
        values
            .get(column)
            .map(|value| value.to_string())
            .filter(|value| !value.is_empty())
    };
    let mut errors = Vec::new();
    let (customer, supplier) = match text("type").map(|t| t.to_lowercase()).as_deref() {
        None | Some("customer" | "kunde") => (true, false),
        Some("supplier" | "lieferant") => (false, true),
        Some("both" | "beide" | "kunde/lieferant" | "customer/supplier") => (true, true),
        Some(_) => {
            errors.push(FieldError::new(
                "type",
                "must be `customer`, `supplier` or `both` (Kunde, Lieferant, beide)",
            ));
            (true, false)
        }
    };
    let payment_terms_days = match text("payment_terms_days") {
        None => None,
        Some(days) => match days.parse::<u16>() {
            Ok(days) => Some(days),
            Err(_) => {
                errors.push(FieldError::new(
                    "payment_terms_days",
                    "must be a whole number of days",
                ));
                None
            }
        },
    };
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(PartnerData {
        customer,
        supplier,
        name: text("name").unwrap_or_default(),
        number: text("number"),
        address: Address {
            street: text("street"),
            postal_code: text("postal_code"),
            city: text("city"),
            country: text("country").map_or_else(|| "DE".to_owned(), |c| c.to_ascii_uppercase()),
        },
        email: text("email"),
        phone: text("phone"),
        vat_id: text("vat_id").map(|v| v.replace(' ', "").to_ascii_uppercase()),
        buyer_reference: text("buyer_reference"),
        e_invoice_profile: None,
        payment_terms_days,
        contacts: Vec::new(),
        notes: text("notes"),
        archived: false,
        source: PartnerSource::Local,
        federation_domain: None,
    })
}

/// Request of the CSV partner import.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PartnerCsvImport {
    /// The file content. The delimiter (`;`, `,` or tab) is detected; the first line names the columns:
    /// name (required), number, type (customer/supplier/both), street, postal_code, city, country, email, phone,
    /// vat_id, buyer_reference, payment_terms_days, notes. German column names are understood as well.
    pub csv: String,
    /// Only report what would happen, write nothing (default `false`).
    #[serde(default)]
    pub dry_run: bool,
}

/// Imports business partners from a CSV file, or previews the import (`dry_run`).
#[utoipa::path(
    post,
    path = "/api/v1/partners/import",
    tag = "partners",
    security(("bearer" = [])),
    request_body = PartnerCsvImport,
    responses(
        (status = 200, description = "Report per row", body = ImportReport),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The file cannot be read (no header, no name column, unclosed quote, too many rows)",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn import_partners_csv(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<PartnerCsvImport>,
) -> Result<Json<ImportReport>, ApiError> {
    identity.require(Permission::MasterDataWrite)?;
    let (rows, ignored) = parse_partner_csv(&request.csv)?;
    let master = MasterData::new(state.db.clone());
    let candidates = decide_partners(partner_index(&master).await?, rows);
    let (report, to_create) = settle(candidates, request.dry_run, ignored);
    if !request.dry_run {
        create_partners(&master, &identity.actor(), &to_create).await?;
        audit(
            &state,
            &identity.actor(),
            "import.partners_csv",
            json!({"created": report.created, "duplicates": report.duplicates, "errors": report.errors}),
        )
        .await?;
    }
    Ok(Json(report))
}

/// Exports the current business partners (without archived ones) as CSV: UTF-8 with byte order mark, delimiter `;`,
/// columns as the import reads them, so an export can be imported into another instance.
#[utoipa::path(
    get,
    path = "/api/v1/partners/export",
    tag = "partners",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The partners as CSV", body = String, content_type = "text/csv"),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn export_partners_csv(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Response, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let versions = MasterData::new(state.db)
        .list_all(EntityType::Partner)
        .await?;
    let mut out = String::from('\u{feff}');
    out.push_str(&csv::write_record(PARTNER_COLUMNS, ';'));
    out.push_str("\r\n");
    for version in versions.iter().filter(|version| !version.archived) {
        let data: PartnerData = restore(version)?;
        let kind = match (data.customer, data.supplier) {
            (true, true) => "both",
            (false, true) => "supplier",
            _ => "customer",
        };
        let days = data.payment_terms_days.map(|days| days.to_string());
        let fields = [
            data.name.as_str(),
            data.number.as_deref().unwrap_or(""),
            kind,
            data.address.street.as_deref().unwrap_or(""),
            data.address.postal_code.as_deref().unwrap_or(""),
            data.address.city.as_deref().unwrap_or(""),
            data.address.country.as_str(),
            data.email.as_deref().unwrap_or(""),
            data.phone.as_deref().unwrap_or(""),
            data.vat_id.as_deref().unwrap_or(""),
            data.buyer_reference.as_deref().unwrap_or(""),
            days.as_deref().unwrap_or(""),
            data.notes.as_deref().unwrap_or(""),
        ];
        out.push_str(&csv::write_record(fields, ';'));
        out.push_str("\r\n");
    }
    let mut response = (StatusCode::OK, out).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"partners.csv\""),
    );
    Ok(response)
}

// --- PDFCraft backup ------------------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Backup {
    backup_version: Option<u32>,
    config: BackupConfig,
    /// A list in early backups; PDFCraft 0.34 writes `{schemaVersion, documents: {<type>: <draft>}}`.
    documents: Value,
    archive: BackupArchive,
    master_data: Option<BackupMasterData>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct BackupConfig {
    settings: Option<BackupSettings>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct BackupArchive {
    entries: Vec<Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct BackupSettings {
    sender: BackupSender,
    design: Option<String>,
    accent_color: Option<String>,
    font: Option<String>,
    footer: Option<String>,
    intro: Option<String>,
    closing: Option<String>,
    bank: BackupBank,
    logo: Option<BackupImage>,
    signature: Option<BackupImage>,
    /// `regular` or `small-business` (§ 19 UStG); since PDFCraft 0.41.
    vat_scheme: Option<String>,
}

/// An image embedded in the backup (PDFCraft `Logo`: base64 without a data-URL prefix).
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct BackupImage {
    base64: Option<String>,
}

impl BackupImage {
    fn is_present(&self) -> bool {
        self.base64.as_deref().is_some_and(|b| !b.trim().is_empty())
    }

    /// The decoded image if it is a PNG or JPEG FediFinance accepts (SVG and PDF are not taken over).
    fn decode(&self) -> Option<Vec<u8>> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let text = self.base64.as_deref()?.trim();
        let text = text.split_once("base64,").map_or(text, |(_, data)| data);
        let bytes = STANDARD.decode(text).ok()?;
        (bytes.len() <= branding::IMAGE_BODY_LIMIT && company::ImageType::sniff(&bytes).is_some())
            .then_some(bytes)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct BackupSender {
    name: Option<String>,
    address: Option<String>,
    city: Option<String>,
    tax_nr: Option<String>,
    vat_id: Option<String>,
    email: Option<String>,
    phone: Option<String>,
    legal_form: Option<String>,
    register_court: Option<String>,
    register_number: Option<String>,
    managing_directors: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct BackupBank {
    name: Option<String>,
    iban: Option<String>,
    bic: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct BackupMasterData {
    contacts: Vec<BackupContact>,
    articles: Vec<BackupArticle>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct BackupContact {
    name: Option<String>,
    address: Option<String>,
    city: Option<String>,
    vat_id: Option<String>,
    email: Option<String>,
    buyer_reference: Option<String>,
    /// ISO 3166-1 alpha-2; missing (before PDFCraft 0.41) or empty means `DE`.
    country: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct BackupArticle {
    description: Option<String>,
    unit: Option<String>,
    price: Option<f64>,
    tax_rate: Option<f64>,
}

fn blank(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Splits `12345 Musterstadt` into postal code and city; text without a leading postal code is only the city.
fn split_city(value: &Option<String>) -> (Option<String>, Option<String>) {
    let Some(text) = blank(value) else {
        return (None, None);
    };
    match text.split_once(' ') {
        Some((code, city))
            if (4..=10).contains(&code.len())
                && code.chars().all(|c| c.is_ascii_digit() || c == '-') =>
        {
            (Some(code.to_owned()), Some(city.trim().to_owned()))
        }
        _ => (None, Some(text)),
    }
}

/// PDFCraft keeps the legal form as free text; this derives the one of FediFinance. `None` if it cannot be told.
fn legal_form_from_text(text: &str) -> Option<LegalForm> {
    let t = text.to_lowercase();
    let has = |needle: &str| t.contains(needle);
    if has("gmbh & co") || has("gmbh&co") || t.split_whitespace().any(|w| w == "kg") {
        Some(LegalForm::Kg)
    } else if has("ug") && (has("haftungsbeschr") || t.trim() == "ug") {
        Some(LegalForm::Ug)
    } else if has("gmbh") {
        Some(LegalForm::Gmbh)
    } else if t.split_whitespace().any(|w| w == "ohg") {
        Some(LegalForm::Ohg)
    } else if has("gbr") || has("bürgerlichen rechts") {
        Some(LegalForm::Gbr)
    } else if has("e.v.") || t.trim() == "ev" || has("verein") {
        Some(LegalForm::Ev)
    } else if has("freiberuf") || has("freelanc") || has("selbstständig") || has("selbststaendig")
    {
        Some(LegalForm::Freelancer)
    } else if has("einzelunternehm")
        || has("einzelkaufm")
        || has("e.k.")
        || has("e.kfm")
        || has("sole proprietor")
        || has("gewerbe")
    {
        Some(LegalForm::SoleProprietor)
    } else {
        None
    }
}

fn map_unit(unit: &str) -> String {
    match unit {
        "pcs" => "Stk.",
        "h" => "Std.",
        "d" => "Tage",
        "mo" => "Monate",
        "y" => "Jahre",
        "flat" => "Pauschal",
        "m2" => "m²",
        other => other,
    }
    .to_owned()
}

/// A JSON number as decimal text with at least `min` and at most `max` places (`19` → `19`, `12.5` → `12.50`).
fn decimal_text(value: f64, min: usize, max: usize) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    let text = format!("{value:.max$}");
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut fraction = fraction.trim_end_matches('0').to_owned();
    while fraction.len() < min {
        fraction.push('0');
    }
    Some(if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    })
}

fn partner_from_contact(contact: &BackupContact) -> PartnerData {
    let (postal_code, city) = split_city(&contact.city);
    PartnerData {
        customer: true,
        supplier: false,
        name: contact.name.clone().unwrap_or_default(),
        number: None,
        address: Address {
            street: blank(&contact.address),
            postal_code,
            city,
            country: blank(&contact.country)
                .map_or_else(|| "DE".to_owned(), |c| c.to_ascii_uppercase()),
        },
        email: blank(&contact.email),
        phone: None,
        vat_id: blank(&contact.vat_id).map(|v| v.replace(' ', "").to_ascii_uppercase()),
        buyer_reference: blank(&contact.buyer_reference),
        e_invoice_profile: None,
        payment_terms_days: None,
        contacts: Vec::new(),
        notes: None,
        archived: false,
        source: PartnerSource::Local,
        federation_domain: None,
    }
}

fn article_from_backup(article: &BackupArticle) -> Result<ArticleData, Vec<FieldError>> {
    let mut errors = Vec::new();
    let price = article.price.and_then(|p| decimal_text(p, 2, 4));
    if price.is_none() {
        errors.push(FieldError::new("price", "must be a number"));
    }
    let tax_rate = article.tax_rate.and_then(|r| decimal_text(r, 0, 2));
    if tax_rate.is_none() {
        errors.push(FieldError::new("taxRate", "must be a number"));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(ArticleData {
        name: article.description.clone().unwrap_or_default(),
        sku: None,
        description: None,
        unit: map_unit(article.unit.as_deref().unwrap_or("pcs")),
        unit_price: price.unwrap_or_default(),
        tax_rate: tax_rate.unwrap_or_default(),
        revenue_account: None,
        archived: false,
    })
}

fn company_from_settings(settings: &BackupSettings) -> Result<CompanyData, Vec<FieldError>> {
    let sender = &settings.sender;
    let legal_form = blank(&sender.legal_form)
        .as_deref()
        .and_then(legal_form_from_text);
    let Some(legal_form) = legal_form else {
        return Err(vec![FieldError::new(
            "legal_form",
            "cannot be derived from the sender's legal form; configure the company manually",
        )]);
    };
    let (postal_code, city) = split_city(&sender.city);
    let managing_directors = sender
        .managing_directors
        .as_deref()
        .unwrap_or_default()
        .split([',', ';', '\n'])
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    let bank_accounts = blank(&settings.bank.iban)
        .map(|iban| BankAccount {
            account_holder: None,
            bank_name: blank(&settings.bank.name),
            iban,
            bic: blank(&settings.bank.bic),
        })
        .into_iter()
        .collect();
    let appearance = Appearance {
        design: blank(&settings.design),
        accent_color: blank(&settings.accent_color),
        font: blank(&settings.font),
        intro_text: blank(&settings.intro),
        closing_text: blank(&settings.closing),
        footer_text: blank(&settings.footer),
        logo: None,
        signature: None,
    };
    let data = CompanyData {
        name: sender.name.clone().unwrap_or_default(),
        legal_form,
        address: Address {
            street: blank(&sender.address),
            postal_code,
            city,
            country: "DE".to_owned(),
        },
        email: blank(&sender.email),
        phone: blank(&sender.phone),
        website: None,
        vat_id: blank(&sender.vat_id).map(|v| v.replace(' ', "").to_ascii_uppercase()),
        tax_number: blank(&sender.tax_nr),
        register_court: blank(&sender.register_court),
        register_number: blank(&sender.register_number),
        managing_directors,
        bank_accounts,
        fiscal_year_start_month: 1,
        currency: "EUR".to_owned(),
        appearance,
        tax: TaxProfile {
            tax_mode: match settings.vat_scheme.as_deref() {
                Some("small-business") => TaxMode::SmallBusiness,
                _ => TaxMode::Regular,
            },
            ..Default::default()
        },
        visibility: Default::default(),
    };
    company::validate(data).map_err(|error| field_errors(error, "company"))
}

/// What happened to the company of the backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CompanyOutcome {
    /// The backup has no sender data.
    Absent,
    /// The company was not configured and is (or would be) created.
    Created,
    /// The company was overwritten with a new version (`overwrite_company`).
    Updated,
    /// The company is configured already and stays as it is (set `overwrite_company` to replace it).
    SkippedExisting,
    /// The sender data is not valid (see `errors`); nothing was imported.
    SkippedInvalid,
    /// The permission settings.manage is missing.
    SkippedForbidden,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CompanyImport {
    pub outcome: CompanyOutcome,
    pub errors: Vec<FieldError>,
}

/// Parts of the backup that FediFinance does not take over.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotImported {
    /// Saved documents of the backup (the document module follows with E06/E07).
    pub documents: u32,
    /// Archive entries (issued invoices and their PDFs).
    pub archive_entries: u32,
    /// The backup contains a logo or signature image that is (or would be) not taken over: the company is not
    /// imported, the file storage is not configured, or the image is not PNG/JPEG (SVG, PDF).
    pub images: bool,
}

/// Request of the PDFCraft import.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PdfcraftImport {
    /// The content of `pdfcraft-backup-<date>.json` (`backupVersion` 1 or 2).
    #[schema(value_type = Object)]
    pub backup: Value,
    /// Only report what would happen, write nothing (default `false`).
    #[serde(default)]
    pub dry_run: bool,
    /// Replace an already configured company by the sender data of the backup (default `false`).
    #[serde(default)]
    pub overwrite_company: bool,
}

/// Result of the PDFCraft import or its preview.
#[derive(Debug, Serialize, ToSchema)]
pub struct PdfcraftReport {
    pub dry_run: bool,
    pub backup_version: u32,
    pub company: CompanyImport,
    /// Contacts of the backup become customers.
    pub partners: ImportReport,
    pub articles: ImportReport,
    pub not_imported: NotImported,
}

/// Imports the master data of a PDFCraft backup (sender → company, contacts → customers, articles → articles), or
/// previews the import (`dry_run`). Duplicates are recognised by VAT id and name with place (contacts) and by name,
/// unit and tax rate (articles) and skipped.
#[utoipa::path(
    post,
    path = "/api/v1/import/pdfcraft",
    tag = "company",
    security(("bearer" = [])),
    request_body = PdfcraftImport,
    responses(
        (status = 200, description = "Report of the import or the preview", body = PdfcraftReport),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Not a PDFCraft backup, or a version that is not supported",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn import_pdfcraft(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<PdfcraftImport>,
) -> Result<Json<PdfcraftReport>, ApiError> {
    identity.require(Permission::MasterDataWrite)?;
    let backup: Backup = serde_json::from_value(request.backup).map_err(|error| {
        ApiError::validation(vec![FieldError::new(
            "backup",
            format!("is not a PDFCraft backup: {error}"),
        )])
    })?;
    let version = match backup.backup_version {
        Some(version @ (1 | 2)) => version,
        Some(other) => {
            return Err(ApiError::validation(vec![FieldError::new(
                "backup.backupVersion",
                format!("{other} is not supported (1 and 2 are)"),
            )]));
        }
        None => {
            return Err(ApiError::validation(vec![FieldError::new(
                "backup.backupVersion",
                "is missing, this is not a PDFCraft backup",
            )]));
        }
    };
    let master = MasterData::new(state.db.clone());
    let actor = identity.actor();
    let (contacts, articles) = backup
        .master_data
        .map(|data| (data.contacts, data.articles))
        .unwrap_or_default();

    let partner_rows = contacts
        .iter()
        .enumerate()
        .map(|(index, contact)| (index as u32 + 1, Ok(partner_from_contact(contact))))
        .collect();
    let candidates = decide_partners(partner_index(&master).await?, partner_rows);
    let (partner_report, new_partners) = settle(candidates, request.dry_run, Vec::new());

    let mut known = article_index(&master).await?;
    let candidates: Vec<_> = articles
        .iter()
        .enumerate()
        .map(|(index, article)| {
            let line = index as u32 + 1;
            match article_from_backup(article).and_then(|data| {
                articles::validate(data).map_err(|error| field_errors(error, "article"))
            }) {
                Err(errors) => Candidate {
                    line,
                    name: article.description.clone(),
                    decision: Decision::Invalid(errors),
                },
                Ok(data) => {
                    let name = Some(data.name.clone());
                    let decision = match known.get(&article_key(&data)) {
                        Some(seen) => seen.decision("name_unit_tax_rate"),
                        None => {
                            known.insert(article_key(&data), Seen::Line(line));
                            Decision::Create(data)
                        }
                    };
                    Candidate {
                        line,
                        name,
                        decision,
                    }
                }
            }
        })
        .collect();
    let (article_report, new_articles) = settle(candidates, request.dry_run, Vec::new());

    let existing_company = master.get(EntityType::Company, COMPANY_ID, None).await?;
    let (company, new_company) = match &backup.config.settings {
        None => (
            CompanyImport {
                outcome: CompanyOutcome::Absent,
                errors: Vec::new(),
            },
            None,
        ),
        Some(_) if !identity.has(Permission::SettingsManage) => (
            CompanyImport {
                outcome: CompanyOutcome::SkippedForbidden,
                errors: Vec::new(),
            },
            None,
        ),
        Some(_) if existing_company.is_some() && !request.overwrite_company => (
            CompanyImport {
                outcome: CompanyOutcome::SkippedExisting,
                errors: Vec::new(),
            },
            None,
        ),
        Some(settings) => match company_from_settings(settings) {
            Ok(data) => (
                CompanyImport {
                    outcome: if existing_company.is_some() {
                        CompanyOutcome::Updated
                    } else {
                        CompanyOutcome::Created
                    },
                    errors: Vec::new(),
                },
                Some(data),
            ),
            Err(errors) => (
                CompanyImport {
                    outcome: CompanyOutcome::SkippedInvalid,
                    errors,
                },
                None,
            ),
        },
    };

    // Logo and signature follow the company: they are taken over when the company is, the file storage is configured
    // and they are PNG or JPEG.
    let images: Vec<(branding::Kind, &BackupImage)> = backup
        .config
        .settings
        .iter()
        .flat_map(|settings| {
            [
                (branding::Kind::Logo, settings.logo.as_ref()),
                (branding::Kind::Signature, settings.signature.as_ref()),
            ]
        })
        .filter_map(|(kind, image)| image.filter(|image| image.is_present()).map(|i| (kind, i)))
        .collect();
    let decoded: Vec<(branding::Kind, Vec<u8>)> = match (&new_company, &state.data_store) {
        (Some(_), Some(_)) => images
            .iter()
            .filter_map(|(kind, image)| image.decode().map(|bytes| (*kind, bytes)))
            .collect(),
        _ => Vec::new(),
    };
    let images_skipped = decoded.len() < images.len();

    if !request.dry_run {
        if let Some(mut data) = new_company {
            let mut stored = Vec::new();
            if let Some(store) = state.data_store.as_deref() {
                for (kind, bytes) in decoded {
                    stored.push((
                        kind,
                        branding::store_image(store, kind, "backup.config.settings", bytes).await?,
                    ));
                }
            }
            let posted = Postings::new(state.db.clone()).any().await?;
            let saved = master
                .update(EntityType::Company, COMPANY_ID, &actor, true, |current| {
                    // Overwriting keeps the current images unless the backup brings new ones.
                    company::keep_images(&mut data, current)?;
                    // A backup has no fiscal year; after the first posting the currency is fixed as well.
                    if let Some(current) = current.map(restore::<CompanyData>).transpose()? {
                        data.fiscal_year_start_month = current.fiscal_year_start_month;
                        if posted {
                            data.currency = current.currency;
                        }
                    }
                    for (kind, image) in stored {
                        match kind {
                            branding::Kind::Logo => data.appearance.logo = Some(image),
                            branding::Kind::Signature => data.appearance.signature = Some(image),
                        }
                    }
                    company::snapshot(&data)
                })
                .await?;
            if saved.is_some_and(|saved| saved.changed)
                && let Some(federation) = &state.federation
            {
                federation.announce_company_change();
            }
        }
        create_partners(&master, &actor, &new_partners).await?;
        for data in &new_articles {
            master
                .save(
                    EntityType::Article,
                    Uuid::new_v4(),
                    &articles::snapshot(data)?,
                    &actor,
                    true,
                )
                .await?;
        }
        audit(
            &state,
            &actor,
            "import.pdfcraft",
            json!({
                "backup_version": version,
                "company": company.outcome,
                "partners": partner_report.created,
                "articles": article_report.created,
            }),
        )
        .await?;
    }
    Ok(Json(PdfcraftReport {
        dry_run: request.dry_run,
        backup_version: version,
        company,
        partners: partner_report,
        articles: article_report,
        not_imported: NotImported {
            documents: document_count(&backup.documents),
            archive_entries: backup.archive.entries.len() as u32,
            images: images_skipped,
        },
    }))
}

/// Number of saved documents in either layout of the backup.
fn document_count(documents: &Value) -> u32 {
    let count = match documents {
        Value::Array(list) => list.len(),
        Value::Object(object) => match object.get("documents") {
            Some(Value::Array(list)) => list.len(),
            Some(Value::Object(by_type)) => {
                by_type.values().filter(|draft| !draft.is_null()).count()
            }
            _ => 0,
        },
        _ => 0,
    };
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The routes of this module with their raised body limits.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/partners/import",
            post(import_partners_csv).layer(DefaultBodyLimit::max(CSV_BODY_LIMIT)),
        )
        .route("/partners/export", get(export_partners_csv))
        .route(
            "/import/pdfcraft",
            post(import_pdfcraft).layer(DefaultBodyLimit::max(BACKUP_BODY_LIMIT)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_forms_are_derived_from_free_text() {
        use LegalForm::*;
        for (text, expected) in [
            ("GmbH", Some(Gmbh)),
            ("Muster GmbH & Co. KG", Some(Kg)),
            ("KG", Some(Kg)),
            ("UG (haftungsbeschränkt)", Some(Ug)),
            ("UG", Some(Ug)),
            ("OHG", Some(Ohg)),
            ("GbR", Some(Gbr)),
            ("e.V.", Some(Ev)),
            ("Freiberufler", Some(Freelancer)),
            ("Einzelunternehmen", Some(SoleProprietor)),
            ("e.K.", Some(SoleProprietor)),
            ("", None),
            ("Sonstiges", None),
        ] {
            assert_eq!(legal_form_from_text(text), expected, "{text}");
        }
    }

    #[test]
    fn cities_are_split_and_numbers_formatted() {
        assert_eq!(
            split_city(&Some("12345 Musterstadt".into())),
            (Some("12345".into()), Some("Musterstadt".into()))
        );
        assert_eq!(
            split_city(&Some("Berlin".into())),
            (None, Some("Berlin".into()))
        );
        assert_eq!(split_city(&Some("  ".into())), (None, None));
        assert_eq!(decimal_text(19.0, 0, 2).as_deref(), Some("19"));
        assert_eq!(decimal_text(7.5, 0, 2).as_deref(), Some("7.5"));
        assert_eq!(decimal_text(120.0, 2, 4).as_deref(), Some("120.00"));
        assert_eq!(decimal_text(12.345, 2, 4).as_deref(), Some("12.345"));
        assert_eq!(decimal_text(0.1 + 0.2, 2, 4).as_deref(), Some("0.30"));
        assert_eq!(decimal_text(f64::NAN, 2, 4), None);
        assert_eq!(canonical_decimal("19.00"), "19");
        assert_eq!(canonical_decimal("7.50"), "7.5");
        assert_eq!(canonical_decimal("19"), "19");
        assert_eq!(canonical_decimal("100"), "100");
    }

    /// PDFCraft 0.41 added `recipient.country` to contacts and `settings.vatScheme`; older backups lack both.
    #[test]
    fn contact_country_and_vat_scheme_are_taken_over() {
        let contact = |value: Value| partner_from_contact(&serde_json::from_value(value).unwrap());
        assert_eq!(
            contact(json!({"name": "Acme BV", "country": "nl"}))
                .address
                .country,
            "NL"
        );
        assert_eq!(
            contact(json!({"name": "Alt", "country": ""}))
                .address
                .country,
            "DE"
        );
        assert_eq!(contact(json!({"name": "Alt"})).address.country, "DE");

        let mode = |scheme: Value| {
            let settings = serde_json::from_value(json!({
                "sender": {"name": "Muster", "legalForm": "Einzelunternehmen",
                    "address": "Hauptstr. 1", "city": "50667 Köln"},
                "vatScheme": scheme,
            }))
            .unwrap();
            company_from_settings(&settings).unwrap().tax.tax_mode
        };
        assert_eq!(mode(json!("small-business")), TaxMode::SmallBusiness);
        assert_eq!(mode(json!("regular")), TaxMode::Regular);
        assert_eq!(mode(Value::Null), TaxMode::Regular);
    }

    #[test]
    fn column_names_are_understood_in_german_and_english() {
        assert_eq!(canonical_column("Name"), Some("name"));
        assert_eq!(canonical_column(" USt-IdNr. "), Some("vat_id"));
        assert_eq!(canonical_column("PLZ"), Some("postal_code"));
        assert_eq!(canonical_column("Straße"), Some("street"));
        assert_eq!(canonical_column("Leitweg-ID"), Some("buyer_reference"));
        assert_eq!(canonical_column("Unbekannt"), None);
    }

    /// The example of docs/backend.md (section "CSV-Format für den Partner-Import") must stay importable.
    #[test]
    fn the_documented_example_is_importable() {
        let text = "Name;Nummer;Typ;Straße;PLZ;Ort;Land;E-Mail;USt-IdNr.;Zahlungsziel\n\
            Muster GmbH;K-1001;Kunde;Hauptstr. 1;50667;Köln;DE;rechnung@muster.de;DE136695976;14\n\
            \"Meier & Söhne; Bau\";L-2001;Lieferant;Ringweg 5;80331;München;DE;;;30\n\
            ACME Ltd;;beide;1 High St;EC1A 1BB;London;GB;;;\n";
        let (rows, ignored) = parse_partner_csv(text).unwrap();
        assert!(ignored.is_empty());
        let candidates = decide_partners(PartnerIndex::default(), rows);
        let created: Vec<_> = candidates
            .iter()
            .filter_map(|candidate| match &candidate.decision {
                Decision::Create(data) => Some((data.name.as_str(), data.customer, data.supplier)),
                _ => None,
            })
            .collect();
        assert_eq!(
            created,
            [
                ("Muster GmbH", true, false),
                ("Meier & Söhne; Bau", false, true),
                ("ACME Ltd", true, true),
            ]
        );
    }

    #[test]
    fn partners_match_by_vat_id_number_or_name_and_place() {
        let mut index = PartnerIndex::default();
        let data = |name: &str, number: Option<&str>, vat: Option<&str>, city: &str| {
            let mut p = partner_from_values(&HashMap::from([("name", name)])).unwrap();
            p.number = number.map(str::to_owned);
            p.vat_id = vat.map(str::to_owned);
            p.address.city = Some(city.to_owned());
            p
        };
        let first = data("Müller GmbH", Some("K-1"), Some("DE136695976"), "Köln");
        index.insert(&first, Seen::Line(2));
        let reason = |p: &PartnerData| index.find(p).map(|(_, reason)| reason);
        assert_eq!(
            reason(&data("Other", None, Some("DE 136695976"), "")),
            Some("vat_id")
        );
        assert_eq!(
            reason(&data("Other", None, Some("DE136695976"), "")),
            Some("vat_id")
        );
        assert_eq!(reason(&data("Other", Some("k1"), None, "")), Some("number"));
        assert_eq!(
            reason(&data("MÜLLER GmbH.", None, None, "köln")),
            Some("name_and_place")
        );
        assert_eq!(reason(&data("Müller GmbH", None, None, "Bonn")), None);
    }
}
