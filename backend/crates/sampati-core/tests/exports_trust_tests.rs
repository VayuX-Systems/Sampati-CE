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

async fn body_json(resp: axum::response::Response) -> Value {
    let cookie_token = cookie_session_token(resp.headers());
    let bytes = to_bytes(resp.into_body(), 10 * 1024 * 1024).await.unwrap();
    let mut value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let (Some(token), Some(obj)) = (cookie_token, value.as_object_mut()) {
        obj.entry("access_token".to_string())
            .or_insert(Value::String(token));
    }
    value
}

async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let resp = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    (status, body_json(resp).await)
}

/// An app with one framework: one evaluated passing control with
/// evidence and a citation, plus two unevaluated controls, so most of
/// the report is unknown.
async fn seeded_app() -> (tempfile::TempDir, AppState, axum::Router, String) {
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings::for_test(temp.path());
    let state = AppState::initialize(settings, None).unwrap();
    let app = build_router(state.clone());
    let boot = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "org_name": "Export Trust Corp",
                        "entity_name": "Export Trust Entity",
                        "industry": "FinTech",
                        "admin_email": "admin@export-trust.in",
                        "admin_name": "Export Admin",
                        "admin_password": "ExportPass#2026!Secure"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(boot.status(), StatusCode::CREATED);
    let boot_body = body_json(boot).await;
    let token = boot_body["access_token"].as_str().unwrap().to_string();
    let org_id = boot_body["user"]["org_id"].as_str().unwrap().to_string();
    let entity_id = boot_body["user"]["default_entity_id"]
        .as_str()
        .unwrap()
        .to_string();

    let conn = state.db.lock();
    let now_s = chrono::Utc::now().to_rfc3339();
    for (id, cid, title) in [
        ("c-1", "DPDP-01", "Encryption enabled"),
        ("c-2", "DPDP-02", "Breach drill"),
        ("c-3", "DPDP-03", "Consent records"),
    ] {
        conn.execute(
            "INSERT INTO controls (id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint, created_at, updated_at)
             VALUES (?1, 'pack', ?2, 'DPDP', '2023', ?3, 'desc', 'cat', 'high', '[]', 168, '{}', NULL, '[{\"source\":\"DPDP Act\",\"clause\":\"Sec 8(5)\"}]', 'Fix it', 'admin', ?4, ?4)",
            rusqlite::params![id, cid, title, &now_s],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
         VALUES ('ev-1', ?1, ?2, NULL, '1.0.0', 'platform.test', 'test.encryption', 'res-1', 'Server One', 'complete', NULL, '{}', '{}', 'hash-ev-1', NULL, ?3, ?3)",
        rusqlite::params![&org_id, &entity_id, &now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen, created_at, updated_at)
         VALUES ('f-1', ?1, ?2, 'DPDP', '2023', 'DPDP-01', 'Encryption enabled', 'high', 'res-1', 'pass', 'On', 'Keep on', '[\"ev-1\"]', '{}', NULL, '', ?3, ?3, ?3, ?3)",
        rusqlite::params![&org_id, &entity_id, &now_s],
    )
    .unwrap();
    drop(conn);
    (temp, state, app, token)
}

#[tokio::test]
async fn typo_scope_fails_loudly_and_empty_scope_cannot_export() {
    let (_temp, _state, app, token) = seeded_app().await;

    let (status, body) = send(
        &app,
        "POST",
        "/v1/exports",
        &token,
        Some(json!({"format": "json", "framework": "DPDPP"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["detail"].as_str().unwrap().contains("DPDP"),
        "error should list valid frameworks: {body}"
    );

    let (status, body) = send(
        &app,
        "POST",
        "/v1/exports",
        &token,
        Some(json!({"format": "csv", "framework": "DPDP", "status": "passed"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["detail"].as_str().unwrap().contains("pass, fail"));

    // A valid scope with no matching rows is refused, not a silent
    // empty success.
    let (status, body) = send(
        &app,
        "POST",
        "/v1/exports",
        &token,
        Some(json!({"format": "pdf", "framework": "DPDP", "status": "fail"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["detail"].as_str().unwrap().contains("No rows match"));

    // Preview validates the same way.
    let (status, _) = send(
        &app,
        "POST",
        "/v1/exports/preview",
        &token,
        Some(json!({"framework": "nope"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn preview_and_json_tell_the_same_story_as_csv() {
    let (_temp, _state, app, token) = seeded_app().await;

    let (status, preview) = send(
        &app,
        "POST",
        "/v1/exports/preview",
        &token,
        Some(json!({"framework": "DPDP"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["row_count"], 3);
    assert_eq!(preview["pass_count"], 1);
    assert_eq!(preview["unknown_count"], 2);
    assert_eq!(preview["unevaluated_count"], 2);
    assert_eq!(preview["evidence_reference_count"], 1);
    assert_eq!(preview["readiness"]["audit_ready"], false);
    assert_eq!(preview["readiness"]["label"], "Not audit-ready yet");
    assert!(preview["warning"].as_str().unwrap().contains("unknown"));
    assert_eq!(preview["sample_rows"].as_array().unwrap().len(), 3);

    // JSON carries citations, evidence references and unevaluated rows,
    // with the same row count as the preview.
    let (status, created) = send(
        &app,
        "POST",
        "/v1/exports",
        &token,
        Some(json!({"format": "json", "framework": "DPDP"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["row_count"], 3);
    assert!(created["expires_at"].as_str().is_some());
    let json_id = created["id"].as_str().unwrap().to_string();

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/v1/exports/{json_id}/download"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let payload = body_json(resp).await;
    assert_eq!(payload["count"], 3);
    assert_eq!(payload["findings"].as_array().unwrap().len(), 3);
    assert_eq!(payload["rows"].as_array().unwrap().len(), 3);
    assert_eq!(payload["readiness"]["audit_ready"], false);
    assert_eq!(payload["metadata"]["framework"], "DPDP");
    let rows = payload["rows"].as_array().unwrap();
    let evaluated = rows
        .iter()
        .find(|r| r["finding"]["control_id"] == "DPDP-01")
        .unwrap();
    assert_eq!(evaluated["citations"][0]["clause"], "Sec 8(5)");
    assert_eq!(
        evaluated["evidence_references"][0]["content_hash"],
        "hash-ev-1"
    );
    assert_eq!(evaluated["pass_basis"], "collected_evidence");
    let unevaluated: Vec<_> = rows
        .iter()
        .filter(|r| r["is_unevaluated"] == true)
        .collect();
    assert_eq!(unevaluated.len(), 2);
    assert_eq!(payload["evidence_appendix"].as_array().unwrap().len(), 1);

    // CSV has the same three rows and marks the unevaluated ones.
    let (status, created) = send(
        &app,
        "POST",
        "/v1/exports",
        &token,
        Some(json!({"format": "csv", "framework": "DPDP"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["row_count"], 3);
    let csv_id = created["id"].as_str().unwrap().to_string();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/v1/exports/{csv_id}/download"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let csv = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(csv.contains("is_unevaluated"), "{csv}");
    assert_eq!(csv.lines().count(), 4, "header plus three rows: {csv}");
    assert!(csv.contains("DPDP-02") && csv.contains("Sec 8(5)"));
}

#[tokio::test]
async fn downloads_are_audited_checksum_verified_and_exports_expire() {
    let (_temp, state, app, token) = seeded_app().await;

    let (status, created) = send(
        &app,
        "POST",
        "/v1/exports",
        &token,
        Some(json!({"format": "csv", "framework": "DPDP"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = created["id"].as_str().unwrap().to_string();

    let (status, _) = send(
        &app,
        "GET",
        &format!("/v1/exports/{id}/download"),
        &token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, events) = send(
        &app,
        "GET",
        "/v1/audit-events?action=export.download",
        &token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = events.as_array().unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["target"], id);
    assert_eq!(events[0]["actor"], "admin@export-trust.in");

    // Tampered stored content must not download.
    {
        let conn = state.db.lock();
        conn.execute(
            "UPDATE exports SET content = 'tampered' WHERE id = ?1",
            [&id],
        )
        .unwrap();
    }
    let (status, body) = send(
        &app,
        "GET",
        &format!("/v1/exports/{id}/download"),
        &token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    assert!(body["detail"].as_str().unwrap().contains("checksum"));

    // Manual deletion works and is audited.
    let (status, _) = send(&app, "DELETE", &format!("/v1/exports/{id}"), &token, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(
        &app,
        "GET",
        &format!("/v1/exports/{id}/download"),
        &token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // An export older than the retention window expires on download and
    // is purged from the list.
    let (status, created) = send(
        &app,
        "POST",
        "/v1/exports",
        &token,
        Some(json!({"format": "json", "framework": "DPDP"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let old_id = created["id"].as_str().unwrap().to_string();
    {
        let conn = state.db.lock();
        let old = (chrono::Utc::now() - chrono::Duration::days(91)).to_rfc3339();
        conn.execute(
            "UPDATE exports SET created_at = ?1 WHERE id = ?2",
            rusqlite::params![&old, &old_id],
        )
        .unwrap();
    }
    let (status, body) = send(
        &app,
        "GET",
        &format!("/v1/exports/{old_id}/download"),
        &token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::GONE, "{body}");
    let (status, list) = send(&app, "GET", "/v1/exports", &token, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != old_id),
        "expired export should be purged: {list}"
    );
}
