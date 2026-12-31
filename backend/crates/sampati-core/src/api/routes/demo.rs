use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use rusqlite::params;
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::auth::{
    AuthUser, DEMO_COOKIE_NAME, authenticate, record_session, require_min_role,
};
use crate::api::demo::{ActiveDemo, DemoError, DemoManager};
use crate::api::error::ApiError;
use crate::api::routes::auth_users::{build_named_cookie, query_user_out, verify_bootstrap_token};
use crate::core::audit::append_audit_event;
use crate::core::demo::{DEMO_EDITOR_EMAIL, DEMO_VIEWER_EMAIL};
use crate::core::security::{Role, create_access_token};

impl From<DemoError> for ApiError {
    fn from(err: DemoError) -> Self {
        match err {
            DemoError::Disabled => ApiError::not_found("Demo mode is disabled on this instance"),
            DemoError::NoPacks => ApiError::conflict(
                "The demo needs at least one installed YAML compliance pack to build sample data from",
            ),
            DemoError::UnsafeDir(detail) => {
                ApiError::conflict(format!("Demo mode is not available: {detail}"))
            }
            DemoError::RateLimited(wait) => ApiError::too_many_requests(
                "The demo was started, reset or removed too many times. Try again shortly.",
                wait,
            ),
            DemoError::Internal(detail) => {
                ApiError::internal(format!("Demo workspace error: {detail}"))
            }
        }
    }
}

/// Who is asking. Before first-run setup there are no accounts, so anyone who can reach the
/// instance may try the demo (the same people who could run the setup itself). After setup a
/// signed-in user of the primary workspace is required.
fn caller(primary: &AppState, headers: &HeaderMap) -> Result<Option<AuthUser>, ApiError> {
    let user_count: i64 = {
        let conn = primary.db.lock();
        conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .map_err(|e| ApiError::internal(format!("Failed checking setup state: {e}")))?
    };
    if user_count == 0 {
        return Ok(None);
    }
    authenticate(primary, headers).map(Some)
}

fn require_editor(who: &Option<AuthUser>) -> Result<(), ApiError> {
    match who {
        Some(user) => require_min_role(user, Role::Editor),
        None => Ok(()),
    }
}

fn record(primary: &AppState, who: &Option<AuthUser>, action: &str, metadata: Value) {
    if let Some(user) = who {
        let conn = primary.db.lock();
        let _ = append_audit_event(
            &conn,
            &user.org_id,
            Some(&user.entity_id),
            &user.email,
            action,
            "demo-workspace",
            metadata,
        );
    }
}

fn status_body(manager: &DemoManager) -> Value {
    let summary = manager.summary();
    json!({
        "enabled": manager.enabled(),
        "active": summary.is_some(),
        "summary": summary,
    })
}

/// A session inside the demo workspace. Nobody is an admin there: a viewer of the primary
/// workspace stays a viewer, everyone else is an editor. That is enough to upload evidence,
/// re-evaluate, triage and export, and keeps plugin installation and user management out.
/// The demo session token travels only in its own HttpOnly cookie,
/// never in the response body or browser storage: page scripts have
/// no copy to leak, and the primary session cookie is untouched.
fn demo_session_response(
    demo: &ActiveDemo,
    who: &Option<AuthUser>,
    headers: &HeaderMap,
) -> Result<(StatusCode, HeaderMap, Json<Value>), ApiError> {
    let (body, cookie) = demo_session(demo, who, headers)?;
    let mut resp_headers = HeaderMap::new();
    if let Ok(hv) = HeaderValue::from_str(&cookie) {
        resp_headers.insert(header::SET_COOKIE, hv);
    }
    Ok((StatusCode::OK, resp_headers, Json(body)))
}

fn demo_session(
    demo: &ActiveDemo,
    who: &Option<AuthUser>,
    headers: &HeaderMap,
) -> Result<(Value, String), ApiError> {
    let (email, role) = match who.as_ref().map(|u| u.role) {
        Some(Role::Viewer) => (DEMO_VIEWER_EMAIL, Role::Viewer),
        _ => (DEMO_EDITOR_EMAIL, Role::Editor),
    };
    let user = {
        let conn = demo.state.db.lock();
        let user_id: String = conn
            .query_row(
                "SELECT id FROM users WHERE email = ?1",
                params![email],
                |r| r.get(0),
            )
            .map_err(|e| ApiError::internal(format!("Demo user is missing: {e}")))?;
        query_user_out(&conn, &user_id)?
    };
    let (token, claims) = create_access_token(
        &user.id,
        &user.org_id,
        &user.default_entity_id,
        role,
        &user.email,
        &demo.state.settings.jwt_secret,
        demo.state.settings.jwt_expire_minutes,
    )
    .map_err(ApiError::internal)?;
    {
        let conn = demo.state.db.lock();
        record_session(
            &conn,
            &claims,
            None,
            headers
                .get(header::USER_AGENT)
                .and_then(|v| v.to_str().ok()),
        );
    }
    let cookie = build_named_cookie(
        &demo.state,
        DEMO_COOKIE_NAME,
        &token,
        demo.state.settings.jwt_expire_minutes * 60,
    );
    Ok((
        json!({
            "user": user,
            "summary": demo.summary,
        }),
        cookie,
    ))
}

pub async fn status(
    State(manager): State<DemoManager>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    caller(manager.primary(), &headers)?;
    Ok(Json(status_body(&manager)))
}

pub async fn start(
    State(manager): State<DemoManager>,
    headers: HeaderMap,
) -> Result<(StatusCode, HeaderMap, Json<Value>), ApiError> {
    let who = caller(manager.primary(), &headers)?;
    if who.is_none() {
        verify_bootstrap_token(&manager.primary().settings, &headers)?;
    }
    let existed = manager.summary().is_some();
    if !existed {
        // Building the workspace writes to disk; a viewer may only enter one that exists.
        require_editor(&who)?;
        manager.available()?;
        manager.throttle()?;
    }
    let demo = manager.ensure().await?;
    if !existed {
        record(
            manager.primary(),
            &who,
            "demo.start",
            json!({"controls": demo.summary.controls, "packs": demo.summary.packs}),
        );
    }
    demo_session_response(&demo, &who, &headers)
}

pub async fn reset(
    State(manager): State<DemoManager>,
    headers: HeaderMap,
) -> Result<(StatusCode, HeaderMap, Json<Value>), ApiError> {
    let who = caller(manager.primary(), &headers)?;
    if who.is_none() {
        verify_bootstrap_token(&manager.primary().settings, &headers)?;
    }
    require_editor(&who)?;
    manager.available()?;
    manager.throttle()?;
    let demo = manager.reset().await?;
    record(
        manager.primary(),
        &who,
        "demo.reset",
        json!({"controls": demo.summary.controls, "packs": demo.summary.packs}),
    );
    demo_session_response(&demo, &who, &headers)
}

pub async fn remove(
    State(manager): State<DemoManager>,
    headers: HeaderMap,
) -> Result<(StatusCode, HeaderMap, Json<Value>), ApiError> {
    let who = caller(manager.primary(), &headers)?;
    if who.is_none() {
        verify_bootstrap_token(&manager.primary().settings, &headers)?;
    }
    require_editor(&who)?;
    manager.available()?;
    manager.throttle()?;
    let removed = manager.remove().await?;
    if removed {
        record(manager.primary(), &who, "demo.remove", json!({}));
    }
    let mut resp_headers = HeaderMap::new();
    let clear = build_named_cookie(manager.primary(), DEMO_COOKIE_NAME, "", 0);
    if let Ok(hv) = HeaderValue::from_str(&clear) {
        resp_headers.insert(header::SET_COOKIE, hv);
    }
    Ok((
        StatusCode::OK,
        resp_headers,
        Json(json!({ "removed": removed })),
    ))
}
