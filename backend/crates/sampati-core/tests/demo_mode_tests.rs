use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use sampati_core::contracts::ControlDefinition;
use sampati_core::core::demo::{
    DEMO_MAX_UPLOAD_BYTES, DEMO_ORG_NAME, DEMO_UPLOAD_QUOTA_BYTES, DemoPaths, EvidenceFreshness,
    demo_dir_problem, demo_settings, find_existing, plan_seed,
};
use sampati_core::core::extensions::AppExtensionHooks;
use sampati_core::core::plugin_loader::discover_plugins;
use sampati_core::core::security::hash_password;
use sampati_core::db::FindingRow;
use serde_json::{Value, json};
use tower::ServiceExt;

const YAML_CONTROLS: usize = 24;
const MANUAL_CONTROLS: usize = 10;

/// A made-up pack: 24 YAML controls spread over 8 evidence types and 10 manual controls.
/// With the seeding rules that gives 14 + 6 passing, 4 failing and 6 + 4 unknown.
fn write_unit_pack(plugins_dir: &Path) {
    let pack = plugins_dir.join("unit-demo");
    std::fs::create_dir_all(pack.join("controls")).unwrap();
    let types: String = (0..8).map(|i| format!("  - \"unit.t{i}\"\n")).collect();
    std::fs::write(
        pack.join("manifest.yaml"),
        format!(
            r#"schema_version: "1.0.0"
id: "unit.demo"
name: "Unit Demo Pack"
version: "0.1.0"
plugin_type: "compliance"
sdk_version: ">=0.1.0,<0.2.0"
runtime: "yaml"
entrypoint: "controls"
description: "Declarative pack used to exercise demo mode."
framework: "UNIT"
framework_version: "1"
requires_evidence_types:
{types}"#
        ),
    )
    .unwrap();

    let mut controls = String::from("controls:\n");
    for i in 0..YAML_CONTROLS {
        let (field, op, value) = match i {
            0 => ("response_days".to_string(), "lte", "90".to_string()),
            8 => ("response_days".to_string(), "lte", "30".to_string()),
            1 => (
                "normalized.review.count".to_string(),
                "gte",
                "1".to_string(),
            ),
            _ => (format!("check_{i:02}_ok"), "eq", "true".to_string()),
        };
        controls.push_str(&format!(
            r#"- schema_version: 1.0.0
  control_id: UNIT-Y{i:02}
  framework: UNIT
  framework_version: "1"
  title: Automated check {i}
  description: YAML control.
  category: technical
  severity: high
  owner_role_hint: admin
  requires:
  - unit.t{t}
  max_evidence_age_hours: 720
  rule:
    engine: yaml
    quantifier: all
    all_of:
    - field: {field}
      op: {op}
      value: {value}
  citations:
  - source: Unit Standard
    clause: "{i}"
  remediation: Fix check {i}.
"#,
            t = i % 8
        ));
    }
    for i in 0..MANUAL_CONTROLS {
        controls.push_str(&format!(
            r#"- schema_version: 1.0.0
  control_id: UNIT-M{i:02}
  framework: UNIT
  framework_version: "1"
  title: Policy document {i} is on file
  description: Manual control.
  category: governance
  severity: medium
  owner_role_hint: admin
  requires:
  - unit.t0
  max_evidence_age_hours: 720
  rule:
    engine: manual
  manual_evidence:
    guidance: Upload the policy.
    accepted_types:
    - pdf
    review_interval_days: 180
  citations:
  - source: Unit Standard
    clause: "M{i}"
  remediation: Write and upload the policy.
"#
        ));
    }
    std::fs::write(pack.join("controls").join("controls.yaml"), controls).unwrap();
}

struct Instance {
    _temp: tempfile::TempDir,
    settings: Settings,
    state: AppState,
    app: Router,
}

fn instance_with(configure: impl FnOnce(&mut Settings)) -> Instance {
    let temp = tempfile::tempdir().unwrap();
    let mut settings = Settings::for_test(temp.path());
    write_unit_pack(&settings.plugins_dir);
    configure(&mut settings);
    let state = AppState::initialize(settings.clone(), None).unwrap();
    let app = build_router(state.clone());
    Instance {
        _temp: temp,
        settings,
        state,
        app,
    }
}

fn instance() -> Instance {
    instance_with(|_| {})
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

fn inject_cookie_token(headers: &axum::http::HeaderMap, value: &mut Value) {
    if let (Some(token), Some(obj)) = (cookie_session_token(headers), value.as_object_mut()) {
        obj.entry("access_token".to_string())
            .or_insert(Value::String(token));
    }
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    demo: bool,
    body: Option<Value>,
) -> (StatusCode, Value, axum::http::HeaderMap) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if demo {
        req = req.header("X-Sampati-Workspace", "demo");
    }
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), 10 * 1024 * 1024).await.unwrap();
    let mut value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    inject_cookie_token(&headers, &mut value);
    (status, value, headers)
}

async fn start_demo(app: &Router, token: Option<&str>) -> (String, Value) {
    let (status, body, _) = send(app, "POST", "/v1/demo/start", token, false, None).await;
    assert_eq!(status, StatusCode::OK, "start failed: {body}");
    (body["access_token"].as_str().unwrap().to_string(), body)
}

async fn bootstrap(app: &Router) -> String {
    let (status, body, _) = send(
        app,
        "POST",
        "/v1/auth/bootstrap",
        None,
        false,
        Some(json!({
            "org_name": "Real Org",
            "entity_name": "Real Entity",
            "industry": "SaaS",
            "admin_email": "admin@example.com",
            "admin_name": "Real Admin",
            "admin_password": "StrongAdminPassword123!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "bootstrap failed: {body}");
    body["access_token"].as_str().unwrap().to_string()
}

fn primary_count(state: &AppState, table: &str) -> i64 {
    let conn = state.db.lock();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn demo_dirs(settings: &Settings) -> usize {
    std::fs::read_dir(&settings.demo_dir)
        .map(|rd| rd.filter_map(Result::ok).count())
        .unwrap_or(0)
}

#[test]
fn seed_plan_is_fixed_by_position_and_follows_the_rules() {
    let temp = tempfile::tempdir().unwrap();
    write_unit_pack(temp.path());
    let registry = discover_plugins(temp.path());
    assert!(
        registry.load_errors.is_empty(),
        "{:?}",
        registry.load_errors
    );
    let controls = registry.compliance_plugins["unit.demo"].controls.clone();

    let plan = plan_seed(&controls);
    let mut reversed = controls.clone();
    reversed.reverse();
    assert_eq!(plan, plan_seed(&reversed), "input order must not matter");

    let freshness: Vec<EvidenceFreshness> = plan.evidence.iter().map(|e| e.freshness).collect();
    assert_eq!(plan.evidence.len(), 8);
    assert_eq!(freshness[5], EvidenceFreshness::Stale);
    assert_eq!(freshness[7], EvidenceFreshness::Missing);
    assert_eq!(
        freshness
            .iter()
            .filter(|f| **f == EvidenceFreshness::Fresh)
            .count(),
        6
    );
    for record in &plan.evidence {
        assert_eq!(record.raw["demo_data"], json!(true));
    }

    // Controls 0 and 8 share a field with bounds "<= 90" and "<= 30": the tighter one is kept.
    let t0 = &plan.evidence[0];
    assert_eq!(t0.evidence_type, "unit.t0");
    assert_eq!(t0.normalized["response_days"], json!(30));
    // A nested, prefixed field path is written where the evaluator will look for it.
    assert_eq!(plan.evidence[1].normalized["review"]["count"], json!(1));

    assert_eq!(plan.intended_failures.len(), 4);
    let broken = &plan.intended_failures[0];
    assert_eq!(broken, "UNIT-Y02");
    assert_eq!(plan.evidence[2].normalized["check_02_ok"], json!(false));
    assert_eq!(plan.evidence[3].normalized["check_03_ok"], json!(true));

    assert_eq!(plan.manual_uploads.len(), 7);
    let expired: Vec<&str> = plan
        .manual_uploads
        .iter()
        .filter(|m| m.expired)
        .map(|m| m.control_id.as_str())
        .collect();
    assert_eq!(expired, vec!["UNIT-M03"]);
}

#[tokio::test]
async fn fresh_install_can_enter_the_demo_and_the_primary_workspace_stays_empty() {
    let inst = instance();
    let app = &inst.app;

    let (_, status_body, _) = send(app, "GET", "/v1/auth/status", None, false, None).await;
    assert_eq!(status_body["bootstrapped"], json!(false));
    assert_eq!(status_body["workspace"], json!("primary"));
    assert_eq!(status_body["demo_available"], json!(true));

    let (token, started) = start_demo(app, None).await;
    assert_eq!(started["user"]["role"], json!("editor"));
    let summary = &started["summary"];
    assert_eq!(summary["packs"], json!(1));
    assert_eq!(summary["controls"], json!(YAML_CONTROLS + MANUAL_CONTROLS));
    assert_eq!(summary["evidence_records"], json!(7));
    assert_eq!(summary["manual_uploads"], json!(7));
    assert_eq!(summary["findings_pass"], json!(20));
    assert_eq!(summary["findings_fail"], json!(4));
    assert_eq!(summary["findings_unknown"], json!(10));

    // Inside the demo: labelled organization, a posture, failing controls, evidence, an export.
    let (_, demo_status, _) = send(app, "GET", "/v1/auth/status", None, true, None).await;
    assert_eq!(demo_status["workspace"], json!("demo"));
    assert_eq!(demo_status["bootstrapped"], json!(true));
    assert_eq!(demo_status["demo_available"], json!(false));

    let (code, overview, _) = send(app, "GET", "/v1/overview", Some(&token), true, None).await;
    assert_eq!(code, StatusCode::OK, "{overview}");
    assert_eq!(overview["organization_name"], json!(DEMO_ORG_NAME));
    assert_eq!(overview["total_controls"], json!(34));
    assert_eq!(overview["status_counts"]["fail"], json!(4));
    assert_eq!(overview["status_counts"]["pass"], json!(20));

    let (_, failing, _) = send(
        app,
        "GET",
        "/v1/findings?status=fail",
        Some(&token),
        true,
        None,
    )
    .await;
    let failing = failing.as_array().unwrap();
    assert_eq!(failing.len(), 4);
    // Varied fictional resources, not one resource for everything.
    assert!(
        failing
            .iter()
            .all(|f| f["resource_id"].as_str().unwrap().starts_with("demo:"))
    );
    let distinct_resources: std::collections::HashSet<&str> = failing
        .iter()
        .filter_map(|f| f["resource_id"].as_str())
        .collect();
    assert!(
        distinct_resources.len() > 1,
        "demo findings should span varied resources: {distinct_resources:?}"
    );
    // Open findings are assigned with working notes.
    assert!(
        failing.iter().all(|f| !f["owner_user_id"].is_null()
            && f["triage_note"].as_str().unwrap().contains("Demo data")),
        "demo findings should be assigned: {failing:?}"
    );

    let (_, evidence, _) = send(app, "GET", "/v1/evidence", Some(&token), true, None).await;
    let evidence = evidence.as_array().unwrap();
    assert_eq!(evidence.len(), 7);
    assert!(evidence.iter().all(|e| e["source_plugin_id"] == "demo.seed"
        && e["resource_name"].as_str().unwrap().contains("demo data")));

    let (_, exports, _) = send(app, "GET", "/v1/exports", Some(&token), true, None).await;
    let export_id = exports[0]["id"].as_str().unwrap().to_string();
    let (code, download_body, headers) = send(
        app,
        "GET",
        &format!("/v1/exports/{export_id}/download"),
        Some(&token),
        true,
        None,
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{download_body} for {exports}");
    let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(
        disposition.contains("sampati-DEMO-findings-"),
        "{disposition}"
    );

    // A believable posture trend: several weekly snapshots improving
    // towards today, not a single point.
    let (_, history, _) = send(app, "GET", "/v1/posture/history", Some(&token), true, None).await;
    let points = history["overall"].as_array().cloned().unwrap_or_default();
    assert!(
        points.len() >= 4,
        "demo trend should have weekly points: {history}"
    );
    let first_score = points.first().unwrap()["posture_score"].as_f64().unwrap();
    let last_score = points.last().unwrap()["posture_score"].as_f64().unwrap();
    assert!(
        last_score >= first_score,
        "demo trend should improve: {first_score} -> {last_score}"
    );

    // Sample documents are real downloadable files.
    let (_, manual, _) = send(app, "GET", "/v1/evidence/manual", Some(&token), true, None).await;
    let manual = manual.as_array().unwrap();
    assert!(!manual.is_empty(), "demo manual evidence missing");
    assert!(
        manual
            .iter()
            .all(|m| !m["storage_key"].is_null() && !m["original_filename"].is_null()),
        "demo sample documents should be downloadable: {manual:?}"
    );
    let manual_id = manual[0]["id"].as_str().unwrap().to_string();
    let (code, doc_body, _) = send(
        app,
        "GET",
        &format!("/v1/evidence/manual/{manual_id}/download"),
        Some(&token),
        true,
        None,
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{doc_body}");

    // Nothing reached the primary database.
    for table in [
        "organizations",
        "entities",
        "users",
        "evidence",
        "manual_evidence_uploads",
        "findings",
        "exports",
        "audit_events",
    ] {
        assert_eq!(primary_count(&inst.state, table), 0, "primary {table}");
    }
    assert_eq!(primary_count(&inst.state, "controls"), 34);

    // A demo token is worthless on the primary workspace and first-run setup still works.
    let (code, _, _) = send(app, "GET", "/v1/overview", Some(&token), false, None).await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    let admin = bootstrap(app).await;
    let (code, real, _) = send(app, "GET", "/v1/overview", Some(&admin), false, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(real["organization_name"], json!("Real Org"));
    assert_eq!(real["total_findings"], json!(0));
    // ...and a primary token is worthless inside the demo.
    let (code, _, _) = send(app, "GET", "/v1/overview", Some(&admin), true, None).await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn reset_restores_the_seed_and_remove_deletes_the_workspace() {
    let inst = instance();
    let app = &inst.app;
    let admin = bootstrap(app).await;
    let primary_evidence_before = primary_count(&inst.state, "manual_evidence_uploads");

    let (token, _) = start_demo(app, Some(&admin)).await;
    let (code, created, _) = send(
        app,
        "POST",
        "/v1/evidence/manual",
        Some(&token),
        true,
        Some(json!({
            "control_id": "UNIT-M06",
            "title": "Added while exploring",
            "document_ref": "demo://extra",
            "file_type": "pdf",
            "summary": "",
            "attestation": "I attest this demo document is current for the demo.",
            "expires_at": (chrono::Utc::now() + chrono::Duration::days(90)).to_rfc3339()
        })),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let (_, manual, _) = send(app, "GET", "/v1/evidence/manual", Some(&token), true, None).await;
    assert_eq!(manual.as_array().unwrap().len(), 8);
    let (_, overview, _) = send(app, "GET", "/v1/overview", Some(&token), true, None).await;
    assert_eq!(overview["status_counts"]["pass"], json!(21));
    assert_eq!(
        primary_count(&inst.state, "manual_evidence_uploads"),
        primary_evidence_before,
        "an upload made in the demo must not land in the primary workspace"
    );

    // Starting again returns the same workspace, changes included.
    let (again, _) = start_demo(app, Some(&admin)).await;
    let (_, manual, _) = send(app, "GET", "/v1/evidence/manual", Some(&again), true, None).await;
    assert_eq!(manual.as_array().unwrap().len(), 8);

    let (code, reset, _) = send(app, "POST", "/v1/demo/reset", Some(&admin), false, None).await;
    assert_eq!(code, StatusCode::OK, "{reset}");
    let fresh = reset["access_token"].as_str().unwrap().to_string();
    let (_, manual, _) = send(app, "GET", "/v1/evidence/manual", Some(&fresh), true, None).await;
    assert_eq!(manual.as_array().unwrap().len(), 7);
    let (_, overview, _) = send(app, "GET", "/v1/overview", Some(&fresh), true, None).await;
    assert_eq!(overview["status_counts"]["pass"], json!(20));
    assert_eq!(overview["status_counts"]["fail"], json!(4));
    assert_eq!(demo_dirs(&inst.settings), 1, "the old workspace is deleted");
    let (code, _, _) = send(app, "GET", "/v1/overview", Some(&token), true, None).await;
    assert_eq!(
        code,
        StatusCode::UNAUTHORIZED,
        "sessions do not survive a reset"
    );

    let (code, removed, _) = send(app, "DELETE", "/v1/demo", Some(&admin), false, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(removed["removed"], json!(true));
    assert!(find_existing(&inst.settings.demo_dir).is_none());
    assert_eq!(demo_dirs(&inst.settings), 0);
    let (code, _, _) = send(app, "GET", "/v1/overview", Some(&fresh), true, None).await;
    assert_eq!(code, StatusCode::GONE);
    let (_, status, _) = send(app, "GET", "/v1/demo", Some(&admin), false, None).await;
    assert_eq!(status["active"], json!(false));
    let (_, removed, _) = send(app, "DELETE", "/v1/demo", Some(&admin), false, None).await;
    assert_eq!(removed["removed"], json!(false));

    // The primary workspace is exactly as it was, with the demo actions in its audit trail.
    let (_, real, _) = send(app, "GET", "/v1/overview", Some(&admin), false, None).await;
    assert_eq!(real["organization_name"], json!("Real Org"));
    assert_eq!(real["total_findings"], json!(0));
    assert_eq!(primary_count(&inst.state, "evidence"), 0);
    let (_, audit, _) = send(app, "GET", "/v1/audit-events", Some(&admin), false, None).await;
    let actions: Vec<&str> = audit
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["action"].as_str())
        .filter(|a| a.starts_with("demo."))
        .collect();
    assert_eq!(actions.len(), 3, "{actions:?}");
}

#[tokio::test]
async fn after_setup_the_demo_needs_a_signed_in_user_and_nobody_is_admin_in_it() {
    let inst = instance();
    let app = &inst.app;
    let admin = bootstrap(app).await;

    for (method, uri) in [
        ("GET", "/v1/demo"),
        ("POST", "/v1/demo/start"),
        ("POST", "/v1/demo/reset"),
        ("DELETE", "/v1/demo"),
    ] {
        let (code, _, _) = send(app, method, uri, None, false, None).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    assert_eq!(demo_dirs(&inst.settings), 0);

    let (code, _, _) = send(
        app,
        "POST",
        "/v1/users",
        Some(&admin),
        false,
        Some(json!({
            "email": "viewer@example.com",
            "full_name": "Real Viewer",
            "password": "StrongViewerPassword123!",
            "role": "viewer"
        })),
    )
    .await;
    assert_eq!(code, StatusCode::PAYMENT_REQUIRED);
    {
        let conn = inst.state.db.lock();
        let hash = hash_password("StrongViewerPassword123!").unwrap();
        conn.execute("INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, created_at, updated_at) SELECT 'viewer-id', org_id, default_entity_id, 'viewer@example.com', 'Real Viewer', ?1, 'viewer', 1, created_at, updated_at FROM users WHERE email='admin@example.com'", rusqlite::params![hash]).unwrap();
    }
    let (_, login, _) = send(
        app,
        "POST",
        "/v1/auth/login",
        None,
        false,
        Some(json!({"email": "viewer@example.com", "password": "StrongViewerPassword123!"})),
    )
    .await;
    let viewer = login["access_token"].as_str().unwrap().to_string();

    // A viewer cannot create, reset or remove the workspace, only enter one that exists.
    let (code, _, _) = send(app, "POST", "/v1/demo/start", Some(&viewer), false, None).await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    assert_eq!(demo_dirs(&inst.settings), 0);

    let (demo_editor, started) = start_demo(app, Some(&admin)).await;
    assert_eq!(started["user"]["role"], json!("editor"));
    let (demo_viewer, started) = start_demo(app, Some(&viewer)).await;
    assert_eq!(started["user"]["role"], json!("viewer"));
    for (method, uri) in [("POST", "/v1/demo/reset"), ("DELETE", "/v1/demo")] {
        let (code, _, _) = send(app, method, uri, Some(&viewer), false, None).await;
        assert_eq!(code, StatusCode::FORBIDDEN, "{method} {uri}");
    }

    let (code, _, _) = send(
        app,
        "POST",
        "/v1/findings/evaluate",
        Some(&demo_viewer),
        true,
        None,
    )
    .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    let (code, _, _) = send(
        app,
        "POST",
        "/v1/findings/evaluate",
        Some(&demo_editor),
        true,
        None,
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    let (code, _, _) = send(
        app,
        "POST",
        "/v1/users",
        Some(&demo_editor),
        true,
        Some(json!({
            "email": "x@example.com",
            "full_name": "X",
            "password": "StrongViewerPassword123!",
            "role": "admin"
        })),
    )
    .await;
    assert_eq!(
        code,
        StatusCode::FORBIDDEN,
        "no admin rights inside the demo"
    );

    // The management endpoints ignore the workspace header and never accept a demo session.
    let (code, _, _) = send(
        app,
        "POST",
        "/v1/demo/reset",
        Some(&demo_editor),
        true,
        None,
    )
    .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn demo_workspace_is_reopened_after_a_restart() {
    let inst = instance();
    let (token, _) = start_demo(&inst.app, None).await;

    let restarted = build_router(AppState::initialize(inst.settings.clone(), None).unwrap());
    let (_, status, _) = send(&restarted, "GET", "/v1/demo", None, false, None).await;
    assert_eq!(status["active"], json!(true));
    assert_eq!(status["summary"]["findings_fail"], json!(4));
    let (code, overview, _) =
        send(&restarted, "GET", "/v1/overview", Some(&token), true, None).await;
    assert_eq!(code, StatusCode::OK, "{overview}");
    assert_eq!(overview["organization_name"], json!(DEMO_ORG_NAME));
    assert_eq!(demo_dirs(&inst.settings), 1);
}

#[tokio::test]
async fn demo_mode_can_be_switched_off_and_needs_a_pack() {
    let off = instance_with(|s| s.demo_mode_enabled = false);
    let (_, status, _) = send(&off.app, "GET", "/v1/auth/status", None, false, None).await;
    assert_eq!(status["demo_available"], json!(false));
    let (code, _, _) = send(&off.app, "POST", "/v1/demo/start", None, false, None).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    let (code, _, _) = send(&off.app, "GET", "/v1/overview", None, true, None).await;
    assert_eq!(code, StatusCode::GONE);
    assert_eq!(demo_dirs(&off.settings), 0);

    let empty = instance_with(|s| s.plugins_dir = s.plugins_dir.join("none-here"));
    let (code, body, _) = send(&empty.app, "POST", "/v1/demo/start", None, false, None).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(demo_dirs(&empty.settings), 0);
}

async fn upload(app: &Router, token: &str, control_id: &str, size: usize) -> (StatusCode, Value) {
    let boundary = "demo-test-boundary";
    let mut body = Vec::new();
    let expiry = (chrono::Utc::now() + chrono::Duration::days(180)).to_rfc3339();
    for (name, value) in [
        ("control_id", control_id),
        ("title", "Uploaded in the demo"),
        (
            "attestation",
            "I attest this demo document is current for the demo.",
        ),
        ("expires_at", expiry.as_str()),
    ] {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"policy.txt\"\r\nContent-Type: text/plain\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend(std::iter::repeat_n(b'a', size));
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let req = Request::builder()
        .method("POST")
        .uri("/v1/evidence/manual/upload")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("X-Sampati-Workspace", "demo")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, value)
}

#[test]
fn demo_dir_that_overlaps_the_primary_workspace_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let base = Settings::for_test(temp.path());
    std::fs::create_dir_all(&base.storage_dir).unwrap();
    std::fs::create_dir_all(&base.plugins_dir).unwrap();
    assert_eq!(
        demo_dir_problem(&base),
        None,
        "the default is a directory of its own"
    );

    let with = |dir: std::path::PathBuf| {
        let mut settings = base.clone();
        settings.demo_dir = dir;
        demo_dir_problem(&settings)
    };
    // Holds the primary database, blobs and plugins.
    assert!(with(temp.path().to_path_buf()).is_some());
    // The same place under another spelling.
    assert!(with(base.storage_dir.join("..")).is_some());
    assert!(with(base.storage_dir.clone()).is_some());
    assert!(with(base.plugins_dir.clone()).is_some());
    // Inside the evidence or plugin directory.
    assert!(with(base.storage_dir.join("demo")).is_some());
    assert!(with(base.plugins_dir.join("demo")).is_some());
    assert!(with(std::path::PathBuf::from("/")).is_some());
    // A sibling is fine, whether or not it exists yet.
    assert_eq!(with(temp.path().join("somewhere-else").join("demo")), None);
}

#[tokio::test]
async fn an_unsafe_demo_dir_switches_the_demo_off_and_nothing_is_deleted() {
    let inst = instance_with(|s| {
        s.demo_dir = s.storage_dir.parent().unwrap().to_path_buf();
    });
    let app = &inst.app;
    let blob = inst
        .settings
        .storage_dir
        .join("orgs")
        .join("real-evidence.pdf");
    std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
    std::fs::write(&blob, b"real evidence").unwrap();

    let (_, status, _) = send(app, "GET", "/v1/auth/status", None, false, None).await;
    assert_eq!(status["demo_available"], json!(false));
    for (method, uri) in [
        ("POST", "/v1/demo/start"),
        ("POST", "/v1/demo/reset"),
        ("DELETE", "/v1/demo"),
    ] {
        let (code, body, _) = send(app, method, uri, None, false, None).await;
        assert_eq!(code, StatusCode::CONFLICT, "{method} {uri}: {body}");
    }
    assert!(blob.is_file(), "primary evidence must survive");
    assert!(inst.settings.plugins_dir.join("unit-demo").is_dir());
    assert!(inst.settings.database_path.is_file());
}

#[tokio::test]
async fn reset_and_remove_only_delete_directories_the_demo_created() {
    let inst = instance();
    let app = &inst.app;
    start_demo(app, None).await;

    let foreign = inst.settings.demo_dir.join("not-ours");
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("keep.txt"), b"keep").unwrap();

    let (code, _, _) = send(app, "POST", "/v1/demo/reset", None, false, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        demo_dirs(&inst.settings),
        2,
        "one workspace and the foreign directory"
    );
    assert!(foreign.join("keep.txt").is_file());

    let (code, _, _) = send(app, "DELETE", "/v1/demo", None, false, None).await;
    assert_eq!(code, StatusCode::OK);
    assert!(find_existing(&inst.settings.demo_dir).is_none());
    assert_eq!(demo_dirs(&inst.settings), 1);
    assert!(foreign.join("keep.txt").is_file());
}

#[tokio::test]
async fn demo_uploads_are_capped_per_file_and_in_total() {
    let inst = instance();
    let app = &inst.app;
    let (token, _) = start_demo(app, None).await;

    let (code, body) = upload(app, &token, "UNIT-M06", DEMO_MAX_UPLOAD_BYTES + 1).await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE, "{body}");

    let allowed = usize::try_from(DEMO_UPLOAD_QUOTA_BYTES).unwrap() / DEMO_MAX_UPLOAD_BYTES;
    for n in 0..allowed {
        let (code, body) = upload(app, &token, "UNIT-M06", DEMO_MAX_UPLOAD_BYTES).await;
        assert_eq!(code, StatusCode::CREATED, "upload {n}: {body}");
    }
    let (code, body) = upload(app, &token, "UNIT-M06", 1024).await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert!(body["detail"].as_str().unwrap().contains("upload limit"));
    assert_eq!(primary_count(&inst.state, "manual_evidence_uploads"), 0);

    // A reset gives the allowance back.
    let (code, reset, _) = send(app, "POST", "/v1/demo/reset", None, false, None).await;
    assert_eq!(code, StatusCode::OK);
    let fresh = reset["access_token"].as_str().unwrap();
    let (code, body) = upload(app, fresh, "UNIT-M06", 1024).await;
    assert_eq!(code, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn starting_resetting_and_removing_the_demo_is_rate_limited() {
    let inst = instance();
    let app = &inst.app;
    start_demo(app, None).await;
    // Entering a demo that already exists costs nothing.
    for _ in 0..10 {
        start_demo(app, None).await;
    }

    let mut limited = None;
    for n in 0..10 {
        let (code, _, headers) = send(app, "POST", "/v1/demo/reset", None, false, None).await;
        if code == StatusCode::TOO_MANY_REQUESTS {
            limited = Some((n, headers));
            break;
        }
        assert_eq!(code, StatusCode::OK);
    }
    let (resets_allowed, headers) = limited.expect("resets must run into the limit");
    assert_eq!(
        resets_allowed, 5,
        "the first start counts as one of the six"
    );
    assert!(headers.contains_key(header::RETRY_AFTER));
    let (code, _, _) = send(app, "DELETE", "/v1/demo", None, false, None).await;
    assert_eq!(code, StatusCode::TOO_MANY_REQUESTS);

    // The demo that is there keeps working.
    let (token, _) = start_demo(app, None).await;
    let (code, _, _) = send(app, "GET", "/v1/overview", Some(&token), true, None).await;
    assert_eq!(code, StatusCode::OK);
}

#[derive(Default)]
struct CountingHooks {
    findings: AtomicUsize,
}

impl AppExtensionHooks for CountingHooks {
    fn edition(&self) -> &'static str {
        "enterprise"
    }

    fn on_finding_recorded(&self, _control: &ControlDefinition, _finding: &FindingRow) {
        self.findings.fetch_add(1, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn the_demo_has_its_own_keys_and_never_calls_the_primary_extension_hooks() {
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings::for_test(temp.path());
    write_unit_pack(&settings.plugins_dir);

    let paths = DemoPaths::new_generation(&temp.path().join("elsewhere")).unwrap();
    let demo = demo_settings(&settings, &paths);
    assert_ne!(demo.encryption_keys, settings.encryption_keys);
    assert!(settings.encryption_keys.iter().all(|key| {
        demo.encryption_keys
            .iter()
            .all(|d| !d.contains(key.as_str()))
    }));
    assert_ne!(demo.jwt_secret, settings.jwt_secret);
    assert_ne!(demo.api_key_digest_secret, settings.api_key_digest_secret);
    assert_eq!(demo.max_upload_bytes, DEMO_MAX_UPLOAD_BYTES);

    let hooks = Arc::new(CountingHooks::default());
    let state =
        AppState::initialize_with_extensions(settings.clone(), None, hooks.clone()).unwrap();
    let app = build_router(state);
    let (status, _, _) = send(&app, "GET", "/v1/auth/status", None, false, None).await;
    assert_eq!(status, StatusCode::OK);

    let (token, body) = start_demo(&app, None).await;
    assert!(body["summary"]["controls"].as_u64().unwrap() > 0);
    let (code, _, _) = send(
        &app,
        "POST",
        "/v1/findings/evaluate",
        Some(&token),
        true,
        None,
    )
    .await;
    assert!(
        code.is_success(),
        "re-evaluating in the demo failed: {code}"
    );
    assert_eq!(
        hooks.findings.load(Ordering::SeqCst),
        0,
        "findings recorded in the demo must not reach the primary hooks"
    );
    let (_, demo_status, _) = send(&app, "GET", "/v1/auth/status", Some(&token), true, None).await;
    assert_eq!(demo_status["edition"], json!("community"));
}
