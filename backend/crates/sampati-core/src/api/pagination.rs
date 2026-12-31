// SPDX-License-Identifier: AGPL-3.0-or-later
//! Shared server-side pagination for dashboard list endpoints.
//!
//! The wire shape stays a plain JSON array (existing clients keep working);
//! the total matching the filters travels in `X-Total-Count` alongside
//! `X-Limit`, `X-Offset` and `X-Total-Pages`. Callers may page with
//! `limit`/`offset` (the public API spelling) or `page`/`per_page`.

use axum::http::{HeaderMap, HeaderValue};

use crate::api::error::ApiError;

pub const DEFAULT_LIMIT: i64 = 50;
pub const MAX_LIMIT: i64 = 100;
/// Evidence rows can be large, but the old endpoint already allowed 500.
pub const MAX_EVIDENCE_LIMIT: i64 = 500;
const MAX_OFFSET: i64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub limit: i64,
    pub offset: i64,
}

/// Resolve `limit`/`offset` or `page`/`per_page` into one page window.
/// Out-of-range values are clamped rather than rejected so older clients
/// asking for a bigger page keep getting data, just one page of it.
pub fn resolve_page(
    limit: Option<i64>,
    offset: Option<i64>,
    page: Option<i64>,
    per_page: Option<i64>,
    max_limit: i64,
) -> Result<Page, ApiError> {
    let limit = per_page
        .or(limit)
        .unwrap_or(DEFAULT_LIMIT)
        .clamp(1, max_limit.max(1));
    let offset = match (offset, page) {
        (Some(o), _) => o,
        (None, Some(p)) => {
            if p < 1 {
                return Err(ApiError::bad_request("page must be at least 1"));
            }
            (p - 1).saturating_mul(limit)
        }
        (None, None) => 0,
    }
    .clamp(0, MAX_OFFSET);
    Ok(Page { limit, offset })
}

pub fn page_headers(total: i64, page: Page) -> HeaderMap {
    let total_pages = if total <= 0 {
        0
    } else {
        (total + page.limit - 1) / page.limit
    };
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("x-total-count", total),
        ("x-limit", page.limit),
        ("x-offset", page.offset),
        ("x-total-pages", total_pages),
    ] {
        if let Ok(v) = HeaderValue::from_str(&value.to_string()) {
            headers.insert(name, v);
        }
    }
    headers
}

/// Escape a user search term for `LIKE ... ESCAPE '\'` and wrap it in `%`.
pub fn like_pattern(term: &str) -> String {
    let mut out = String::with_capacity(term.len() + 2);
    out.push('%');
    for ch in term.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('%');
    out
}

/// Trim an optional filter; empty means "no filter" (existing behaviour).
pub fn clean(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_first_page_of_fifty() {
        let p = resolve_page(None, None, None, None, MAX_LIMIT).unwrap();
        assert_eq!(
            p,
            Page {
                limit: 50,
                offset: 0
            }
        );
    }

    #[test]
    fn page_and_per_page_map_to_offset() {
        let p = resolve_page(None, None, Some(3), Some(25), MAX_LIMIT).unwrap();
        assert_eq!(
            p,
            Page {
                limit: 25,
                offset: 50
            }
        );
    }

    #[test]
    fn limit_is_clamped_not_rejected() {
        let p = resolve_page(Some(10_000), Some(-5), None, None, MAX_LIMIT).unwrap();
        assert_eq!(
            p,
            Page {
                limit: 100,
                offset: 0
            }
        );
    }

    #[test]
    fn page_zero_is_rejected() {
        assert!(resolve_page(None, None, Some(0), None, MAX_LIMIT).is_err());
    }

    #[test]
    fn like_pattern_escapes_wildcards() {
        assert_eq!(like_pattern("50%_\\"), "%50\\%\\_\\\\%");
    }

    #[test]
    fn headers_carry_total_and_pages() {
        let h = page_headers(
            986,
            Page {
                limit: 50,
                offset: 0,
            },
        );
        assert_eq!(h.get("x-total-count").unwrap(), "986");
        assert_eq!(h.get("x-total-pages").unwrap(), "20");
        let empty = page_headers(
            0,
            Page {
                limit: 50,
                offset: 0,
            },
        );
        assert_eq!(empty.get("x-total-pages").unwrap(), "0");
    }
}
