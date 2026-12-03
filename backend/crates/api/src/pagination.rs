//! Pagination convention for list endpoints (E01-05): `?page=1&per_page=25`, response envelope [`Page`].

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::{ApiError, FieldError};

pub const DEFAULT_PER_PAGE: u32 = 25;
pub const MAX_PER_PAGE: u32 = 100;

/// Query parameters of list endpoints.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageParams {
    /// Page number, starting at 1 (default 1).
    pub page: Option<u32>,
    /// Items per page, 1 to 100 (default 25).
    pub per_page: Option<u32>,
}

/// Validated pagination request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    pub page: u32,
    pub per_page: u32,
}

impl PageRequest {
    /// Maximum number of rows to fetch (`LIMIT`).
    pub fn limit(&self) -> i64 {
        i64::from(self.per_page)
    }

    /// Number of rows to skip (`OFFSET`).
    pub fn offset(&self) -> i64 {
        i64::from(self.page - 1) * i64::from(self.per_page)
    }
}

impl PageParams {
    /// Applies defaults and validates the ranges; all violations are reported at once.
    pub fn validate(&self) -> Result<PageRequest, ApiError> {
        let page = self.page.unwrap_or(1);
        let per_page = self.per_page.unwrap_or(DEFAULT_PER_PAGE);
        let mut errors = Vec::new();
        if page < 1 {
            errors.push(FieldError::new("page", "must be at least 1"));
        }
        if !(1..=MAX_PER_PAGE).contains(&per_page) {
            errors.push(FieldError::new(
                "per_page",
                format!("must be between 1 and {MAX_PER_PAGE}"),
            ));
        }
        if errors.is_empty() {
            Ok(PageRequest { page, per_page })
        } else {
            Err(ApiError::validation(errors))
        }
    }
}

/// Response envelope of list endpoints.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub per_page: u32,
    /// Total number of items over all pages.
    pub total: u64,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, request: PageRequest, total: u64) -> Self {
        Self {
            items,
            page: request.page,
            per_page: request.per_page,
            total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_apply() {
        let request = PageParams::default().validate().unwrap();
        assert_eq!(
            request,
            PageRequest {
                page: 1,
                per_page: 25
            }
        );
        assert_eq!((request.limit(), request.offset()), (25, 0));
    }

    #[test]
    fn offset_follows_the_page() {
        let request = PageParams {
            page: Some(3),
            per_page: Some(10),
        }
        .validate()
        .unwrap();
        assert_eq!((request.limit(), request.offset()), (10, 20));
    }

    #[test]
    fn out_of_range_values_are_reported_together() {
        let error = PageParams {
            page: Some(0),
            per_page: Some(101),
        }
        .validate()
        .unwrap_err()
        .into_problem();
        assert_eq!(error.status, 422);
        assert_eq!(error.errors.len(), 2);
    }

    #[test]
    fn page_envelope_carries_the_request() {
        let request = PageRequest {
            page: 2,
            per_page: 5,
        };
        let page = Page::new(vec![1, 2], request, 7);
        assert_eq!((page.page, page.per_page, page.total), (2, 5, 7));
    }
}
