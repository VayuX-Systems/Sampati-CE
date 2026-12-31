//! Owner password recovery: the local reset path, session revocation on
//! reset/change, and proof there is no network reset route.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sampati_core::api::routes::auth_users::reset_admin_password_in_db;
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

async fn body_json(resp: axum::response::Response) -> Value {
    let cookie_token = cookie_session_token(resp.headers());
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let mut value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let (Some(token), Some(obj)) = (cookie_token, value.as_object_mut()) {
        obj.entry("access_token".to_string())
            .or_insert(Value::String(token));
    }
    value
}

async fn post_json(
    app: &axum::Router,
    uri: &str,
    body: Value,
    token: Option<&str>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    (status, body_json(resp).await)
}

async fn me_status(app: &axum::Router, token: &str) -> StatusCode {
    app.clone()
        .oneshot(
            Request::builder()
                .uri("/v1/auth/me")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn cli_reset_lets_owner_sign_in_and_kills_old_sessions() {
    let temp = tempfile::tempdir().unwrap();
    let state = AppState::initialize(Settings::for_test(temp.path()), None).unwrap();
    let db = state.db.clone();
    let app = build_router(state);

    let (status, boot) = post_json(
        &app,
        "/v1/auth/bootstrap",
        json!({
            "org_name": "Recovery Org",
            "entity_name": "Recovery Entity",
            "industry": "SaaS",
            "admin_email": "admin@example.com",
            "admin_name": "Recovery Admin",
            "admin_password": "ForgottenPassword123!"
        }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let old_token = boot["access_token"].as_str().unwrap().to_string();
    assert_eq!(me_status(&app, &old_token).await, StatusCode::OK);

    // A second live session (another device) for the same admin.
    let (status, login) = post_json(
        &app,
        "/v1/auth/login",
        json!({"email": "admin@example.com", "password": "ForgottenPassword123!"}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let second_token = login["access_token"].as_str().unwrap().to_string();

    // No network reset path exists for someone with only network access.
    for uri in [
        "/v1/auth/forgot-password",
        "/v1/auth/reset-password",
        "/v1/auth/password-reset",
    ] {
        let (status, _) = post_json(
            &app,
            uri,
            json!({"email": "admin@example.com", "new_password": "AttackerPassword123!"}),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri} must not exist");
    }

    // The owner runs the local reset against the database.
    {
        let conn = db.lock();
        let user = reset_admin_password_in_db(&conn, None, "RecoveredPassword456!")
            .expect("reset should succeed for the single admin");
        assert_eq!(user.email, "admin@example.com");
    }

    // Every session issued before the reset is dead.
    assert_eq!(me_status(&app, &old_token).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        me_status(&app, &second_token).await,
        StatusCode::UNAUTHORIZED
    );

    // Old password no longer works; the new one signs in.
    let (status, _) = post_json(
        &app,
        "/v1/auth/login",
        json!({"email": "admin@example.com", "password": "ForgottenPassword123!"}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, login) = post_json(
        &app,
        "/v1/auth/login",
        json!({"email": "admin@example.com", "password": "RecoveredPassword456!"}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let new_token = login["access_token"].as_str().unwrap().to_string();
    assert_eq!(me_status(&app, &new_token).await, StatusCode::OK);
}

#[tokio::test]
async fn change_password_revokes_other_sessions_but_keeps_current() {
    let temp = tempfile::tempdir().unwrap();
    let state = AppState::initialize(Settings::for_test(temp.path()), None).unwrap();
    let app = build_router(state);

    let (status, boot) = post_json(
        &app,
        "/v1/auth/bootstrap",
        json!({
            "org_name": "Change Org",
            "entity_name": "Change Entity",
            "industry": "SaaS",
            "admin_email": "admin@example.com",
            "admin_name": "Change Admin",
            "admin_password": "InitialPassword123!"
        }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let first_token = boot["access_token"].as_str().unwrap().to_string();

    let (status, login) = post_json(
        &app,
        "/v1/auth/login",
        json!({"email": "admin@example.com", "password": "InitialPassword123!"}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let other_token = login["access_token"].as_str().unwrap().to_string();

    let (status, changed) = post_json(
        &app,
        "/v1/auth/change-password",
        json!({
            "current_password": "InitialPassword123!",
            "new_password": "ChangedPassword789!"
        }),
        Some(&first_token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let fresh_token = changed["access_token"].as_str().unwrap().to_string();

    // The other session and the pre-change token are revoked; the fresh
    // token issued by the change itself works.
    assert_eq!(
        me_status(&app, &other_token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        me_status(&app, &first_token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(me_status(&app, &fresh_token).await, StatusCode::OK);
}

#[test]
fn reset_rejects_unknown_admin_and_short_password() {
    let temp = tempfile::tempdir().unwrap();
    let state = AppState::initialize(Settings::for_test(temp.path()), None).unwrap();
    let conn = state.db.lock();
    // No admin yet.
    assert!(reset_admin_password_in_db(&conn, None, "LongEnoughPassword1!").is_err());
    drop(conn);

    let conn = state.db.lock();
    sampati_core::api::routes::auth_users::bootstrap_admin_in_db(
        &conn,
        "Org",
        "Entity",
        "SaaS",
        "IN",
        "admin@example.com",
        "Admin",
        "InitialPassword123!",
    )
    .unwrap();
    assert!(
        reset_admin_password_in_db(&conn, Some("nobody@example.com"), "LongEnoughPassword1!")
            .is_err()
    );
    assert!(reset_admin_password_in_db(&conn, None, "short").is_err());
    // Explicit email works too.
    assert!(
        reset_admin_password_in_db(&conn, Some("Admin@Example.com"), "LongEnoughPassword1!")
            .is_ok()
    );
}
