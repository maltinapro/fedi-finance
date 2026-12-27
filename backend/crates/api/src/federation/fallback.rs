//! Fallback for partners without FediFinance (E05-11): the invoice is not sent by ActivityPub but made available as
//! a download link that is sent by e-mail.
//!
//! - **Sending.** `POST /api/v1/federation/fallback` takes the recipient, the key data of the invoice and its
//!   attachments (PDF, XML), stores the attachments in the bucket `data` (`documents/fallback/<id>/<n>`) and sends one
//!   plain-text e-mail with one link per file: `{origin}/downloads/<token>/<n>`. The attachments are not attached to
//!   the e-mail, and the e-mail has no remote content (no tracking pixel, no tracking redirect).
//! - **The link.** The token has 256 random bits; only its SHA-256 is stored. The link works until it expires (30 days
//!   by default, 1 to 90) and is the only authorisation. A download stores only the time of the first download, never
//!   an address. `POST …/{id}/resend` replaces the token (the former link stops working) and sends the e-mail again.
//! - **The hint.** The e-mail may end with the hint "Rechnungen direkt empfangen mit FediFinance". The tenant switches
//!   it off with `PUT /api/v1/federation/fallback/settings`; it is on by default.
//! - **The metric.** `GET /api/v1/federation/delivery-share` reports which share of the deliveries went through the
//!   federation and which through the fallback.
//!
//! A delivery that is not accepted by the mail server stays stored (state `failed`) and can be sent again; there is no
//! retry queue, because a user sends the invoice and sees the answer. E-mail addresses of recipients are kept only in
//! the delivery itself, never in the audit log.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
    routing::{get, post},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use fedifinance_domain::{audit::NewAuditEntry, auth::Permission, masterdata::is_valid_email};
use fedifinance_federation::document::{
    MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, MAX_TOTAL_ATTACHMENT_BYTES, is_amount, is_date,
    is_media_type,
};
use fedifinance_infra::{
    fallback::{NewFallback, NewFallbackFile, StoredFallback, StoredFallbackFile},
    masterdata::{COMPANY_ID, EntityType},
};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    Federation,
    documents::{DocumentFile, NewAttachment, field_error, file_response, sha256_hex, store},
    enabled,
};
use crate::{
    AppState,
    auth::Authenticated,
    company::CompanyData,
    error::{ApiError, FieldError, Problem},
    extract::{ApiJson, ApiQuery},
    mail::{Mailer, OutgoingMail},
    masterdata::restore,
    pagination::PageParams,
};

/// Entity type of a fallback delivery in the audit log; its id is the id of the delivery.
pub const ENTITY_TYPE: &str = "federation_fallback";
/// Entity type of the settings in the audit log.
const SETTINGS_ENTITY_TYPE: &str = "federation_fallback_settings";
/// Largest request that sends an invoice: its attachments are base64 in the JSON body, up to 10 MiB each.
const SEND_BODY_LIMIT: usize = 32 * 1024 * 1024;
const DEFAULT_VALID_DAYS: u32 = 30;
const MAX_VALID_DAYS: u32 = 90;
/// Where the hint points to.
pub const PROJECT_URL: &str = "https://github.com/maltinapro/fedi-finance";
/// A token has 32 random bytes, 43 characters in base64url.
const TOKEN_LEN: usize = 43;
const MAX_ERROR_CHARS: usize = 500;

/// The language of an e-mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    De,
    En,
}

impl Language {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "de" => Some(Self::De),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::De => "de",
            Self::En => "en",
        }
    }
}

/// What the e-mail says.
#[derive(Debug, Clone)]
pub struct Notice<'a> {
    pub language: Language,
    pub company: &'a str,
    pub recipient_name: Option<&'a str>,
    pub invoice_number: &'a str,
    /// `YYYY-MM-DD`
    pub issue_date: &'a str,
    pub currency: &'a str,
    pub gross_total: &'a str,
    /// Label and URL of every file.
    pub links: &'a [(String, String)],
    pub expires: OffsetDateTime,
    /// Whether the hint to FediFinance is added.
    pub hint: bool,
}

/// Without control characters (they would allow to inject header lines or hide text), limited in length.
fn clean(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn date_text(language: Language, year: i32, month: u8, day: u8) -> String {
    match language {
        Language::De => format!("{day:02}.{month:02}.{year:04}"),
        Language::En => format!("{year:04}-{month:02}-{day:02}"),
    }
}

fn expiry_text(language: Language, expires: OffsetDateTime) -> String {
    let date = expires.date();
    date_text(language, date.year(), u8::from(date.month()), date.day())
}

/// Subject and body of the e-mail. Plain text, no remote content.
pub fn render(notice: &Notice<'_>) -> (String, String) {
    let language = notice.language;
    let issued = match (
        notice.issue_date.get(0..4).and_then(|v| v.parse().ok()),
        notice.issue_date.get(5..7).and_then(|v| v.parse().ok()),
        notice.issue_date.get(8..10).and_then(|v| v.parse().ok()),
    ) {
        (Some(year), Some(month), Some(day)) => date_text(language, year, month, day),
        _ => notice.issue_date.to_owned(),
    };
    let expires = expiry_text(language, notice.expires);
    let name = notice.recipient_name.filter(|name| !name.is_empty());
    let mut text = String::new();
    let subject = match language {
        Language::De => {
            text.push_str(&match name {
                Some(name) => format!("Guten Tag {name},\n\n"),
                None => "Guten Tag,\n\n".to_owned(),
            });
            text.push_str(&format!(
                "{} hat Ihnen die Rechnung {} vom {issued} über {} {} bereitgestellt.\n\n\
                 Sie können die Dateien bis zum {expires} herunterladen:\n\n",
                notice.company, notice.invoice_number, notice.gross_total, notice.currency
            ));
            format!("Rechnung {} von {}", notice.invoice_number, notice.company)
        }
        Language::En => {
            text.push_str(&match name {
                Some(name) => format!("Hello {name},\n\n"),
                None => "Hello,\n\n".to_owned(),
            });
            text.push_str(&format!(
                "{} has made invoice {} dated {issued} for {} {} available to you.\n\n\
                 You can download the files until {expires}:\n\n",
                notice.company, notice.invoice_number, notice.gross_total, notice.currency
            ));
            format!("Invoice {} from {}", notice.invoice_number, notice.company)
        }
    };
    for (label, url) in notice.links {
        text.push_str(&format!("{label}\n{url}\n\n"));
    }
    text.push_str(match language {
        Language::De => "Bei Fragen antworten Sie bitte auf diese E-Mail.\n",
        Language::En => "If you have any questions, please reply to this e-mail.\n",
    });
    if notice.hint {
        text.push_str(match language {
            Language::De => "\n--\nRechnungen direkt empfangen mit FediFinance: ",
            Language::En => "\n--\nReceive invoices directly with FediFinance: ",
        });
        text.push_str(PROJECT_URL);
        text.push('\n');
    }
    (subject, text)
}

fn new_token() -> Result<String, ApiError> {
    let mut bytes = [0_u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| ApiError::internal("no random numbers"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn token_hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

fn mailer(federation: &Federation) -> Result<&dyn Mailer, ApiError> {
    federation.mailer.as_deref().ok_or_else(|| {
        ApiError::unavailable("no mail server is configured (FEDIFINANCE_SMTP_HOST)")
    })
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendFallback {
    /// E-mail address of the recipient.
    #[schema(example = "buchhaltung@example.org")]
    pub recipient_email: String,
    /// Name of the recipient, for the salutation.
    pub recipient_name: Option<String>,
    #[schema(example = "R-2026-0001")]
    pub invoice_number: String,
    /// `YYYY-MM-DD`
    #[schema(example = "2026-12-01")]
    pub issue_date: String,
    /// ISO 4217 code in upper case.
    #[schema(example = "EUR")]
    pub currency: String,
    /// Decimal string.
    #[schema(example = "1190.00")]
    pub gross_total: String,
    /// Language of the e-mail: `de` (default) or `en`.
    pub language: Option<String>,
    /// How many days the link works, 1 to 90 (default 30).
    pub valid_days: Option<u32>,
    /// 1 to 10 attachments, at least one `pdf`.
    pub attachments: Vec<NewAttachment>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FallbackItem {
    pub id: Uuid,
    pub recipient_email: String,
    pub recipient_name: Option<String>,
    pub invoice_number: String,
    /// `YYYY-MM-DD`
    pub issue_date: String,
    pub currency: String,
    /// Decimal string.
    pub gross_total: String,
    /// `de` or `en`
    pub language: String,
    /// Whether the e-mail contained the hint to FediFinance.
    pub invite_hint: bool,
    /// `pending` (not yet sent), `sent` or `failed` (the mail server refused the e-mail).
    pub state: String,
    pub send_error: Option<String>,
    /// Until when the link works.
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub sent_at: Option<OffsetDateTime>,
    /// When the recipient first downloaded a file.
    #[serde(with = "time::serde::rfc3339::option")]
    pub first_downloaded_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

impl From<StoredFallback> for FallbackItem {
    fn from(delivery: StoredFallback) -> Self {
        Self {
            id: delivery.id,
            recipient_email: delivery.recipient_email,
            recipient_name: delivery.recipient_name,
            invoice_number: delivery.invoice_number,
            issue_date: delivery.issue_date,
            currency: delivery.currency,
            gross_total: delivery.gross_total,
            language: delivery.language,
            invite_hint: delivery.invite_hint,
            state: delivery.state,
            send_error: delivery.send_error,
            expires_at: delivery.expires_at,
            sent_at: delivery.sent_at,
            first_downloaded_at: delivery.first_downloaded_at,
            created_at: delivery.created_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FallbackDetail {
    #[serde(flatten)]
    pub delivery: FallbackItem,
    pub files: Vec<DocumentFile>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FallbackPage {
    pub items: Vec<FallbackItem>,
    pub page: u32,
    pub per_page: u32,
    pub total: u64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FallbackSettings {
    /// Whether the e-mail to recipients without FediFinance contains the hint "Rechnungen direkt empfangen mit
    /// FediFinance" (default: yes).
    pub invite_hint: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeliveryShare {
    /// Only deliveries created at or after this time are counted; `null` = all.
    #[serde(with = "time::serde::rfc3339::option")]
    pub since: Option<OffsetDateTime>,
    /// Invoices delivered to a partner through the federation.
    pub federated: u64,
    /// Invoices sent by e-mail to partners without FediFinance.
    pub fallback: u64,
    pub total: u64,
    /// `federated / total` (0 to 1); `null` while nothing has been delivered.
    pub federated_share: Option<f64>,
}

impl DeliveryShare {
    fn new(since: Option<OffsetDateTime>, federated: i64, fallback: i64) -> Self {
        let federated = u64::try_from(federated).unwrap_or(0);
        let fallback = u64::try_from(fallback).unwrap_or(0);
        let total = federated + fallback;
        #[allow(clippy::cast_precision_loss)]
        let federated_share = (total > 0).then_some(federated as f64 / total as f64);
        Self {
            since,
            federated,
            fallback,
            total,
            federated_share,
        }
    }
}

fn file_item(file: StoredFallbackFile) -> DocumentFile {
    DocumentFile {
        position: file.position,
        role: file.role,
        media_type: file.media_type,
        name: file.name,
        sha256: file.sha256,
        size: file.size,
    }
}

struct Checked {
    language: Language,
    valid_days: u32,
    recipient_name: Option<String>,
    attachments: Vec<(NewAttachment, Vec<u8>)>,
}

fn check(request: SendFallback) -> Result<(SendFallback, Checked), ApiError> {
    let mut errors = Vec::new();
    let mut add = |field: &str, message: &str| errors.push(FieldError::new(field, message));
    if !is_valid_email(&request.recipient_email)
        || request.recipient_email.chars().any(char::is_control)
    {
        add("recipient_email", "must be an e-mail address");
    }
    let recipient_name = request
        .recipient_name
        .as_deref()
        .map(|name| clean(name, 100))
        .filter(|name| !name.is_empty());
    let number = request.invoice_number.as_str();
    if number.is_empty() || number.chars().count() > 100 || number.chars().any(char::is_control) {
        add(
            "invoice_number",
            "must have 1 to 100 characters, no control characters",
        );
    }
    if !is_date(&request.issue_date) {
        add("issue_date", "must be a date (YYYY-MM-DD)");
    }
    if request.currency.len() != 3 || !request.currency.bytes().all(|b| b.is_ascii_uppercase()) {
        add("currency", "must be an ISO 4217 code in upper case");
    }
    if !is_amount(&request.gross_total) {
        add("gross_total", "must be a decimal string");
    }
    let language = match request.language.as_deref() {
        None => Language::De,
        Some(text) => Language::parse(text).unwrap_or_else(|| {
            add("language", "must be `de` or `en`");
            Language::De
        }),
    };
    let valid_days = request.valid_days.unwrap_or(DEFAULT_VALID_DAYS);
    if !(1..=MAX_VALID_DAYS).contains(&valid_days) {
        add("valid_days", "must be 1 to 90");
    }
    let mut attachments = Vec::new();
    if request.attachments.is_empty() || request.attachments.len() > MAX_ATTACHMENTS {
        add("attachments", "needs 1 to 10 entries");
    } else {
        let mut total = 0_u64;
        for (position, attachment) in request.attachments.iter().enumerate() {
            let field = |name: &str| format!("attachments[{position}].{name}");
            if !matches!(attachment.role.as_str(), "pdf" | "xml" | "other") {
                add(&field("role"), "must be `pdf`, `xml` or `other`");
            }
            if !is_media_type(&attachment.media_type) {
                add(
                    &field("media_type"),
                    "must be a media type, e.g. application/pdf",
                );
            }
            if attachment
                .name
                .as_ref()
                .is_some_and(|name| name.chars().count() > 255)
            {
                add(&field("name"), "must have at most 255 characters");
            }
            match STANDARD.decode(attachment.content_base64.trim()) {
                Ok(content)
                    if !content.is_empty() && content.len() as u64 <= MAX_ATTACHMENT_BYTES =>
                {
                    total += content.len() as u64;
                    attachments.push((position, content));
                }
                Ok(_) => add(&field("content_base64"), "must have 1 byte to 10 MiB"),
                Err(_) => add(&field("content_base64"), "is not base64"),
            }
        }
        if total > MAX_TOTAL_ATTACHMENT_BYTES {
            add("attachments", "must be at most 25 MiB in total");
        }
        if !request.attachments.iter().any(|a| a.role == "pdf") {
            add("attachments", "needs at least one `pdf`");
        }
    }
    if !errors.is_empty() {
        return Err(ApiError::validation(errors));
    }
    // Pairs every attachment with its decoded content; the content has been checked above.
    let mut request = request;
    let list = std::mem::take(&mut request.attachments);
    let mut contents: Vec<Option<Vec<u8>>> = vec![None; list.len()];
    for (position, content) in attachments {
        contents[position] = Some(content);
    }
    let attachments = list
        .into_iter()
        .zip(contents)
        .filter_map(|(attachment, content)| content.map(|content| (attachment, content)))
        .collect();
    Ok((
        request,
        Checked {
            language,
            valid_days,
            recipient_name,
            attachments,
        },
    ))
}

/// What the e-mail needs of the company: its name and the address for replies.
async fn company(federation: &Federation) -> Result<CompanyData, ApiError> {
    let version = federation
        .masterdata
        .get(EntityType::Company, COMPANY_ID, None)
        .await?
        .ok_or_else(|| ApiError::conflict("the company is not configured"))?;
    restore(&version)
}

/// Sends the e-mail of a delivery whose token is `token` and records the result. `502` if the mail server refuses it.
async fn send_mail(
    federation: &Federation,
    delivery: &StoredFallback,
    token: &str,
) -> Result<(), ApiError> {
    let mailer = mailer(federation)?;
    let company = company(federation).await?;
    let language = Language::parse(&delivery.language).unwrap_or(Language::De);
    let origin = federation.origin();
    let links: Vec<(String, String)> = federation
        .fallback
        .files(delivery.id)
        .await?
        .into_iter()
        .map(|file| {
            let label = match file.name.as_deref().map(|name| clean(name, 100)) {
                Some(name) if !name.is_empty() => name,
                _ => match (file.role.as_str(), language) {
                    ("pdf", Language::De) => "Rechnung (PDF)".to_owned(),
                    ("pdf", Language::En) => "Invoice (PDF)".to_owned(),
                    ("xml", Language::De) => "E-Rechnung (XML)".to_owned(),
                    ("xml", Language::En) => "E-invoice (XML)".to_owned(),
                    (_, Language::De) => "Anhang".to_owned(),
                    (_, Language::En) => "Attachment".to_owned(),
                },
            };
            (
                label,
                format!("{origin}/downloads/{token}/{}", file.position),
            )
        })
        .collect();
    let company_name = clean(&company.name, 100);
    let (subject, text) = render(&Notice {
        language,
        company: &company_name,
        recipient_name: delivery.recipient_name.as_deref(),
        invoice_number: &delivery.invoice_number,
        issue_date: &delivery.issue_date,
        currency: &delivery.currency,
        gross_total: &delivery.gross_total,
        links: &links,
        expires: delivery.expires_at,
        hint: delivery.invite_hint,
    });
    let reply_to = company
        .email
        .filter(|email| is_valid_email(email) && !email.chars().any(char::is_control));
    let result = mailer
        .send(&OutgoingMail {
            to: delivery.recipient_email.clone(),
            to_name: delivery.recipient_name.clone(),
            subject,
            text,
            reply_to,
            from_name: Some(company_name),
        })
        .await;
    match result {
        Ok(()) => {
            federation.fallback.set_sent(delivery.id, None).await?;
            Ok(())
        }
        Err(error) => {
            tracing::warn!(%error, id = %delivery.id, "fallback: the e-mail could not be sent");
            let reason: String = error.to_string().chars().take(MAX_ERROR_CHARS).collect();
            federation
                .fallback
                .set_sent(delivery.id, Some(&reason))
                .await?;
            Err(ApiError::bad_gateway(format!(
                "the e-mail could not be sent; the delivery {} is stored and can be sent again",
                delivery.id
            )))
        }
    }
}

async fn detail(
    federation: &Federation,
    delivery: StoredFallback,
) -> Result<FallbackDetail, ApiError> {
    let files = federation.fallback.files(delivery.id).await?;
    Ok(FallbackDetail {
        delivery: delivery.into(),
        files: files.into_iter().map(file_item).collect(),
    })
}

async fn find(federation: &Federation, id: &str) -> Result<StoredFallback, ApiError> {
    let not_found = || ApiError::not_found("there is no such delivery");
    let id: Uuid = id.parse().map_err(|_| not_found())?;
    federation.fallback.get(id).await?.ok_or_else(not_found)
}

/// Sends an invoice by e-mail to a recipient without FediFinance: the e-mail contains download links for the
/// attachments (and, if the tenant has not switched it off, the hint to FediFinance). If the mail server refuses the
/// e-mail (`502`), the delivery stays stored with state `failed` and can be sent again.
#[utoipa::path(
    post,
    path = "/api/v1/federation/fallback",
    tag = "federation",
    security(("bearer" = [])),
    request_body = SendFallback,
    responses(
        (status = 201, description = "The e-mail was sent", body = FallbackDetail),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.release is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The company is not configured",
            body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The request is larger than 32 MiB",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The request is invalid",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The mail server refused the e-mail; the delivery is stored and can be sent again",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage or the mail server is not configured or not available",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn send_fallback(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<SendFallback>,
) -> Result<(StatusCode, Json<FallbackDetail>), ApiError> {
    identity.require(Permission::DocumentsRelease)?;
    let federation = enabled(&state)?;
    let store = store(&state)?;
    mailer(federation)?;
    let (request, checked) = check(request)?;
    company(federation).await?;

    let id = Uuid::new_v4();
    let mut files = Vec::with_capacity(checked.attachments.len());
    for (position, (attachment, content)) in checked.attachments.into_iter().enumerate() {
        let key = format!("documents/fallback/{id}/{position}");
        let sha256 = sha256_hex(&content);
        let size = i64::try_from(content.len()).unwrap_or(i64::MAX);
        store
            .put(&key, &attachment.media_type, content)
            .await
            .map_err(|error| {
                tracing::error!(%error, "fallback: an attachment could not be stored");
                ApiError::unavailable("the attachment could not be stored")
            })?;
        files.push(NewFallbackFile {
            role: attachment.role,
            media_type: attachment.media_type,
            name: attachment
                .name
                .map(|name| clean(&name, 255))
                .filter(|name| !name.is_empty()),
            sha256,
            size,
            storage_key: key,
        });
    }
    let token = new_token()?;
    let invite_hint = federation.fallback.invite_hint().await?;
    federation
        .fallback
        .insert(&NewFallback {
            id,
            recipient_email: request.recipient_email,
            recipient_name: checked.recipient_name,
            invoice_number: request.invoice_number,
            issue_date: request.issue_date,
            currency: request.currency,
            gross_total: request.gross_total,
            language: checked.language.as_str().to_owned(),
            invite_hint,
            token_hash: token_hash(&token),
            expires_at: OffsetDateTime::now_utc() + Duration::days(i64::from(checked.valid_days)),
            created_by: identity.actor(),
            files,
        })
        .await?;
    let delivery = federation
        .fallback
        .get(id)
        .await?
        .ok_or_else(|| ApiError::internal("the delivery is gone"))?;
    audit(
        federation,
        &identity.actor(),
        "federation.fallback_created",
        &id.to_string(),
        json!({
            "language": delivery.language,
            "invite_hint": delivery.invite_hint,
            "files": delivery_file_count(federation, id).await?,
        }),
    )
    .await?;
    send_mail(federation, &delivery, &token).await?;
    let delivery = find(federation, &id.to_string()).await?;
    Ok((
        StatusCode::CREATED,
        Json(detail(federation, delivery).await?),
    ))
}

async fn delivery_file_count(federation: &Federation, id: Uuid) -> Result<usize, ApiError> {
    Ok(federation.fallback.files(id).await?.len())
}

async fn audit(
    federation: &Federation,
    by: &str,
    action: &str,
    entity_id: &str,
    payload: serde_json::Value,
) -> Result<(), ApiError> {
    federation
        .audit
        .append(
            NewAuditEntry::new(by, action)
                .entity(
                    if action.contains("settings") {
                        SETTINGS_ENTITY_TYPE
                    } else {
                        ENTITY_TYPE
                    },
                    entity_id,
                )
                .payload(payload),
        )
        .await?;
    Ok(())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
}

/// The invoices sent by e-mail, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/federation/fallback",
    tag = "federation",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of deliveries", body = FallbackPage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_fallback(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<FallbackPage>, ApiError> {
    identity.require(Permission::DocumentsRead)?;
    let federation = enabled(&state)?;
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let (items, total) = federation
        .fallback
        .list(page.limit(), page.offset())
        .await?;
    Ok(Json(FallbackPage {
        items: items.into_iter().map(FallbackItem::from).collect(),
        page: page.page,
        per_page: page.per_page,
        total: u64::try_from(total).unwrap_or(0),
    }))
}

/// One delivery with its files.
#[utoipa::path(
    get,
    path = "/api/v1/federation/fallback/{id}",
    tag = "federation",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Id of the delivery")),
    responses(
        (status = 200, description = "The delivery", body = FallbackDetail),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such delivery, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_fallback(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<FallbackDetail>, ApiError> {
    identity.require(Permission::DocumentsRead)?;
    let federation = enabled(&state)?;
    let delivery = find(federation, &id).await?;
    Ok(Json(detail(federation, delivery).await?))
}

/// Downloads a file of a delivery (for the sender; the recipient uses the link of the e-mail).
#[utoipa::path(
    get,
    path = "/api/v1/federation/fallback/{id}/files/{position}",
    tag = "federation",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Id of the delivery"),
        ("position" = u32, Path, description = "Position of the file, starting at 0"),
    ),
    responses(
        (status = 200, description = "The content of the file, with its media type"),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such file, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage is not available",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn download_fallback_file(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path((id, position)): Path<(String, i32)>,
) -> Result<Response, ApiError> {
    identity.require(Permission::DocumentsRead)?;
    let federation = enabled(&state)?;
    let delivery = find(federation, &id).await?;
    let file = federation
        .fallback
        .file(delivery.id, position)
        .await?
        .ok_or_else(|| ApiError::not_found("the delivery has no such file"))?;
    file_response(store(&state)?, &as_document_file(file)).await
}

fn as_document_file(
    file: StoredFallbackFile,
) -> fedifinance_infra::federation_documents::StoredFile {
    fedifinance_infra::federation_documents::StoredFile {
        position: file.position,
        role: file.role,
        media_type: file.media_type,
        name: file.name,
        sha256: file.sha256,
        size: file.size,
        storage_key: file.storage_key,
    }
}

/// Sends the e-mail again with a new link: the former link stops working, and the term starts anew. The hint follows
/// the current setting of the tenant.
#[utoipa::path(
    post,
    path = "/api/v1/federation/fallback/{id}/resend",
    tag = "federation",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Id of the delivery")),
    responses(
        (status = 200, description = "The e-mail was sent", body = FallbackDetail),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.release is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no such delivery, or the federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The company is not configured",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The mail server refused the e-mail",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The mail server is not configured",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn resend_fallback(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<FallbackDetail>, ApiError> {
    identity.require(Permission::DocumentsRelease)?;
    let federation = enabled(&state)?;
    mailer(federation)?;
    let delivery = find(federation, &id).await?;
    company(federation).await?;
    let token = new_token()?;
    let renewed = federation
        .fallback
        .renew_token(
            delivery.id,
            &token_hash(&token),
            OffsetDateTime::now_utc() + Duration::days(i64::from(DEFAULT_VALID_DAYS)),
            federation.fallback.invite_hint().await?,
        )
        .await?;
    if !renewed {
        return Err(ApiError::not_found("there is no such delivery"));
    }
    let delivery = find(federation, &id).await?;
    audit(
        federation,
        &identity.actor(),
        "federation.fallback_resent",
        &delivery.id.to_string(),
        json!({ "invite_hint": delivery.invite_hint }),
    )
    .await?;
    send_mail(federation, &delivery, &token).await?;
    let delivery = find(federation, &id).await?;
    Ok(Json(detail(federation, delivery).await?))
}

/// The setting of the tenant for the hint in the e-mails.
#[utoipa::path(
    get,
    path = "/api/v1/federation/fallback/settings",
    tag = "federation",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The settings", body = FallbackSettings),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_settings(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Json<FallbackSettings>, ApiError> {
    identity.require(Permission::DocumentsRead)?;
    let federation = enabled(&state)?;
    Ok(Json(FallbackSettings {
        invite_hint: federation.fallback.invite_hint().await?,
    }))
}

/// Switches the hint "Rechnungen direkt empfangen mit FediFinance" in the e-mails on or off. It applies to e-mails that
/// are sent from now on.
#[utoipa::path(
    put,
    path = "/api/v1/federation/fallback/settings",
    tag = "federation",
    security(("bearer" = [])),
    request_body = FallbackSettings,
    responses(
        (status = 200, description = "The settings now in force", body = FallbackSettings),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission settings.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn put_settings(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(settings): ApiJson<FallbackSettings>,
) -> Result<Json<FallbackSettings>, ApiError> {
    identity.require(Permission::SettingsManage)?;
    let federation = enabled(&state)?;
    federation
        .fallback
        .set_invite_hint(settings.invite_hint)
        .await?;
    audit(
        federation,
        &identity.actor(),
        "federation.fallback_settings_changed",
        "fallback",
        json!({ "invite_hint": settings.invite_hint }),
    )
    .await?;
    Ok(Json(settings))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ShareParams {
    /// Only count deliveries created at or after this time (RFC 3339); default: all.
    pub since: Option<String>,
}

/// Which share of the invoices went through the federation (ActivityPub, state `delivered`) and which by e-mail
/// (fallback, state `sent`).
#[utoipa::path(
    get,
    path = "/api/v1/federation/delivery-share",
    tag = "federation",
    security(("bearer" = [])),
    params(ShareParams),
    responses(
        (status = 200, description = "The numbers", body = DeliveryShare),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission documents.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn delivery_share(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ShareParams>,
) -> Result<Json<DeliveryShare>, ApiError> {
    identity.require(Permission::DocumentsRead)?;
    let federation = enabled(&state)?;
    let since = match params.since.as_deref() {
        None => None,
        Some(text) => Some(
            OffsetDateTime::parse(text, &Rfc3339)
                .map_err(|_| field_error("since", "must be a time in RFC 3339"))?,
        ),
    };
    let federated = federation.documents.count_delivered(since).await?;
    let fallback = federation.fallback.count_sent(since).await?;
    Ok(Json(DeliveryShare::new(since, federated, fallback)))
}

/// The link of the e-mail: the file of a delivery, for everybody who knows the token. `404` for an unknown, expired
/// or replaced token, so that nothing can be learnt from the answer. Only the time of the first download is stored.
async fn download_by_link(
    State(state): State<AppState>,
    Path((token, position)): Path<(String, i32)>,
) -> Result<Response, ApiError> {
    let federation = enabled(&state)?;
    let not_found = || ApiError::not_found("there is no such file");
    if token.len() != TOKEN_LEN
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(not_found());
    }
    let (id, file) = federation
        .fallback
        .file_for_token(&token_hash(&token), position)
        .await?
        .ok_or_else(not_found)?;
    let mut response = file_response(store(&state)?, &as_document_file(file)).await?;
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if let Err(error) = federation.fallback.mark_downloaded(id).await {
        tracing::warn!(%error, %id, "fallback: the download could not be recorded");
    }
    Ok(response)
}

/// The links of the e-mails (outside of `/api/v1`; the token is the authorisation).
pub(super) fn public_routes() -> Router<AppState> {
    Router::new().route("/downloads/{token}/{position}", get(download_by_link))
}

/// Routes of the users.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/federation/fallback",
            get(list_fallback)
                .post(send_fallback)
                .layer(DefaultBodyLimit::max(SEND_BODY_LIMIT)),
        )
        .route(
            "/federation/fallback/settings",
            get(get_settings).put(put_settings),
        )
        .route("/federation/fallback/{id}", get(get_fallback))
        .route(
            "/federation/fallback/{id}/files/{position}",
            get(download_fallback_file),
        )
        .route("/federation/fallback/{id}/resend", post(resend_fallback))
        .route("/federation/delivery-share", get(delivery_share))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice<'a>(language: Language, links: &'a [(String, String)], hint: bool) -> Notice<'a> {
        Notice {
            language,
            company: "F1 GmbH",
            recipient_name: Some("Buyer GmbH"),
            invoice_number: "R-1",
            issue_date: "2026-12-01",
            currency: "EUR",
            gross_total: "1190.00",
            links,
            expires: OffsetDateTime::parse("2027-01-15T10:00:00Z", &Rfc3339).unwrap(),
            hint,
        }
    }

    #[test]
    fn the_hint_is_optional() {
        let links = vec![(
            "Rechnung (PDF)".to_owned(),
            "https://f1.com/downloads/t/0".to_owned(),
        )];
        let (subject, with) = render(&notice(Language::De, &links, true));
        let (_, without) = render(&notice(Language::De, &links, false));
        assert_eq!(subject, "Rechnung R-1 von F1 GmbH");
        assert!(with.contains("Rechnungen direkt empfangen mit FediFinance"));
        assert!(with.contains(PROJECT_URL));
        assert!(!without.contains("FediFinance"));
        assert!(!without.contains(PROJECT_URL));
        for text in [&with, &without] {
            assert!(text.contains("https://f1.com/downloads/t/0"));
            assert!(text.contains("01.12.2026"), "{text}");
            assert!(text.contains("15.01.2027"), "{text}");
            assert!(text.contains("Guten Tag Buyer GmbH,"), "{text}");
            assert!(!text.contains("<img"));
        }
    }

    #[test]
    fn english_variant() {
        let links = vec![(
            "Invoice (PDF)".to_owned(),
            "https://f1.com/downloads/t/0".to_owned(),
        )];
        let (subject, text) = render(&notice(Language::En, &links, true));
        assert_eq!(subject, "Invoice R-1 from F1 GmbH");
        assert!(
            text.contains("Receive invoices directly with FediFinance"),
            "{text}"
        );
        assert!(text.contains("2027-01-15"), "{text}");
    }

    #[test]
    fn control_characters_are_removed() {
        assert_eq!(clean("A\r\nBcc: x@y.z", 100), "ABcc: x@y.z");
        assert_eq!(clean("  abc  ", 2), "ab");
    }

    #[test]
    fn tokens_are_random_and_have_the_expected_length() {
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert_eq!(a.len(), TOKEN_LEN);
        assert_ne!(a, b);
        assert_eq!(token_hash(&a).len(), 64);
    }

    #[test]
    fn share_is_none_without_deliveries() {
        assert_eq!(DeliveryShare::new(None, 0, 0).federated_share, None);
        let share = DeliveryShare::new(None, 3, 1);
        assert_eq!((share.total, share.federated_share), (4, Some(0.75)));
    }

    #[test]
    fn validates_the_request() {
        let attachment = |role: &str| NewAttachment {
            role: role.to_owned(),
            media_type: "application/pdf".to_owned(),
            name: None,
            content_base64: STANDARD.encode(b"%PDF"),
        };
        let request = |email: &str, role: &str| SendFallback {
            recipient_email: email.to_owned(),
            recipient_name: None,
            invoice_number: "R-1".to_owned(),
            issue_date: "2026-12-01".to_owned(),
            currency: "EUR".to_owned(),
            gross_total: "10.00".to_owned(),
            language: None,
            valid_days: None,
            attachments: vec![attachment(role)],
        };
        assert!(check(request("a@b.de", "pdf")).is_ok());
        assert!(check(request("nonsense", "pdf")).is_err());
        assert!(check(request("a@b.de", "xml")).is_err());
        let mut bad = request("a@b.de", "pdf");
        bad.valid_days = Some(91);
        bad.currency = "eur".to_owned();
        assert!(check(bad).is_err());
    }
}
