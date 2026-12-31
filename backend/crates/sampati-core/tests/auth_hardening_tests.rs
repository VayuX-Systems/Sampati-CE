//! Authentication, session and browser security hardening (#146):
//! sessions can be listed and killed everywhere, tokens never travel
//! in response bodies, password and email policy is enforced, login
//! throttling cannot be turned into an admin lockout, expensive
//! endpoints are rate limited with role checks, and CSRF/CORS plus
//! browser headers behave on domain deployments.

use std::net::SocketAddr;

use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use sampati_core::core::security::{hash_password, validate_email, validate_password};
use serde_json::{Value, json};
use tower::ServiceExt;

fn make_app(configure: impl FnOnce(&mut Settings)) -> (tempfile::TempDir, AppState, axum::Router) {
    let tmp = tempfile::tempdir().unwrap();
    let mut settings = Settings::for_test(tmp.path());
    configure(&mut settings);
    let state = AppState::initialize(settings, None).unwrap();
    let app = build_router(state.clone());
    (tmp, state, app)
}

async fn send(
    app: &axum::Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    extra_headers: &[(&str, &str)],
    peer: Option<&str>,
) -> (StatusCode, Value, axum::http::HeaderMap) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    for (name, value) in extra_headers {
        builder = builder.header(*name, *value);
    }
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let mut req = builder.body(body).unwrap();
    if let Some(peer) = peer {
        let addr: SocketAddr = format!("{peer}:44321").parse().unwrap();
        req.extensions_mut().insert(ConnectInfo(addr));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value, headers)
}

fn cookie_token(headers: &axum::http::HeaderMap) -> String {
    headers
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|c| c.split_once('='))
        .map(|(_, rest)| rest.split(';').next().unwrap_or_default().to_string())
        .expect("session cookie")
}

async fn bootstrap(app: &axum::Router) -> (String, Value, axum::http::HeaderMap) {
    let (status, body, headers) = send(
        app,
        Method::POST,
        "/v1/auth/bootstrap",
        None,
        Some(json!({
            "org_name": "Hardening Org",
            "entity_name": "Hardening Entity",
            "admin_email": "admin@example.com",
            "admin_name": "Admin",
            "admin_password": "StrongAdminPassword123!"
        })),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "bootstrap failed: {body}");
    (cookie_token(&headers), body, headers)
}

async fn login(
    app: &axum::Router,
    password: &str,
    peer: Option<&str>,
) -> (StatusCode, Value, axum::http::HeaderMap) {
    send(
        app,
        Method::POST,
        "/v1/auth/login",
        None,
        Some(json!({ "email": "admin@example.com", "password": password })),
        &[],
        peer,
    )
    .await
}

async fn me_status(app: &axum::Router, token: &str) -> StatusCode {
    send(
        app,
        Method::GET,
        "/v1/auth/me",
        Some(token),
        None,
        &[],
        None,
    )
    .await
    .0
}

#[test]
fn password_policy_rejects_common_and_oversized_passwords() {
    for weak in [
        "password123",
        "Password123!",
        "qwerty12345",
        "welcome1234",
        "aaaaaaaaaaaa",
        "short",
    ] {
        assert!(validate_password(weak).is_err(), "{weak} must be rejected");
        assert!(hash_password(weak).is_err(), "{weak} must not hash");
    }
    assert!(validate_password(&"x".repeat(129)).is_err());
    assert!(validate_password("correct horse battery staple 42").is_ok());
    assert!(validate_password("StrongAdminPassword123!").is_ok());
}

#[test]
fn email_validation_is_stricter_than_an_at_sign() {
    for bad in [
        "not-an-email",
        "a@b",
        "a@@example.com",
        ".a@example.com",
        "a..b@example.com",
        "a@-example.com",
        "a@example.c",
        "a b@example.com",
        "a@example..com",
    ] {
        assert!(validate_email(bad).is_err(), "{bad} must be rejected");
    }
    assert_eq!(
        validate_email("  Admin@Example.COM ").unwrap(),
        "admin@example.com"
    );
    assert!(validate_email("ciso@acme.in").is_ok());
}

#[tokio::test]
async fn session_token_travels_only_in_the_cookie() {
    let (_tmp, _state, app) = make_app(|s| s.auth_cookie_secure = true);
    let (token, body, headers) = bootstrap(&app).await;
    assert!(
        body.get("access_token").is_none(),
        "body must not carry the token: {body}"
    );
    assert!(body.get("token_type").is_none());
    let cookie = headers
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    assert!(
        cookie.contains("HttpOnly"),
        "cookie must be HttpOnly: {cookie}"
    );
    assert!(
        cookie.contains("Secure"),
        "secure cookie expected: {cookie}"
    );
    assert!(cookie.contains("SameSite=Lax"), "cookie: {cookie}");
    assert_eq!(me_status(&app, &token).await, StatusCode::OK);

    let (status, body, headers) = login(&app, "StrongAdminPassword123!", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.get("access_token").is_none(), "login body: {body}");
    assert_eq!(
        me_status(&app, &cookie_token(&headers)).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn sessions_are_listed_and_can_be_revoked_one_by_one_and_all_at_once() {
    let (_tmp, _state, app) = make_app(|_| {});
    let (first, _body, _headers) = bootstrap(&app).await;
    let (status, _body, headers) = login(&app, "StrongAdminPassword123!", None).await;
    assert_eq!(status, StatusCode::OK);
    let second = cookie_token(&headers);

    let (status, body, _h) = send(
        &app,
        Method::GET,
        "/v1/auth/sessions",
        Some(&second),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let sessions = body["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2, "both sessions listed: {body}");
    assert_eq!(
        sessions
            .iter()
            .filter(|s| s["current"] == json!(true))
            .count(),
        1,
        "exactly the calling session is current"
    );
    let other_id = sessions
        .iter()
        .find(|s| s["current"] == json!(false))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Revoking the other session kills it and only it.
    let (status, _b, _h) = send(
        &app,
        Method::DELETE,
        &format!("/v1/auth/sessions/{other_id}"),
        Some(&second),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me_status(&app, &first).await, StatusCode::UNAUTHORIZED);
    assert_eq!(me_status(&app, &second).await, StatusCode::OK);

    // Sign out everywhere kills the current session too.
    let (status, _b, _h) = send(
        &app,
        Method::POST,
        "/v1/auth/sessions/revoke-all",
        Some(&second),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me_status(&app, &second).await, StatusCode::UNAUTHORIZED);

    // A fresh login still works afterwards.
    let (status, _b, headers) = login(&app, "StrongAdminPassword123!", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        me_status(&app, &cookie_token(&headers)).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn password_change_revokes_other_sessions_and_keeps_the_new_one() {
    let (_tmp, _state, app) = make_app(|_| {});
    let (first, _b, _h) = bootstrap(&app).await;
    let (_s, _b, headers) = login(&app, "StrongAdminPassword123!", None).await;
    let second = cookie_token(&headers);

    let (status, body, headers) = send(
        &app,
        Method::POST,
        "/v1/auth/change-password",
        Some(&first),
        Some(json!({
            "current_password": "StrongAdminPassword123!",
            "new_password": "EvenStrongerPassword456!"
        })),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("access_token").is_none());
    let fresh = cookie_token(&headers);
    assert_eq!(me_status(&app, &second).await, StatusCode::UNAUTHORIZED);
    assert_eq!(me_status(&app, &first).await, StatusCode::UNAUTHORIZED);
    assert_eq!(me_status(&app, &fresh).await, StatusCode::OK);
}

#[tokio::test]
async fn failed_logins_from_one_address_cannot_lock_out_the_admin() {
    let (_tmp, _state, app) = make_app(|s| {
        s.login_rate_limit_max = 3;
        s.login_rate_limit_window_seconds = 300;
    });
    bootstrap(&app).await;

    // The attacker burns their own budget from their address.
    for _ in 0..3 {
        let (status, _b, _h) = login(&app, "WrongPassword123!", Some("203.0.113.9")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _b, headers) = login(&app, "WrongPassword123!", Some("203.0.113.9")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.contains_key(header::RETRY_AFTER));

    // The admin, from a different address, is unaffected.
    let (status, _b, _h) = login(&app, "StrongAdminPassword123!", Some("198.51.100.7")).await;
    assert_eq!(status, StatusCode::OK, "admin must not be locked out");
}

#[tokio::test]
async fn forwarded_client_address_is_used_only_from_a_trusted_proxy() {
    let (_tmp, _state, app) = make_app(|s| {
        s.login_rate_limit_max = 3;
        s.login_rate_limit_window_seconds = 300;
        s.trusted_proxies = vec!["172.16.0.0/12".to_string()];
    });
    bootstrap(&app).await;

    // Behind the dashboard proxy (private peer), the forwarded
    // address is the client: failures are bucketed per real client.
    for _ in 0..3 {
        let (status, _b, _h) = send(
            &app,
            Method::POST,
            "/v1/auth/login",
            None,
            Some(json!({ "email": "admin@example.com", "password": "WrongPassword123!" })),
            &[("x-forwarded-for", "203.0.113.9")],
            Some("172.18.0.3"),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _b, _h) = send(
        &app,
        Method::POST,
        "/v1/auth/login",
        None,
        Some(json!({ "email": "admin@example.com", "password": "StrongAdminPassword123!" })),
        &[("x-forwarded-for", "198.51.100.7")],
        Some("172.18.0.3"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a different forwarded client is a different bucket"
    );

    // From an untrusted peer the header is ignored: spoofing a fresh
    // forwarded address does not mint a fresh budget.
    for _ in 0..3 {
        let (status, _b, _h) = send(
            &app,
            Method::POST,
            "/v1/auth/login",
            None,
            Some(json!({ "email": "admin@example.com", "password": "WrongPassword123!" })),
            &[("x-forwarded-for", "192.0.2.1")],
            Some("203.0.113.50"),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _b, _h) = send(
        &app,
        Method::POST,
        "/v1/auth/login",
        None,
        Some(json!({ "email": "admin@example.com", "password": "WrongPassword123!" })),
        &[("x-forwarded-for", "192.0.2.2")],
        Some("203.0.113.50"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "spoofed XFF must not reset the budget"
    );
}

#[tokio::test]
async fn expensive_assistant_endpoint_is_rate_limited_per_user() {
    let (_tmp, _state, app) = make_app(|_| {});
    let (token, _b, _h) = bootstrap(&app).await;
    let mut last = StatusCode::OK;
    for _ in 0..61 {
        let (status, _b, _h) = send(
            &app,
            Method::POST,
            "/v1/ai/redact-preview",
            Some(&token),
            Some(json!({ "text": "hello" })),
            &[],
            None,
        )
        .await;
        last = status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn viewer_cannot_create_or_delete_exports() {
    let (_tmp, state, app) = make_app(|_| {});
    bootstrap(&app).await;
    {
        let conn = state.db.lock();
        let hash = hash_password("StrongViewerPassword123!").unwrap();
        conn.execute(
            "INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, created_at, updated_at)
             SELECT 'viewer-id', org_id, default_entity_id, 'viewer@example.com', 'Viewer', ?1, 'viewer', 1, created_at, updated_at
             FROM users WHERE email = 'admin@example.com'",
            rusqlite::params![hash],
        )
        .unwrap();
    }
    let (status, _b, headers) = send(
        &app,
        Method::POST,
        "/v1/auth/login",
        None,
        Some(json!({ "email": "viewer@example.com", "password": "StrongViewerPassword123!" })),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let viewer = cookie_token(&headers);

    let (status, _b, _h) = send(
        &app,
        Method::POST,
        "/v1/exports",
        Some(&viewer),
        Some(json!({ "format": "csv" })),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _b, _h) = send(
        &app,
        Method::DELETE,
        "/v1/exports/some-id",
        Some(&viewer),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn browser_headers_csp_hsts_and_bootstrap_preflight() {
    let (_tmp, _state, app) = make_app(|_| {});

    let (_s, _b, headers) = send(&app, Method::GET, "/v1/auth/status", None, None, &[], None).await;
    let csp = headers
        .get(header::CONTENT_SECURITY_POLICY)
        .and_then(|v| v.to_str().ok())
        .expect("CSP header");
    assert!(csp.contains("default-src 'none'"), "{csp}");
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    assert!(
        headers.get(header::STRICT_TRANSPORT_SECURITY).is_none(),
        "no HSTS without HTTPS"
    );

    let (_s, _b, headers) = send(
        &app,
        Method::GET,
        "/v1/auth/status",
        None,
        None,
        &[("x-forwarded-proto", "https")],
        None,
    )
    .await;
    assert!(
        headers.get(header::STRICT_TRANSPORT_SECURITY).is_some(),
        "HSTS when the request arrived over HTTPS"
    );

    // Bootstrap preflight must allow the bootstrap-token header.
    let (status, _b, headers) = send(
        &app,
        Method::OPTIONS,
        "/v1/auth/bootstrap",
        None,
        None,
        &[
            ("origin", "http://localhost:3000"),
            ("access-control-request-method", "POST"),
            (
                "access-control-request-headers",
                "x-bootstrap-token, content-type",
            ),
        ],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let allow = headers
        .get(header::ACCESS_CONTROL_ALLOW_HEADERS)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    assert!(
        allow.contains("x-bootstrap-token"),
        "allow-headers: {allow}"
    );
    assert!(headers.contains_key(header::CONTENT_SECURITY_POLICY));
}

#[tokio::test]
async fn csrf_blocks_foreign_login_and_allows_same_host_domain() {
    let (_tmp, _state, app) = make_app(|_| {});
    bootstrap(&app).await;

    // Login CSRF: a foreign origin cannot drive sign-in.
    let (status, _b, _h) = send(
        &app,
        Method::POST,
        "/v1/auth/login",
        None,
        Some(json!({ "email": "admin@example.com", "password": "StrongAdminPassword123!" })),
        &[("origin", "https://evil.example")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Domain deployment: dashboard and API share a host, so the
    // origin is allowed without restating it in SAMPATI_CORS_ORIGINS.
    let (status, _b, _h) = send(
        &app,
        Method::POST,
        "/v1/auth/login",
        None,
        Some(json!({ "email": "admin@example.com", "password": "StrongAdminPassword123!" })),
        &[
            ("origin", "https://compliance.example.com"),
            ("host", "compliance.example.com"),
        ],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "same-host origin must be allowed");
}
