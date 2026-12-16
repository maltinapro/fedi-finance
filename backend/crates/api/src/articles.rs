//! Articles and services (E04-10): the item master that documents pick prices, units and tax rates from. Every
//! change creates a new version (E04-05); articles are archived instead of deleted.
//! Reading needs `masterdata.read`, writing `masterdata.write`.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use fedifinance_domain::{auth::Permission, masterdata::Decimal};
use fedifinance_infra::masterdata::{EntityType, ListFilter, MasterData, Snapshot, Version};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, Problem},
    extract::{ApiJson, ApiQuery},
    masterdata::{Check, VersionMeta, parse_as_of, parse_id, restore, search_text},
    pagination::{Page, PageParams},
};

/// The data of an article or service. Amounts are decimal strings, never floating point numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ArticleData {
    #[schema(example = "Beratung")]
    pub name: String,
    /// Article number.
    pub sku: Option<String>,
    pub description: Option<String>,
    /// Unit of measure, e.g. `Std.` or `Stk.`
    #[schema(example = "Std.")]
    pub unit: String,
    /// Net unit price in the currency of the company (at most 4 decimal places; negative for discounts).
    #[schema(example = "120.00")]
    pub unit_price: String,
    /// Tax rate in percent, 0 to 100 (at most 2 decimal places).
    #[schema(example = "19")]
    pub tax_rate: String,
    /// Revenue account (Erlöskonto), digits only. Checked against the chart of accounts once that exists (E06).
    #[schema(example = "8400")]
    pub revenue_account: Option<String>,
    /// Archived articles are hidden from lists and selections but stay referenceable.
    #[serde(default)]
    pub archived: bool,
}

/// A version of an article.
#[derive(Debug, Serialize, ToSchema)]
pub struct Article {
    pub id: Uuid,
    #[serde(flatten)]
    pub meta: VersionMeta,
    #[serde(flatten)]
    pub data: ArticleData,
}

impl TryFrom<&Version> for Article {
    type Error = ApiError;

    fn try_from(version: &Version) -> Result<Self, ApiError> {
        Ok(Self {
            id: version.entity_id,
            meta: version.into(),
            data: restore(version)?,
        })
    }
}

/// One page of articles.
#[derive(Debug, Serialize, ToSchema)]
pub struct ArticlePage {
    pub items: Vec<Article>,
    pub page: u32,
    pub per_page: u32,
    /// Total number of matching articles over all pages.
    pub total: u64,
}

impl From<Page<Article>> for ArticlePage {
    fn from(page: Page<Article>) -> Self {
        Self {
            items: page.items,
            page: page.page,
            per_page: page.per_page,
            total: page.total,
        }
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
    /// Search term (name, article number, description).
    pub search: Option<String>,
    /// Include archived articles (default `false`).
    pub include_archived: Option<bool>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AsOfParams {
    /// Show the version that was valid at this time (RFC 3339, e.g. `2026-03-01T00:00:00Z`); default: current.
    pub as_of: Option<String>,
}

pub(crate) fn validate(mut data: ArticleData) -> Result<ArticleData, ApiError> {
    let mut check = Check::default();
    check.required("name", &mut data.name, 200);
    check.optional("sku", &mut data.sku, 50);
    check.optional("description", &mut data.description, 1000);
    check.required("unit", &mut data.unit, 20);
    data.unit_price = data.unit_price.trim().to_owned();
    if Decimal::parse(&data.unit_price, 4).is_none() {
        check.error(
            "unit_price",
            "must be a decimal number with at most 4 decimal places, e.g. 120.00",
        );
    }
    data.tax_rate = data.tax_rate.trim().to_owned();
    if !Decimal::parse(&data.tax_rate, 2)
        .is_some_and(|rate| !rate.is_negative() && rate.at_most(100))
    {
        check.error(
            "tax_rate",
            "must be a percentage between 0 and 100 with at most 2 decimal places, e.g. 19",
        );
    }
    check.optional_format(
        "revenue_account",
        &mut data.revenue_account,
        10,
        |account| account.bytes().all(|b| b.is_ascii_digit()),
        "must consist of digits only",
    );
    check.finish()?;
    Ok(data)
}

pub(crate) fn snapshot(data: &ArticleData) -> Result<Snapshot, ApiError> {
    Ok(Snapshot {
        title: data.name.clone(),
        search: search_text([
            Some(data.name.as_str()),
            data.sku.as_deref(),
            data.description.as_deref(),
        ]),
        archived: data.archived,
        data: serde_json::to_value(data).map_err(ApiError::internal)?,
    })
}

/// Lists the current articles (ordered by name).
#[utoipa::path(
    get,
    path = "/api/v1/articles",
    tag = "articles",
    security(("bearer" = [])),
    params(ListParams),
    responses(
        (status = 200, description = "One page of articles", body = ArticlePage),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid parameters",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn list_articles(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Json<ArticlePage>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let page = PageParams {
        page: params.page,
        per_page: params.per_page,
    }
    .validate()?;
    let filter = ListFilter {
        search: params
            .search
            .as_deref()
            .map(|term| term.trim().to_lowercase())
            .filter(|term| !term.is_empty()),
        flag: None,
        property: None,
        include_archived: params.include_archived.unwrap_or(false),
    };
    let (versions, total) = MasterData::new(state.db)
        .list(EntityType::Article, &filter, page.limit(), page.offset())
        .await?;
    let items = versions
        .iter()
        .map(Article::try_from)
        .collect::<Result<_, _>>()?;
    Ok(Json(Page::new(items, page, total).into()))
}

/// Creates an article.
#[utoipa::path(
    post,
    path = "/api/v1/articles",
    tag = "articles",
    security(("bearer" = [])),
    request_body = ArticleData,
    responses(
        (status = 201, description = "The article was created", body = Article),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn create_article(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<ArticleData>,
) -> Result<(StatusCode, Json<Article>), ApiError> {
    identity.require(Permission::MasterDataWrite)?;
    let data = validate(request)?;
    let saved = MasterData::new(state.db)
        .save(
            EntityType::Article,
            Uuid::new_v4(),
            &snapshot(&data)?,
            &identity.actor(),
            true,
        )
        .await?
        .ok_or_else(|| ApiError::internal("the article was not created"))?;
    Ok((
        StatusCode::CREATED,
        Json(Article::try_from(&saved.version)?),
    ))
}

/// One article: the current version or the one valid at `as_of`.
#[utoipa::path(
    get,
    path = "/api/v1/articles/{id}",
    tag = "articles",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Article id"), AsOfParams),
    responses(
        (status = 200, description = "The article", body = Article),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The article does not exist (or did not at `as_of`)",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid `as_of`",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn get_article(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
    ApiQuery(params): ApiQuery<AsOfParams>,
) -> Result<Json<Article>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let id = parse_id("article", &id)?;
    let as_of = parse_as_of(params.as_of.as_deref())?;
    let version = MasterData::new(state.db)
        .get(EntityType::Article, id, as_of)
        .await?
        .ok_or_else(|| ApiError::not_found("the article does not exist"))?;
    Ok(Json(Article::try_from(&version)?))
}

/// Replaces the data of an article by a new version (saving unchanged data creates none). Set `archived` to hide
/// the article; articles are never deleted.
#[utoipa::path(
    put,
    path = "/api/v1/articles/{id}",
    tag = "articles",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Article id")),
    request_body = ArticleData,
    responses(
        (status = 200, description = "The current version of the article", body = Article),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.write is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The article does not exist",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn update_article(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
    ApiJson(request): ApiJson<ArticleData>,
) -> Result<Json<Article>, ApiError> {
    identity.require(Permission::MasterDataWrite)?;
    let id = parse_id("article", &id)?;
    let data = validate(request)?;
    let saved = MasterData::new(state.db)
        .save(
            EntityType::Article,
            id,
            &snapshot(&data)?,
            &identity.actor(),
            false,
        )
        .await?
        .ok_or_else(|| ApiError::not_found("the article does not exist"))?;
    Ok(Json(Article::try_from(&saved.version)?))
}

/// All versions of an article, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/articles/{id}/history",
    tag = "articles",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Article id")),
    responses(
        (status = 200, description = "The versions of the article", body = Vec<Article>),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.read is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The article does not exist",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn article_history(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    Path(id): Path<String>,
) -> Result<Json<Vec<Article>>, ApiError> {
    identity.require(Permission::MasterDataRead)?;
    let id = parse_id("article", &id)?;
    let versions = MasterData::new(state.db)
        .history(EntityType::Article, id)
        .await?;
    if versions.is_empty() {
        return Err(ApiError::not_found("the article does not exist"));
    }
    Ok(Json(
        versions
            .iter()
            .map(Article::try_from)
            .collect::<Result<_, _>>()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data(overrides: serde_json::Value) -> Result<ArticleData, ApiError> {
        let mut value =
            json!({"name": " Beratung ", "unit": "Std.", "unit_price": "120.00", "tax_rate": "19"});
        for (key, field) in overrides.as_object().unwrap() {
            value[key] = field.clone();
        }
        validate(serde_json::from_value(value).unwrap())
    }

    #[test]
    fn valid_articles_are_trimmed() {
        let data = data(json!({"revenue_account": " 8400 ", "sku": ""})).unwrap();
        assert_eq!(data.name, "Beratung");
        assert_eq!(data.revenue_account.as_deref(), Some("8400"));
        assert_eq!(data.sku, None);
        assert!(data_ok(json!({"unit_price": "-5", "tax_rate": "0"})));
        assert!(data_ok(json!({"unit_price": "0.0125", "tax_rate": "100"})));
    }

    fn data_ok(overrides: serde_json::Value) -> bool {
        data(overrides).is_ok()
    }

    #[test]
    fn amounts_must_be_exact_decimal_strings() {
        for (field, value) in [
            ("unit_price", "12,5"),
            ("unit_price", "1.23456"),
            ("unit_price", ""),
            ("tax_rate", "-1"),
            ("tax_rate", "100.01"),
            ("tax_rate", "19.123"),
            ("tax_rate", "abc"),
            ("revenue_account", "84a0"),
        ] {
            let problem = data(json!({ field: value })).unwrap_err().into_problem();
            assert_eq!(problem.errors.len(), 1, "{field} = {value}");
            assert_eq!(problem.errors[0].field, field);
        }
    }

    #[test]
    fn amounts_given_as_numbers_are_rejected() {
        let result: Result<ArticleData, _> = serde_json::from_value(
            json!({"name": "x", "unit": "Stk.", "unit_price": 12.5, "tax_rate": "19"}),
        );
        assert!(result.is_err());
    }
}
