//! Manual evidence must not pass a control on upload alone: expiry and
//! attestation are required, the control/framework are validated, manual
//! passes are labelled distinctly, expiry is warned about beforehand,
//! and empty/malformed rules never pass.

use std::collections::HashMap;
use std::path::Path;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use chrono::{Duration, Utc};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use sampati_core::contracts::{
    ControlDefinition, EvaluationStatus, RuleClause, RuleEngine, RuleSpec, Severity,
};
use sampati_core::core::plugin_loader::SubprocessPluginExecutor;
use sampati_core::core::rule_evaluator::evaluate_control;
use sampati_core::db::{EvidenceRow, ManualEvidenceRow, TenantScope};
use serde_json::{Value, json};
use tower::ServiceExt;

fn write_pack(plugins_dir: &Path) {
    let pack = plugins_dir.join("unit.manual");
    std::fs::create_dir_all(pack.join("controls")).unwrap();
    std::fs::write(
        pack.join("manifest.yaml"),
        r#"schema_version: "1.0.0"
id: "unit.manual"
name: "Unit Manual Pack"
version: "0.1.0"
plugin_type: "compliance"
sdk_version: ">=0.1.0,<0.2.0"
runtime: "yaml"
entrypoint: "controls"
description: "Declarative pack used to exercise manual evidence."
framework: "UNIT"
framework_version: "1"
requires_evidence_types:
  - "unit.policy"
"#,
    )
    .unwrap();
    std::fs::write(
        pack.join("controls").join("controls.yaml"),
        r#"controls:
- schema_version: 1.0.0
  control_id: MAN-1
  framework: UNIT
  framework_version: "1"
  title: A policy document is on file
  description: Manual control.
  category: governance
  severity: medium
  owner_role_hint: admin
  requires:
  - unit.policy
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
    clause: "1.1"
  remediation: Write and upload the policy.
- schema_version: 1.0.0
  control_id: AUTO-1
  framework: UNIT
  framework_version: "1"
  title: MFA is enforced
  description: Collected control.
  category: identity
  severity: high
  owner_role_hint: admin
  requires:
  - unit.policy
  max_evidence_age_hours: 720
  rule:
    engine: yaml
    all_of:
    - field: normalized.mfa_enabled
      op: eq
      value: true
  citations:
  - source: Unit Standard
    clause: "2.1"
  remediation: Enforce MFA.
"#,
    )
    .unwrap();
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
    let bytes = to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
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
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let req = match body {
        Some(body) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    (status, body_json(resp).await)
}

fn manual_body(expires_days: i64) -> Value {
    json!({
        "control_id": "MAN-1",
        "framework": "UNIT",
        "title": "IR Policy 2026",
        "document_ref": "policies/ir-2026.pdf",
        "file_type": "pdf",
        "summary": "Board approved",
        "attestation": "I attest this policy is current and board approved.",
        "expires_at": (Utc::now() + Duration::days(expires_days)).to_rfc3339(),
    })
}

#[tokio::test]
async fn manual_evidence_requires_expiry_attestation_and_real_control() {
    let temp = tempfile::tempdir().unwrap();
    let plugins_dir = temp.path().join("plugins");
    write_pack(&plugins_dir);
    let mut settings = Settings::for_test(temp.path());
    settings.plugins_dir = plugins_dir;
    let state = AppState::initialize(settings, None).unwrap();
    let app = build_router(state);

    let (status, boot) = send(
        &app,
        "POST",
        "/v1/auth/bootstrap",
        None,
        Some(json!({
            "org_name": "Manual Org",
            "entity_name": "Manual Entity",
            "industry": "SaaS",
            "admin_email": "admin@example.com",
            "admin_name": "Manual Admin",
            "admin_password": "StrongAdminPassword123!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let token = boot["access_token"].as_str().unwrap().to_string();

    // Every incomplete or mismatched submission is rejected.
    let mut no_attestation = manual_body(90);
    no_attestation["attestation"] = json!("");
    let mut no_expiry = manual_body(90);
    no_expiry.as_object_mut().unwrap().remove("expires_at");
    let mut unknown_control = manual_body(90);
    unknown_control["control_id"] = json!("NOPE-1");
    let mut wrong_framework = manual_body(90);
    wrong_framework["framework"] = json!("OTHER");
    let mut automated = manual_body(90);
    automated["control_id"] = json!("AUTO-1");
    for (label, body) in [
        ("no attestation", no_attestation),
        ("no expiry", no_expiry),
        ("past expiry", manual_body(-1)),
        // Review interval for MAN-1 is 180 days: a year is too far.
        ("expiry beyond review interval", manual_body(365)),
        ("unknown control", unknown_control),
        ("wrong framework", wrong_framework),
        ("automated control", automated),
    ] {
        let (status, resp) = send(
            &app,
            "POST",
            "/v1/evidence/manual",
            Some(&token),
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}: {resp}");
    }

    // A complete submission passes, labelled as a manual pass.
    let (status, created) = send(
        &app,
        "POST",
        "/v1/evidence/manual",
        Some(&token),
        Some(manual_body(90)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(
        created["attestation"],
        "I attest this policy is current and board approved."
    );
    assert!(created["expires_at"].is_string());

    let (status, findings) = send(&app, "GET", "/v1/findings", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    let finding = findings
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["control_id"] == "MAN-1")
        .expect("MAN-1 finding");
    assert_eq!(finding["status"], "pass");
    assert_eq!(finding["details"]["pass_basis"], "manual_attestation");
    assert_eq!(finding["details"]["evidence_kind"], "manual_upload");
    assert!(finding["details"]["expires_at"].is_string());
    assert!(
        finding["reason"]
            .as_str()
            .unwrap()
            .contains("not independently collected"),
        "{}",
        finding["reason"]
    );

    // Reports distinguish the manual pass.
    let (status, export) = send(
        &app,
        "POST",
        "/v1/exports",
        Some(&token),
        Some(json!({"format": "csv"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{export}");
    let download_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/v1/exports/{}/download",
                    export["id"].as_str().unwrap()
                ))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(download_resp.status(), StatusCode::OK);
    let csv = String::from_utf8(
        to_bytes(download_resp.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(csv.contains("pass_basis"), "{csv}");
    assert!(csv.contains("manual_attestation"), "{csv}");
    assert!(csv.contains("I attest this policy is current"), "{csv}");
    let (status, export) = send(
        &app,
        "POST",
        "/v1/exports",
        Some(&token),
        Some(json!({"format": "json"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{export}");
    let download_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/v1/exports/{}/download",
                    export["id"].as_str().unwrap()
                ))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(download_resp.status(), StatusCode::OK);
    let payload: Value = serde_json::from_slice(
        &to_bytes(download_resp.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(payload["manual_passing_controls"], 1);
    assert_eq!(
        payload["manual_evidence_passes"][0]["pass_basis"],
        "manual_attestation"
    );
    assert_eq!(payload["manual_evidence_passes"][0]["control_id"], "MAN-1");

    // Renewing with a near expiry surfaces a next-action warning before
    // the evidence lapses.
    let (status, _) = send(
        &app,
        "POST",
        "/v1/evidence/manual",
        Some(&token),
        Some(manual_body(10)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, overview) = send(&app, "GET", "/v1/overview", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    let actions = overview["next_actions"].as_array().unwrap();
    assert!(
        actions
            .iter()
            .any(|a| a["kind"] == "manual_evidence_expiring" && a["control_id"] == "MAN-1"),
        "{actions:?}"
    );
}

fn manual_row(attestation: &str, expires_at: Option<chrono::DateTime<Utc>>) -> ManualEvidenceRow {
    ManualEvidenceRow {
        id: "m1".to_string(),
        control_id: "MAN-1".to_string(),
        common_control_id: None,
        title: "IR Policy".to_string(),
        document_ref: "doc://1".to_string(),
        file_type: "pdf".to_string(),
        summary: "v1".to_string(),
        attestation: attestation.to_string(),
        content_hash: "abc".to_string(),
        submitted_by: "admin@acme.in".to_string(),
        expires_at,
        storage_key: None,
        original_filename: None,
        mime_type: None,
        size_bytes: None,
        created_at: Utc::now() - Duration::days(10),
    }
}

fn control(engine: RuleEngine, all_of: Vec<RuleClause>) -> ControlDefinition {
    ControlDefinition {
        schema_version: "1.0.0".to_string(),
        control_id: "MAN-1".to_string(),
        framework: "UNIT".to_string(),
        framework_version: "1".to_string(),
        title: "Test".to_string(),
        description: "Test".to_string(),
        category: "governance".to_string(),
        severity: Severity::Medium,
        requires: vec!["unit.policy".to_string()],
        max_evidence_age_hours: 720,
        rule: RuleSpec {
            engine,
            quantifier: "all".to_string(),
            all_of,
            any_of: vec![],
            none_of: vec![],
            check_function: None,
            params: Default::default(),
        },
        manual_evidence: None,
        citations: vec![],
        remediation: "Fix".to_string(),
        owner_role_hint: "admin".to_string(),
    }
}

#[tokio::test]
async fn legacy_or_expired_manual_evidence_is_unknown_never_pass() {
    let scope = TenantScope {
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
    };
    let executor = SubprocessPluginExecutor::default();
    let now = Utc::now();
    let ctrl = control(RuleEngine::Manual, vec![]);
    for (label, row) in [
        (
            "no attestation",
            manual_row("", Some(now + Duration::days(90))),
        ),
        ("no expiry", manual_row("I attest this is current.", None)),
        (
            "expired",
            manual_row("I attest this was current.", Some(now - Duration::days(1))),
        ),
    ] {
        let res = evaluate_control(
            &ctrl,
            &scope,
            &HashMap::new(),
            std::slice::from_ref(&row),
            None,
            &executor,
            now,
        )
        .await;
        assert_eq!(res[0].status, EvaluationStatus::Unknown, "{label}");
    }
    // Complete and unexpired passes, distinctly labelled.
    let row = manual_row("I attest this is current.", Some(now + Duration::days(90)));
    let res = evaluate_control(
        &ctrl,
        &scope,
        &HashMap::new(),
        std::slice::from_ref(&row),
        None,
        &executor,
        now,
    )
    .await;
    assert_eq!(res[0].status, EvaluationStatus::Pass);
    assert_eq!(res[0].details["pass_basis"], json!("manual_attestation"));
}

#[tokio::test]
async fn empty_or_malformed_rules_never_pass() {
    let scope = TenantScope {
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
    };
    let executor = SubprocessPluginExecutor::default();
    let now = Utc::now();
    let evidence = EvidenceRow {
        id: "ev-1".to_string(),
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
        plugin_instance_id: None,
        schema_version: "1.0.0".to_string(),
        source_plugin_id: "unit.platform".to_string(),
        evidence_type: "unit.policy".to_string(),
        resource_id: "res-1".to_string(),
        resource_name: "res-1".to_string(),
        collection_status: "complete".to_string(),
        collection_error: None,
        raw: json!({}),
        normalized: json!({"mfa_enabled": true}),
        content_hash: "hash".to_string(),
        supersedes_id: None,
        collected_at: now,
    };
    let by_type = HashMap::from([("unit.policy".to_string(), vec![evidence])]);
    let clause = |field: &str, op: &str, value: Option<Value>| RuleClause {
        field: field.to_string(),
        op: op.to_string(),
        value,
        description: None,
    };
    for (label, all_of) in [
        ("empty rule", vec![]),
        (
            "unknown operator",
            vec![clause(
                "normalized.mfa_enabled",
                "equals-ish",
                Some(json!(true)),
            )],
        ),
        (
            "missing value",
            vec![clause("normalized.mfa_enabled", "eq", None)],
        ),
        ("empty field", vec![clause("", "eq", Some(json!(true)))]),
        (
            "invalid regex",
            vec![clause("normalized.mfa_enabled", "regex", Some(json!("([")))],
        ),
        (
            "in without list",
            vec![clause("normalized.mfa_enabled", "in", Some(json!(true)))],
        ),
    ] {
        let ctrl = control(RuleEngine::Yaml, all_of);
        let res = evaluate_control(&ctrl, &scope, &by_type, &[], None, &executor, now).await;
        assert_eq!(res[0].status, EvaluationStatus::Unknown, "{label}");
    }
}
