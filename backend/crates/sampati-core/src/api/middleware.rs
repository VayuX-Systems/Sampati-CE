use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, Method, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;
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

    let mut response = next.run(req).await;
    let status_str = response.status().as_u16().to_string();
    state.metrics.inc(
        "sampati_http_requests_total",
        &[("method", method.as_str()), ("status", &status_str)],
    );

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
    if path.starts_with("/v1/") {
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
            HeaderValue::from_static("X-Sampati-Checksum-SHA256, X-Request-ID"),
        );
    }

    response
}
