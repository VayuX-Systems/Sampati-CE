use std::io::Write;

use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, Method, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::AppState;
use crate::api::auth::extract_bearer_or_cookie;

fn extract_origin_from_headers(headers: &axum::http::HeaderMap) -> Option<String> {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        return Some(origin.trim().trim_end_matches('/').to_string());
    }
    if let Some(referer) = headers.get(header::REFERER).and_then(|v| v.to_str().ok())
        && let Ok(parsed) = reqwest::Url::parse(referer)
    {
        let scheme = parsed.scheme();
        if let Some(host) = parsed.host_str() {
            let port_part = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
            return Some(format!("{scheme}://{host}{port_part}"));
        }
    }
    None
}

/// Dashboard list/overview GETs whose JSON may be compressed and
/// revalidated with an ETag. Everything else under /v1/ stays no-store:
/// auth, secrets and downloads are never cached or compressed here.
fn is_cacheable_list_get(method: &Method, path: &str) -> bool {
    method == Method::GET
        && matches!(
            path,
            "/v1/findings"
                | "/v1/controls"
                | "/v1/controls/summary"
                | "/v1/evidence"
                | "/v1/evidence/manual"
                | "/v1/overview"
                | "/v1/frameworks"
        )
}

const COMPRESS_MIN_BYTES: usize = 1024;
const COMPRESS_MAX_BYTES: usize = 32 * 1024 * 1024;

fn accepts_gzip(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',').any(|part| {
                let mut pieces = part.trim().split(';');
                let coding = pieces.next().unwrap_or("").trim();
                // Honour an explicit q=0 refusal.
                let refused = pieces.any(|p| {
                    let p = p.trim();
                    p == "q=0" || p == "q=0.0" || p == "q=0.00" || p == "q=0.000"
                });
                (coding.eq_ignore_ascii_case("gzip") || coding == "*") && !refused
            })
        })
}

/// Add ETag revalidation and gzip compression to a cacheable JSON list
/// response. The ETag is over the uncompressed body, so it is stable
/// whether or not the client accepts gzip. `private, no-cache` means a
/// browser may store the body but must revalidate before reuse, so a
/// mutation is never hidden by a stale copy: the handler (and its auth
/// check) runs first, and only an unchanged body earns a 304.
async fn compress_and_revalidate(
    response: Response,
    if_none_match: Option<&str>,
    gzip_ok: bool,
) -> Response {
    if response.status() != StatusCode::OK
        || response.headers().contains_key(header::CONTENT_ENCODING)
        || !response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("application/json"))
    {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = to_bytes(body, COMPRESS_MAX_BYTES).await else {
        // Too large to buffer safely; serve it untouched is no longer
        // possible once consumed, so fail closed with a plain 500.
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(json!({ "detail": "Response too large" })),
        )
            .into_response();
    };
    let etag = format!("W/\"{}\"", hex::encode(Sha256::digest(&bytes)));
    parts.headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    parts.headers.insert(
        header::VARY,
        HeaderValue::from_static("Accept-Encoding, Authorization, Cookie, X-Sampati-Workspace"),
    );
    if let Ok(v) = HeaderValue::from_str(&etag) {
        parts.headers.insert(header::ETAG, v);
    }
    let fresh = if_none_match.is_some_and(|v| {
        v.split(',').any(|candidate| {
            let candidate = candidate.trim();
            candidate == "*" || candidate == etag || candidate == etag.trim_start_matches("W/")
        })
    });
    if fresh {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_TYPE);
        parts.headers.remove(header::CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    }
    if gzip_ok && bytes.len() >= COMPRESS_MIN_BYTES {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        if encoder.write_all(&bytes).is_ok()
            && let Ok(compressed) = encoder.finish()
            && compressed.len() < bytes.len()
        {
            parts
                .headers
                .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            parts.headers.remove(header::CONTENT_LENGTH);
            return Response::from_parts(parts, Body::from(compressed));
        }
    }
    Response::from_parts(parts, Body::from(bytes))
}

fn is_allowed_origin(origin: &str, allowed: &[String]) -> bool {
    // Explicit allowlist only. A "*" entry is deliberately NOT honoured:
    // reflecting any origin together with
    // `Access-Control-Allow-Credentials: true` would let any website make
    // credentialed requests. Operators list each dashboard origin in
    // SAMPATI_CORS_ORIGINS (comma-separated).
    let norm = origin.trim().trim_end_matches('/');
    allowed
        .iter()
        .any(|cfg| cfg.trim().trim_end_matches('/') == norm)
}

pub async fn security_and_cors_middleware(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();

    let req_origin = extract_origin_from_headers(req.headers());
    let has_cors_origin = req_origin
        .as_deref()
        .is_some_and(|o| is_allowed_origin(o, &state.settings.cors_origins));

    // Handle CORS preflight cleanly
    if method == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        if has_cors_origin
            && let Some(ref origin) = req_origin
            && let Ok(ov) = HeaderValue::from_str(origin)
        {
            resp.headers_mut()
                .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, ov);
            resp.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
            resp.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
            );
            resp.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static(
                    "Authorization, Content-Type, X-Request-ID, X-Sampati-Workspace, X-Sampati-Api-Key",
                ),
            );
        }
        return resp;
    }

    // Enforce CSRF Origin check on unsafe cookie-authenticated requests
    let is_unsafe = matches!(
        method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    if is_unsafe && state.settings.enforce_csrf_origin {
        let (tok, from_cookie) =
            extract_bearer_or_cookie(req.headers(), &state.settings.auth_cookie_name);
        if tok.is_some() && from_cookie {
            let valid = req_origin
                .as_deref()
                .is_some_and(|o| is_allowed_origin(o, &state.settings.cors_origins));
            if !valid {
                return (
                    StatusCode::FORBIDDEN,
                    axum::Json(json!({ "detail": "CSRF origin validation failed" })),
                )
                    .into_response();
            }
        }
    }

    if let Err((status, detail)) = state.extensions.on_request(req.headers(), &method, &path) {
        return (status, axum::Json(json!({ "detail": detail }))).into_response();
    }

    let request_id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty() && s.len() <= 128)
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let cacheable = is_cacheable_list_get(&method, &path);
    let gzip_ok = accepts_gzip(req.headers());
    let if_none_match = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let mut response = next.run(req).await;
    if cacheable {
        response = compress_and_revalidate(response, if_none_match.as_deref(), gzip_ok).await;
    }
    let status_str = response.status().as_u16().to_string();
    state.metrics.inc(
        "sampati_http_requests_total",
        &[("method", method.as_str()), ("status", &status_str)],
    );

    let revalidatable =
        cacheable && matches!(response.status(), StatusCode::OK | StatusCode::NOT_MODIFIED);
    let headers = response.headers_mut();
    if let Ok(val) = HeaderValue::from_str(&request_id) {
        headers.insert(HeaderName::from_static("x-request-id"), val);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("geolocation=(), microphone=(), camera=()"),
    );
    if path.starts_with("/v1/") && !revalidatable {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }

    if has_cors_origin
        && let Some(ref origin) = req_origin
        && let Ok(ov) = HeaderValue::from_str(origin)
    {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, ov);
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
        headers.insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(
                "X-Sampati-Checksum-SHA256, X-Request-ID, X-Total-Count, X-Limit, X-Offset, X-Total-Pages, ETag",
            ),
        );
    }

    response
}
