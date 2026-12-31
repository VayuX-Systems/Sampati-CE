// SPDX-License-Identifier: AGPL-3.0-or-later
//! First-run and session safety (#141): the country chosen at setup is
//! stored (not hard-coded), organisation details shown on reports can
//! be corrected afterwards, and the session expiry is reported so the
//! dashboard can warn before work is discarded.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Session tokens are returned only in the HttpOnly cookie, never in
/// the response body. Like a real client, tests read the token from
/// Set-Cookie; it is surfaced as `access_token` purely so test call
/// sites can use it as a bearer token.
fn cookie_session_token(headers: &axum::http::HeaderMap) -> Option<String> {
    for cookie in headers.get_all(axum::http::header::SET_COOKIE) {
        let Ok(cookie) = cookie.to_str() else {
            continue;
        };
        let Some((name, rest)) = cookie.split_once('=') else {
            continue;
        };
        if name == "sampati_session" || name == "sampati_demo_session" {
            let token = rest.split(';').next().unwrap_or_default();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    None
}

async fn body_json(response: axum::response::Response) -> Value {
    let cookie_token = cookie_session_token(response.headers());
    let bytes = to_bytes(response.into_body(), 32 * 1024 * 1024)
        .await
        .unwrap();
    let mut value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let (Some(token), Some(obj)) = (cookie_token, value.as_object_mut()) {
        obj.entry("access_token".to_string())
            .or_insert(Value::String(token));
    }
    value
}

async fn call(
    router: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> axum::response::Response {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    router
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn first_run_country_and_organization_profile_are_correctable() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::initialize(Settings::for_test(dir.path()), None).unwrap();
    let router = build_router(state);

    // A country that is not a two-letter code is rejected before any
    // account exists, so the admin can fix it and retry setup.
    let bad = call(
        &router,
        "POST",
        "/v1/auth/bootstrap",
        None,
        Some(json!({
            "org_name": "Example Org",
            "entity_name": "Example Entity",
            "industry": "FinTech",
            "country": "India",
            "admin_email": "admin@example.test",
            "admin_name": "Admin",
            "admin_password": "StrongAdminPassword123!"
        })),
    )
    .await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    // The chosen country is stored as given (normalised), not forced
    // to a hard-coded value.
    let boot = call(
        &router,
        "POST",
        "/v1/auth/bootstrap",
        None,
        Some(json!({
            "org_name": "Example Org",
            "entity_name": "Example Entity",
            "industry": "FinTech",
            "country": "ae",
            "admin_email": "admin@example.test",
            "admin_name": "Admin",
            "admin_password": "StrongAdminPassword123!"
        })),
    )
    .await;
    assert_eq!(boot.status(), StatusCode::CREATED);
    let boot_body = body_json(boot).await;
    let token = boot_body["access_token"].as_str().unwrap().to_string();
    assert!(
        boot_body["session_expires_at"].as_str().is_some(),
        "bootstrap response reports when the session ends"
    );

    // /me reports the same expiry, so a page reload can still warn.
    let me = body_json(call(&router, "GET", "/v1/auth/me", Some(&token), None).await).await;
    assert_eq!(me["session_expires_at"], boot_body["session_expires_at"]);

    let profile =
        body_json(call(&router, "GET", "/v1/organization", Some(&token), None).await).await;
    assert_eq!(profile["org_name"], "Example Org");
    assert_eq!(profile["entity_name"], "Example Entity");
    assert_eq!(profile["industry"], "FinTech");
    assert_eq!(profile["country"], "AE");

    // Setup typos can be corrected after setup.
    let updated = call(
        &router,
        "PUT",
        "/v1/organization",
        Some(&token),
        Some(json!({
            "org_name": "Corrected Org",
            "entity_name": "Corrected Entity",
            "industry": "Healthcare",
            "country": "us"
        })),
    )
    .await;
    assert_eq!(updated.status(), StatusCode::OK);
    let updated_body = body_json(updated).await;
    assert_eq!(updated_body["org_name"], "Corrected Org");
    assert_eq!(updated_body["entity_name"], "Corrected Entity");
    assert_eq!(updated_body["industry"], "Healthcare");
    assert_eq!(updated_body["country"], "US");

    // Invalid corrections are rejected and leave the profile untouched.
    for body in [
        json!({"org_name": "  ", "entity_name": "E", "industry": "I", "country": "IN"}),
        json!({"org_name": "O", "entity_name": "", "industry": "I", "country": "IN"}),
        json!({"org_name": "O", "entity_name": "E", "industry": "", "country": "IN"}),
        json!({"org_name": "O", "entity_name": "E", "industry": "I", "country": "IND"}),
        json!({"org_name": "O", "entity_name": "E", "industry": "I", "country": "I1"}),
    ] {
        let rejected = call(&router, "PUT", "/v1/organization", Some(&token), Some(body)).await;
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    }
    let profile =
        body_json(call(&router, "GET", "/v1/organization", Some(&token), None).await).await;
    assert_eq!(profile["org_name"], "Corrected Org");
    assert_eq!(profile["country"], "US");

    // Unauthenticated callers cannot read or change the profile.
    let anon = call(&router, "GET", "/v1/organization", None, None).await;
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);
}
