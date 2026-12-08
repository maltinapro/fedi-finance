//! Logo and signature image of the company (E04-01, E04-13), stored in the bucket `data` under
//! `branding/<kind>/<sha256>`. The objects are never deleted: older versions of the company (and the documents issued
//! with them) keep pointing at their image.
//!
//! Uploading and removing needs `settings.manage`. The logo is readable by every signed-in user (shell), the
//! signature only with `masterdata.read`. The browser loads both with its bearer token, never from S3 directly.

use axum::{
    Json,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use fedifinance_domain::auth::Permission;
use fedifinance_infra::masterdata::{COMPANY_ID, EntityType, MasterData};
use ring::digest;

use crate::{
    AppState,
    auth::Authenticated,
    company::{self, Company, CompanyData, ImageType, StoredImage},
    error::{ApiError, FieldError, Problem},
    masterdata::restore,
    storage::DataStore,
};

/// Largest accepted image (PDFCraft allows 300 KiB for its logo).
pub const IMAGE_BODY_LIMIT: usize = 1024 * 1024;

/// Which image of the company.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Logo,
    Signature,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Self::Logo => "logo",
            Self::Signature => "signature",
        }
    }

    fn slot(self, data: &mut CompanyData) -> &mut Option<StoredImage> {
        match self {
            Self::Logo => &mut data.appearance.logo,
            Self::Signature => &mut data.appearance.signature,
        }
    }
}

/// Object key of an image in the bucket `data`.
pub fn object_key(kind: Kind, sha256: &str) -> String {
    format!("branding/{}/{sha256}", kind.name())
}

fn store(state: &AppState) -> Result<&DataStore, ApiError> {
    state.data_store.as_deref().ok_or_else(|| {
        ApiError::unavailable("the file storage is not configured (FEDIFINANCE_S3_ENDPOINT)")
    })
}

/// Checks an uploaded image and stores it; returns the reference for the company data.
pub async fn store_image(
    store: &DataStore,
    kind: Kind,
    field: &str,
    bytes: Vec<u8>,
) -> Result<StoredImage, ApiError> {
    if bytes.is_empty() {
        return Err(ApiError::validation(vec![FieldError::new(
            field,
            "the image is empty",
        )]));
    }
    if bytes.len() > IMAGE_BODY_LIMIT {
        return Err(ApiError::validation(vec![FieldError::new(
            field,
            format!("the image must be at most {IMAGE_BODY_LIMIT} bytes"),
        )]));
    }
    let Some(media_type) = ImageType::sniff(&bytes) else {
        return Err(ApiError::validation(vec![FieldError::new(
            field,
            "must be a PNG or JPEG image",
        )]));
    };
    let sha256: String = digest::digest(&digest::SHA256, &bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let size = u32::try_from(bytes.len()).map_err(ApiError::internal)?;
    store
        .put(&object_key(kind, &sha256), media_type.as_str(), bytes)
        .await
        .map_err(|error| {
            tracing::error!(%error, "cannot store the image");
            ApiError::unavailable("the file storage is not reachable")
        })?;
    Ok(StoredImage {
        sha256,
        media_type,
        size,
    })
}

async fn set_image(
    state: AppState,
    identity: &crate::auth::Identity,
    kind: Kind,
    image: Option<StoredImage>,
) -> Result<Json<Company>, ApiError> {
    // Read and write under the entity lock, so that a concurrent upload or company update is not overwritten.
    let saved = MasterData::new(state.db.clone())
        .update(
            EntityType::Company,
            COMPANY_ID,
            &identity.actor(),
            false,
            |current| {
                let current =
                    current.ok_or_else(|| ApiError::not_found("the company is not configured"))?;
                let mut data: CompanyData = restore(current)?;
                *kind.slot(&mut data) = image;
                company::snapshot(&data)
            },
        )
        .await?
        .ok_or_else(|| ApiError::not_found("the company is not configured"))?;
    Ok(Json(Company::try_from(&saved.version)?))
}

async fn upload(
    state: AppState,
    identity: crate::auth::Identity,
    kind: Kind,
    body: Bytes,
) -> Result<Json<Company>, ApiError> {
    identity.require(Permission::SettingsManage)?;
    let store = store(&state)?;
    // Check the company first so that no orphaned object is written.
    MasterData::new(state.db.clone())
        .get(EntityType::Company, COMPANY_ID, None)
        .await?
        .ok_or_else(|| ApiError::not_found("the company is not configured"))?;
    let image = store_image(store, kind, "file", body.to_vec()).await?;
    set_image(state, &identity, kind, Some(image)).await
}

async fn remove(
    state: AppState,
    identity: crate::auth::Identity,
    kind: Kind,
) -> Result<Json<Company>, ApiError> {
    identity.require(Permission::SettingsManage)?;
    set_image(state, &identity, kind, None).await
}

async fn download(state: AppState, kind: Kind, headers: &HeaderMap) -> Result<Response, ApiError> {
    let store = store(&state)?;
    let version = MasterData::new(state.db.clone())
        .get(EntityType::Company, COMPANY_ID, None)
        .await?;
    let image = match &version {
        Some(version) => kind.slot(&mut restore::<CompanyData>(version)?).take(),
        None => None,
    }
    .ok_or_else(|| ApiError::not_found(format!("the company has no {}", kind.name())))?;
    let etag = format!("\"{}\"", image.sha256);
    let cache = [
        (header::ETAG, etag.clone()),
        (header::CACHE_CONTROL, "private, no-cache".to_owned()),
    ];
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(',').any(|tag| tag.trim() == etag));
    if matches {
        return Ok((StatusCode::NOT_MODIFIED, cache).into_response());
    }
    let object = store
        .get(&object_key(kind, &image.sha256), IMAGE_BODY_LIMIT as u64)
        .await
        .map_err(|error| {
            tracing::error!(%error, "cannot read the image");
            ApiError::unavailable("the file storage is not reachable")
        })?
        .ok_or_else(|| ApiError::not_found(format!("the {} file is missing", kind.name())))?;
    let mut response = (StatusCode::OK, cache, object.bytes).into_response();
    let response_headers = response.headers_mut();
    response_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(image.media_type.as_str()),
    );
    response_headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    Ok(response)
}

/// Uploads the logo (PNG or JPEG, at most 1 MiB, raw bytes as the request body) and creates a new company version.
#[utoipa::path(
    put,
    path = "/api/v1/company/logo",
    tag = "company",
    security(("bearer" = [])),
    request_body(content = Vec<u8>, content_type = "image/png",
        description = "The image (PNG or JPEG; the type is recognised from the content)"),
    responses(
        (status = 200, description = "The current version of the company", body = Company),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission settings.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The company is not configured yet",
            body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The image is larger than 1 MiB",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Not a PNG or JPEG image",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage is not configured or not reachable",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn upload_logo(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    body: Bytes,
) -> Result<Json<Company>, ApiError> {
    upload(state, identity, Kind::Logo, body).await
}

/// Removes the logo from the company (new version); the file stays for older versions.
#[utoipa::path(
    delete,
    path = "/api/v1/company/logo",
    tag = "company",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The current version of the company", body = Company),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission settings.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The company is not configured yet",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn delete_logo(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Json<Company>, ApiError> {
    remove(state, identity, Kind::Logo).await
}

/// Uploads the signature image (PNG or JPEG, at most 1 MiB) and creates a new company version.
#[utoipa::path(
    put,
    path = "/api/v1/company/signature",
    tag = "company",
    security(("bearer" = [])),
    request_body(content = Vec<u8>, content_type = "image/png",
        description = "The image (PNG or JPEG; the type is recognised from the content)"),
    responses(
        (status = 200, description = "The current version of the company", body = Company),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission settings.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The company is not configured yet",
            body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The image is larger than 1 MiB",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Not a PNG or JPEG image",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage is not configured or not reachable",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn upload_signature(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    body: Bytes,
) -> Result<Json<Company>, ApiError> {
    upload(state, identity, Kind::Signature, body).await
}

/// Removes the signature image from the company (new version); the file stays for older versions.
#[utoipa::path(
    delete,
    path = "/api/v1/company/signature",
    tag = "company",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The current version of the company", body = Company),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission settings.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The company is not configured yet",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn delete_signature(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
) -> Result<Json<Company>, ApiError> {
    remove(state, identity, Kind::Signature).await
}

/// The current signature image. Answers `304` for a matching `If-None-Match` (the ETag is the SHA-256).
#[utoipa::path(
    get,
    path = "/api/v1/company/signature",
    tag = "company",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The image", content(
            (Vec<u8> = "image/png"),
            (Vec<u8> = "image/jpeg")
        )),
        (status = 304, description = "The cached image is current"),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no signature image",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage is not configured or not reachable",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_signature(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    download(state, Kind::Signature, &headers).await
}

/// The current logo of the tenant, for every signed-in user. `v` (from `logo_url`) only busts caches. Answers `304`
/// for a matching `If-None-Match` (the ETag is the SHA-256).
#[utoipa::path(
    get,
    path = "/api/v1/tenant/logo",
    tag = "company",
    security(("bearer" = [])),
    params(("v" = Option<String>, Query, description = "Version from `logo_url`, ignored")),
    responses(
        (status = 200, description = "The image", content(
            (Vec<u8> = "image/png"),
            (Vec<u8> = "image/jpeg")
        )),
        (status = 304, description = "The cached image is current"),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "There is no logo",
            body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The file storage is not configured or not reachable",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_tenant_logo(
    State(state): State<AppState>,
    Authenticated(_identity): Authenticated,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    download(state, Kind::Logo, &headers).await
}

/// The routes of this module; uploads get a body limit of their own.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, put};
    let limit = || DefaultBodyLimit::max(IMAGE_BODY_LIMIT);
    axum::Router::new()
        .route(
            "/company/logo",
            put(upload_logo).layer(limit()).delete(delete_logo),
        )
        .route(
            "/company/signature",
            put(upload_signature)
                .layer(limit())
                .delete(delete_signature)
                .get(get_signature),
        )
        .route("/tenant/logo", get(get_tenant_logo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_recognised_by_content() {
        assert_eq!(
            ImageType::sniff(b"\x89PNG\r\n\x1a\n...."),
            Some(ImageType::Png)
        );
        assert_eq!(
            ImageType::sniff(&[0xff, 0xd8, 0xff, 0xe0]),
            Some(ImageType::Jpeg)
        );
        assert_eq!(ImageType::sniff(b"<svg xmlns=\"\"/>"), None);
        assert_eq!(ImageType::sniff(b"%PDF-1.7"), None);
    }

    #[test]
    fn keys_are_separated_by_kind() {
        assert_eq!(object_key(Kind::Logo, "ab"), "branding/logo/ab");
        assert_eq!(object_key(Kind::Signature, "ab"), "branding/signature/ab");
    }
}
