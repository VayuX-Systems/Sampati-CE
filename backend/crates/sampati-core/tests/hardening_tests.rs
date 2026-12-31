use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use tower::ServiceExt;

fn test_app(cors_origins: Vec<String>) -> axum::Router {
    let tmp = tempfile::tempdir().unwrap();
    let mut settings = Settings::for_test(tmp.path());
    settings.cors_origins = cors_origins;
    // Keep the tempdir alive for the life of the process-wide test app by
    // leaking it; the OS temp cleaner reclaims it.
    std::mem::forget(tmp);
    let state = AppState::initialize(settings, None).unwrap();
    build_router(state)
}

async fn preflight(app: axum::Router, origin: &str) -> axum::response::Response {
    app.oneshot(
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/v1/auth/login")
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap()
}

async fn admin_token(app: &axum::Router) -> String {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "org_name": "Acme Corp India",
                        "entity_name": "Acme FinTech Pvt Ltd",
                        "industry": "FinTech",
                        "admin_email": "ciso@acme.in",
                        "admin_name": "Asha Rao",
                        "admin_password": "StrongAdminPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    // The session token arrives only in the HttpOnly cookie.
    resp.headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|c| c.split_once('='))
        .map(|(_, rest)| rest.split(';').next().unwrap_or_default().to_string())
        .expect("session cookie")
}

#[tokio::test]
async fn cors_allows_dashboard_origin() {
    let app = test_app(vec!["http://localhost:3000".to_string()]);
    let resp = preflight(app, "http://localhost:3000").await;
    assert_eq!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok()),
        Some("http://localhost:3000")
    );
    assert_eq!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .and_then(|v| v.to_str().ok()),
        Some("true")
    );
}

#[tokio::test]
async fn cors_rejects_non_allowlisted_origin_with_credentials() {
    let app = test_app(vec!["http://localhost:3000".to_string()]);
    let resp = preflight(app, "https://evil.example").await;
    assert!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none(),
        "non-allowlisted origin must not be reflected"
    );
    assert!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .is_none(),
        "credentials must never be allowed for a non-allowlisted origin"
    );
}

#[tokio::test]
async fn cors_wildcard_config_is_not_honoured() {
    // Even if an operator configures "*", arbitrary origins must not be
    // reflected with credentials.
    let app = test_app(vec!["*".to_string()]);
    let resp = preflight(app, "https://evil.example").await;
    assert!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );
}

#[tokio::test]
async fn oversized_json_body_returns_413() {
    let app = test_app(vec!["http://localhost:3000".to_string()]);
    let big = serde_json::json!({
        "email": "admin@example.com",
        "password": "x".repeat(2 * 1024 * 1024),
    })
    .to_string();
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(big))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

fn multipart_archive_body(payload_bytes: usize) -> (String, Vec<u8>) {
    let boundary = "----sampati-test-boundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"plugin.tgz\"\r\nContent-Type: application/gzip\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend(std::iter::repeat_n(b'x', payload_bytes));
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

#[tokio::test]
async fn plugin_archive_within_limit_accepted_by_body_gate() {
    // 2 MiB exceeds the JSON limit but is well within the archive limit, so
    // the request must reach the handler (which rejects it for auth/format
    // reasons) instead of being stopped with 413.
    let app = test_app(vec!["http://localhost:3000".to_string()]);
    let token = admin_token(&app).await;
    let (content_type, body) = multipart_archive_body(2 * 1024 * 1024);
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/plugins/install")
                .header(header::CONTENT_TYPE, content_type)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let _ = to_bytes(resp.into_body(), 1024 * 1024).await;
}

#[tokio::test]
async fn plugin_archive_over_limit_returns_413() {
    let app = test_app(vec!["http://localhost:3000".to_string()]);
    let token = admin_token(&app).await;
    let (content_type, body) = multipart_archive_body(56 * 1024 * 1024);
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/plugins/install")
                .header(header::CONTENT_TYPE, content_type)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

fn bootstrap_app(env: &str, token: Option<&str>) -> axum::Router {
    let tmp = tempfile::tempdir().unwrap();
    let mut settings = Settings::for_test(tmp.path());
    settings.env = env.to_string();
    settings.bootstrap_token = token.map(str::to_string);
    std::mem::forget(tmp);
    let state = AppState::initialize(settings, None).unwrap();
    build_router(state)
}

async fn try_bootstrap(app: &axum::Router, token: Option<&str>) -> StatusCode {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri("/v1/auth/bootstrap")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header("x-bootstrap-token", token);
    }
    app.clone()
        .oneshot(
            builder
                .body(Body::from(
                    serde_json::json!({
                        "org_name": "Acme Corp India",
                        "entity_name": "Acme FinTech Pvt Ltd",
                        "industry": "FinTech",
                        "admin_email": "ciso@acme.in",
                        "admin_name": "Asha Rao",
                        "admin_password": "StrongAdminPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn bootstrap_without_token_is_rejected_when_token_configured() {
    let app = bootstrap_app("production", Some("owner-only-bootstrap-token"));
    assert_eq!(
        try_bootstrap(&app, None).await,
        StatusCode::UNAUTHORIZED,
        "first-admin creation without the token must be rejected"
    );
    assert_eq!(
        try_bootstrap(&app, Some("wrong-token")).await,
        StatusCode::UNAUTHORIZED,
        "first-admin creation with a wrong token must be rejected"
    );
    assert_eq!(
        try_bootstrap(&app, Some("owner-only-bootstrap-token")).await,
        StatusCode::CREATED,
        "the owner with the installer token must complete first-run"
    );
}

#[tokio::test]
async fn bootstrap_is_locked_in_production_without_configured_token() {
    let app = bootstrap_app("production", None);
    assert_eq!(
        try_bootstrap(&app, None).await,
        StatusCode::UNAUTHORIZED,
        "production bootstrap must fail closed when no token is configured"
    );
    // Pre-setup demo controls are locked the same way.
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/demo/start")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}
