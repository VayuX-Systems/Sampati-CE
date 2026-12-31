// SPDX-License-Identifier: AGPL-3.0-or-later
//! Fresh-dashboard honesty (#128): unevaluated posture is a neutral
//! not-yet-evaluated state, the headline follows the focus framework
//! chosen in setup, severity counts only real fail/partial findings,
//! and the connect step needs a connected+configured platform instance
//! — merely installing one does not count.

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
async fn fresh_dashboard_is_neutral_and_headline_follows_focus() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::initialize(Settings::for_test(dir.path()), None).unwrap();
    let router = build_router(state.clone());
    let now = sampati_core::db::now_iso();

    // Two packs synced before setup, like the bundled CE packs.
    {
        let conn = state.db.lock();
        for (framework, count) in [("FW-A", 4), ("FW-B", 6)] {
            for i in 0..count {
                conn.execute(
                    "INSERT INTO controls (id,plugin_id,control_id,framework,framework_version,title,description,category,severity,requires,remediation,created_at,updated_at)
                     VALUES (?1,'test.pack',?2,?3,'1',?4,'desc','general','critical','[]','fix',?5,?5)",
                    rusqlite::params![
                        format!("{framework}-control-{i}"),
                        format!("{framework}-{i}"),
                        framework,
                        format!("{framework} control {i}"),
                        &now
                    ],
                )
                .unwrap();
            }
        }
    }

    // Setup picker source: framework names are listed pre-auth.
    let status = body_json(call(&router, "GET", "/v1/auth/status", None, None).await).await;
    assert_eq!(status["bootstrapped"], false);
    assert_eq!(status["available_frameworks"], json!(["FW-A", "FW-B"]));

    // Unknown focus framework is rejected before anything is created.
    let bad = call(
        &router,
        "POST",
        "/v1/auth/bootstrap",
        None,
        Some(
            json!({"org_name":"Example","entity_name":"Default","industry":"Technology",
            "admin_email":"admin@example.test","admin_name":"Admin",
            "admin_password":"StrongAdminPassword123!","focus_framework":"NOPE"}),
        ),
    )
    .await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    let boot = call(
        &router,
        "POST",
        "/v1/auth/bootstrap",
        None,
        Some(
            json!({"org_name":"Example","entity_name":"Default","industry":"Technology",
            "admin_email":"admin@example.test","admin_name":"Admin",
            "admin_password":"StrongAdminPassword123!","focus_framework":"FW-A"}),
        ),
    )
    .await;
    assert_eq!(boot.status(), StatusCode::CREATED);
    let boot_body = body_json(boot).await;
    let token = boot_body["access_token"].as_str().unwrap().to_string();

    let (org, entity): (String, String) = {
        let conn = state.db.lock();
        conn.query_row(
            "SELECT org_id, default_entity_id FROM users LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };

    // Fresh install: nothing evaluated, headline is the focus framework
    // in a neutral not_evaluated state — never a red 0% failure.
    let overview = body_json(call(&router, "GET", "/v1/overview", Some(&token), None).await).await;
    assert_eq!(overview["focus_framework"], "FW-A");
    assert_eq!(overview["headline_framework"], "FW-A");
    assert_eq!(overview["headline_state"], "not_evaluated");
    assert_eq!(overview["headline_evaluated_controls"], 0);
    assert_eq!(overview["headline_total_controls"], 4);
    assert_eq!(overview["has_evidence"], false);
    assert_eq!(overview["plugin_counts"]["connected_platform"], 0);
    assert_eq!(overview["severity_counts"]["critical"], 0);

    // Evaluating into unknowns must not inflate severity: unknown and
    // pass findings (even critical ones) never count; fail/partial do.
    {
        let conn = state.db.lock();
        for (i, (status, severity)) in [
            ("unknown", "critical"),
            ("unknown", "critical"),
            ("pass", "critical"),
            ("fail", "high"),
            ("partial", "medium"),
        ]
        .iter()
        .enumerate()
        {
            conn.execute(
                "INSERT INTO findings (id,org_id,entity_id,framework,framework_version,control_id,control_title,severity,resource_id,status,reason,remediation,first_seen,last_seen,created_at,updated_at)
                 VALUES (?1,?2,?3,'FW-A','1',?4,'t',?5,'r',?6,'reason','fix',?7,?7,?7,?7)",
                rusqlite::params![
                    format!("finding-{i}"),
                    &org,
                    &entity,
                    format!("FW-A-{i}"),
                    severity,
                    status,
                    &now
                ],
            )
            .unwrap();
        }
        // Merely installed platform plugin: not connected.
        conn.execute(
            "INSERT INTO installed_plugins (plugin_id,plugin_type,dir_name,enabled,version,name,installed_by,installed_at,updated_at)
             VALUES ('test.platform','platform','test-platform',1,'1','Test Platform','admin',?1,?1)",
            rusqlite::params![&now],
        )
        .unwrap();
    }
    let overview = body_json(call(&router, "GET", "/v1/overview", Some(&token), None).await).await;
    assert_eq!(
        overview["severity_counts"]["critical"], 0,
        "unknown/pass must not inflate critical"
    );
    assert_eq!(overview["severity_counts"]["high"], 1);
    assert_eq!(overview["severity_counts"]["medium"], 1);
    assert_eq!(overview["plugin_counts"]["installed_platform"], 1);
    assert_eq!(
        overview["plugin_counts"]["connected_platform"], 0,
        "installed alone is not connected"
    );
    // FW-A now has real verdicts, so the headline is evaluated.
    assert_eq!(overview["headline_state"], "evaluated");
    assert!(overview["headline_evaluated_controls"].as_u64().unwrap() > 0);

    // Connected+configured instance counts; error and disabled do not.
    {
        let conn = state.db.lock();
        for (id, status, enabled) in [
            ("inst-ok", "configured", 1),
            ("inst-error", "error", 1),
            ("inst-off", "healthy", 0),
        ] {
            conn.execute(
                "INSERT INTO plugin_instances (id,org_id,entity_id,plugin_id,plugin_version,display_name,status,enabled,created_at,updated_at)
                 VALUES (?1,?2,?3,'test.platform','1','Test',?4,?5,?6,?6)",
                rusqlite::params![id, &org, &entity, status, enabled, &now],
            )
            .unwrap();
        }
    }
    let overview = body_json(call(&router, "GET", "/v1/overview", Some(&token), None).await).await;
    assert_eq!(overview["plugin_counts"]["connected_platform"], 1);

    // Focus can move and clear; unknown frameworks are rejected.
    let bad = call(
        &router,
        "PUT",
        "/v1/overview/focus-framework",
        Some(&token),
        Some(json!({"framework": "NOPE"})),
    )
    .await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    let moved = call(
        &router,
        "PUT",
        "/v1/overview/focus-framework",
        Some(&token),
        Some(json!({"framework": "FW-B"})),
    )
    .await;
    assert_eq!(moved.status(), StatusCode::OK);
    let overview = body_json(call(&router, "GET", "/v1/overview", Some(&token), None).await).await;
    assert_eq!(overview["headline_framework"], "FW-B");
    assert_eq!(overview["headline_total_controls"], 6);
    assert_eq!(
        overview["headline_state"], "not_evaluated",
        "FW-B was never evaluated even though FW-A was"
    );

    let cleared = call(
        &router,
        "PUT",
        "/v1/overview/focus-framework",
        Some(&token),
        Some(json!({"framework": null})),
    )
    .await;
    assert_eq!(cleared.status(), StatusCode::OK);
    let overview = body_json(call(&router, "GET", "/v1/overview", Some(&token), None).await).await;
    assert_eq!(overview["focus_framework"], Value::Null);
    assert_eq!(overview["headline_framework"], Value::Null);
    assert_eq!(overview["headline_total_controls"], 10);
}
