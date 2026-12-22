//! OpenAPI specification (E01-06). Exported with `fedifinance-api openapi` into `backend/openapi.json`,
//! from which the frontend generates its TypeScript types (`npm run api:generate`).

use utoipa::{
    Modify, OpenApi,
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
};

use crate::{accounts, articles, company, error, partners, routes, users};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "FediFinance API",
        description = "REST API of a FediFinance server. Errors are returned as RFC 9457 problem details.",
        license(name = "MIT")
    ),
    paths(
        routes::health,
        routes::ready,
        routes::version,
        routes::me,
        routes::openapi_json,
        users::list_users,
        users::create_user,
        users::get_user,
        users::update_user,
        company::get_company,
        company::put_company,
        company::company_history,
        company::tenant,
        crate::branding::upload_logo,
        crate::branding::delete_logo,
        crate::branding::get_tenant_logo,
        crate::branding::upload_signature,
        crate::branding::delete_signature,
        crate::branding::get_signature,
        partners::list_partners,
        partners::create_partner,
        partners::get_partner,
        partners::update_partner,
        partners::partner_history,
        crate::federation::partners::add_federated_partner,
        articles::list_articles,
        articles::create_article,
        articles::get_article,
        articles::update_article,
        articles::article_history,
        accounts::list_accounts,
        accounts::create_account,
        accounts::get_account,
        accounts::update_account,
        accounts::import_chart,
        accounts::reset_chart,
        crate::import::import_partners_csv,
        crate::import::export_partners_csv,
        crate::import::import_pdfcraft,
        crate::vat::check_vat_id,
        crate::vat::vat_check_history,
        crate::notifications::list_notifications,
        crate::notifications::mark_notification_read,
        crate::notifications::mark_all_notifications_read,
        crate::federation::webfinger,
        crate::federation::nodeinfo_links,
        crate::federation::nodeinfo_document,
        crate::federation::actor_document,
        crate::federation::inbox::receive,
        crate::federation::inbox::outbox,
        crate::federation::admin::list_keys,
        crate::federation::admin::rotate_key,
        crate::federation::blocks::list_blocks,
        crate::federation::blocks::block_domain,
        crate::federation::blocks::unblock_domain,
        crate::federation::links::list_links,
        crate::federation::links::request_link,
        crate::federation::links::accept_link,
        crate::federation::links::reject_link,
        crate::federation::links::remove_link,
        crate::federation::sync::partner_company,
        crate::federation::sync::sync_partner,
        crate::federation::documents::invoice_object,
        crate::federation::documents::invoice_attachment,
        crate::federation::documents::create_document,
        crate::federation::documents::list_documents,
        crate::federation::documents::get_document,
        crate::federation::documents::download_file,
        crate::federation::documents::report_document,
        crate::federation::fallback::send_fallback,
        crate::federation::fallback::list_fallback,
        crate::federation::fallback::get_fallback,
        crate::federation::fallback::download_fallback_file,
        crate::federation::fallback::resend_fallback,
        crate::federation::fallback::get_settings,
        crate::federation::fallback::put_settings,
        crate::federation::fallback::delivery_share,
        crate::federation::deliveries::list_deliveries,
        crate::federation::deliveries::retry_delivery
    ),
    components(schemas(
        error::Problem,
        error::FieldError,
        routes::Status,
        routes::VersionInfo,
        routes::Me,
        users::User,
        users::UserPage,
        users::CreateUser,
        users::UpdateUser,
        crate::masterdata::Address,
        crate::masterdata::VersionMeta,
        company::Company,
        company::CompanyData,
        company::LegalForm,
        company::BankAccount,
        company::Appearance,
        company::ImageType,
        company::StoredImage,
        company::Tenant,
        partners::Partner,
        partners::PartnerData,
        partners::PartnerPage,
        partners::Contact,
        partners::EInvoiceProfile,
        partners::PartnerSource,
        crate::federation::partners::AddFederatedPartner,
        crate::federation::partners::FederatedPartner,
        articles::Article,
        articles::ArticleData,
        articles::ArticlePage,
        accounts::Account,
        accounts::AccountKind,
        accounts::AccountPage,
        accounts::NewAccount,
        accounts::AccountUpdate,
        accounts::ImportChart,
        accounts::ChartImported,
        accounts::ChartReset,
        crate::vat::VatCheckRequest,
        crate::vat::VatCheckResult,
        crate::vat::Outcome,
        crate::notifications::Notification,
        crate::notifications::NotificationPage,
        crate::notifications::MarkedRead,
        crate::federation::admin::FederationKey,
        crate::federation::admin::FederationKeys,
        crate::federation::admin::RotateKey,
        crate::federation::admin::KeyRotation,
        crate::federation::blocks::BlockedDomain,
        crate::federation::blocks::BlockedDomains,
        crate::federation::blocks::BlockDomain,
        crate::federation::links::PartnerLink,
        crate::federation::links::PartnerLinks,
        crate::federation::links::PartnerLinkState,
        crate::federation::links::RequestLink,
        crate::federation::sync::PartnerCompany,
        crate::federation::documents::NewAttachment,
        crate::federation::documents::SendInvoice,
        crate::federation::documents::DocumentItem,
        crate::federation::documents::DocumentPage,
        crate::federation::documents::DocumentFile,
        crate::federation::documents::DocumentStatus,
        crate::federation::documents::DocumentDetail,
        crate::federation::documents::ReportStatus,
        crate::federation::fallback::SendFallback,
        crate::federation::fallback::FallbackItem,
        crate::federation::fallback::FallbackDetail,
        crate::federation::fallback::FallbackPage,
        crate::federation::fallback::FallbackSettings,
        crate::federation::fallback::DeliveryShare,
        crate::federation::deliveries::DeliveryItem,
        crate::federation::deliveries::DeliveryCounts,
        crate::federation::deliveries::DeliveryPage
    )),
    modifiers(&BearerAuth),
    tags(
        (name = "operations", description = "Probes for the orchestrator"),
        (name = "meta", description = "Information about the API itself"),
        (name = "identity", description = "Authenticated user, roles and permissions"),
        (name = "users", description = "User management (requires the permission users.manage)"),
        (name = "company", description = "The company's own master data, versioned (reading: masterdata.read, writing: settings.manage)"),
        (name = "partners", description = "Business partners, versioned (reading: masterdata.read, writing: masterdata.write)"),
        (name = "articles", description = "Articles and services, versioned (reading: masterdata.read, writing: masterdata.write)"),
        (name = "accounts", description = "Chart of accounts: SKR03/SKR04 as data, account management and types (reading: bookings.read, writing: bookings.write)"),
        (name = "import", description = "Import and export of master data (CSV, PDFCraft backup)"),
        (name = "vat-checks", description = "Checks of VAT identification numbers (format, check digit, VIES)"),
        (name = "notifications", description = "Notifications of the signed-in user"),
        (name = "federation", description = "Discovery for other instances: WebFinger, NodeInfo and the actor of the company, the signed inbox and the outbox (public, outside of /api/v1); signing keys and their rotation and the links to partner instances (the partner handshake) and the company data of linked partners (requires the permission federation.manage or masterdata.read)")
    )
)]
pub struct ApiDoc;

/// Declares the `bearer` security scheme: an access token (JWT) of the tenant's identity provider in the `Authorization` header.
struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        openapi
            .components
            .get_or_insert_default()
            .add_security_scheme(
                "bearer",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .description(Some(
                            "Access token issued by the tenant's identity provider (Authorization Code + PKCE).",
                        ))
                        .build(),
                ),
            );
    }
}

/// The specification as pretty-printed JSON with a trailing newline (the format of `backend/openapi.json`).
pub fn spec_json() -> String {
    let mut json = ApiDoc::openapi()
        .to_pretty_json()
        .expect("OpenAPI serialises to JSON");
    json.push('\n');
    json
}
