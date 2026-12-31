use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::routing::get;
use rusqlite::Connection;
use sampati_core::api::{AppState, build_router_with_extension_routes};
use sampati_core::config::Settings;
use sampati_core::core::audit::register_audit_observer;
use sampati_core::core::extensions::{
    AppExtensionHooks, AuditEventNotification, AuditEventObserver,
};
use serde_json::{Value, json};
use tower::ServiceExt;

#[derive(Default)]
struct TestEnterpriseHooks {
    block_new_users: bool,
    block_ee_routes: bool,
    events: Arc<Mutex<Vec<String>>>,
}

impl AppExtensionHooks for TestEnterpriseHooks {
    fn edition(&self) -> &'static str {
        "enterprise"
    }

    fn capabilities(&self) -> Value {
        json!({
            "multi_org": true,
            "sso_oidc": true,
            "licensed_tier": "enterprise"
        })
    }

    fn on_request(
        &self,
        _headers: &HeaderMap,
        _method: &Method,
        path: &str,
    ) -> Result<(), (StatusCode, String)> {
        if self.block_ee_routes && path.starts_with("/v1/ee/") && path != "/v1/ee/license" {
            return Err((
                StatusCode::PAYMENT_REQUIRED,
                "Active Enterprise license required".to_string(),
            ));
        }
        Ok(())
    }

    fn on_before_create_user(
        &self,
        conn: &Connection,
        org_id: &str,
    ) -> Result<(), (StatusCode, String)> {
        if !self.block_new_users {
            return Ok(());
        }
        let current: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM users WHERE org_id = ?1",
                [org_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if current >= 1 {
            return Err((
                StatusCode::PAYMENT_REQUIRED,
                "Enterprise user seat limit reached".to_string(),
            ));
        }
        Ok(())
    }
}

impl AuditEventObserver for TestEnterpriseHooks {
    fn on_audit_event(&self, event: &AuditEventNotification) {
        if let Ok(mut guard) = self.events.lock() {
            guard.push(format!("{}:{}", event.action, event.actor));
        }
    }
}

struct ObserverGuard;
impl Drop for ObserverGuard {
    fn drop(&mut self) {
        register_audit_observer(None);
    }
}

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

#[tokio::test]
async fn test_extension_hooks_contract_for_enterprise() {
    let tmp = tempfile::tempdir().unwrap();
    let mut settings = Settings::for_test(tmp.path());
    settings.cors_origins = vec!["http://localhost:3000".to_string()];

    let hooks = Arc::new(TestEnterpriseHooks {
        block_new_users: true,
        block_ee_routes: true,
        events: Arc::new(Mutex::new(Vec::new())),
    });
    register_audit_observer(Some(hooks.clone()));
    let _guard = ObserverGuard;

    let state = AppState::initialize_with_extensions(settings, None, hooks.clone()).unwrap();
    let ee_router = Router::new()
        .route("/v1/ee/license", get(|| async { StatusCode::OK }))
        .route("/v1/ee/orgs", get(|| async { StatusCode::OK }));
    let app = build_router_with_extension_routes(state, ee_router);

    // 1. /v1/auth/status advertises enterprise edition + capabilities
    let status_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_resp.status(), StatusCode::OK);
    let status_json = body_json(status_resp).await;
    assert_eq!(status_json["edition"], "enterprise");
    assert_eq!(status_json["capabilities"]["multi_org"], true);

    // 2. Hook intercepts gated /v1/ee/* routes cleanly while allowing /v1/ee/license
    let lic_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/ee/license")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lic_resp.status(), StatusCode::OK);

    let gated_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/ee/orgs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gated_resp.status(), StatusCode::PAYMENT_REQUIRED);

    // 3. Bootstrap works, then on_before_create_user enforces seat limit with 402
    let boot = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ORIGIN, "http://localhost:3000")
                .body(Body::from(
                    json!({
                        "org_name": "Enterprise Client",
                        "entity_name": "Primary",
                        "industry": "FinTech",
                        "admin_email": "admin@ee.in",
                        "admin_name": "Admin",
                        "admin_password": "StrongPassword#2026!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(boot.status(), StatusCode::CREATED);
    let token = body_json(boot).await["access_token"]
        .as_str()
        .unwrap()
        .to_string();

    let create_user = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header(
                    header::AUTHORIZATION,
                    HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
                )
                .body(Body::from(
                    json!({
                        "email": "second@ee.in",
                        "full_name": "Second",
                        "password": "StrongPassword#2026!",
                        "role": "viewer"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_user.status(), StatusCode::PAYMENT_REQUIRED);

    // Trigger logout to observe real-time AuditEventObserver notification
    let logout_resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/auth/logout")
                .header(
                    header::AUTHORIZATION,
                    HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout_resp.status(), StatusCode::OK);
    let seen = hooks.events.lock().unwrap().clone();
    assert!(seen.iter().any(|s| s == "auth.logout:admin@ee.in"));
}
