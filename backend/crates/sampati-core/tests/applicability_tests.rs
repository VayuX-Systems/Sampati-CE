use std::path::Path;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use sampati_core::core::applicability::read_pack_scope;
use serde_json::{Value, json};
use tower::ServiceExt;

fn write_pack(plugins_dir: &Path, dir: &str, id: &str, framework: &str, sidecar: Option<&str>) {
    let pack = plugins_dir.join(dir);
    std::fs::create_dir_all(pack.join("controls")).unwrap();
    std::fs::write(
        pack.join("manifest.yaml"),
        format!(
            r#"schema_version: "1.0.0"
id: "{id}"
name: "{framework} Pack"
version: "0.1.0"
plugin_type: "compliance"
sdk_version: ">=0.1.0,<0.2.0"
runtime: "yaml"
entrypoint: "controls"
description: "Declarative pack used to exercise applicability."
framework: "{framework}"
framework_version: "1"
requires_evidence_types:
  - "unit.policy"
"#
        ),
    )
    .unwrap();
    std::fs::write(
        pack.join("controls").join("controls.yaml"),
        format!(
            r#"controls:
- schema_version: 1.0.0
  control_id: {framework}-01
  framework: {framework}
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
"#
        ),
    )
    .unwrap();
    if let Some(body) = sidecar {
        std::fs::write(pack.join("applicability.yaml"), body).unwrap();
    }
}

const SCOPED_SIDECAR: &str = r#"schema_version: applicability-sidecar/1.0.0
pack: unit-scoped
pack_scope:
  basis: law
  jurisdictions:
  - XX
  entity_types:
  - any_organisation
  data_types:
  - personal_data
  size_threshold: none_stated
  triggers:
  - processing_personal_data_in_xx
  exclusions:
  - household_use
controls:
  SCOPED-01:
    applicability_class: universal_within_pack_scope
"#;

#[test]
fn sidecar_is_optional_and_bad_files_are_ignored() {
    let temp = tempfile::tempdir().unwrap();

    let scope = read_pack_scope(temp.path());
    assert!(scope.is_none(), "no sidecar means no scope");

    std::fs::write(temp.path().join("applicability.yaml"), SCOPED_SIDECAR).unwrap();
    let scope = read_pack_scope(temp.path()).unwrap();
    assert_eq!(scope.basis, "law");
    assert_eq!(scope.jurisdictions, vec!["XX"]);
    assert_eq!(scope.data_types, vec!["personal_data"]);
    assert!(scope.sectors.is_empty(), "absent lists default to empty");

    std::fs::write(
        temp.path().join("applicability.yaml"),
        "pack_scope: [not, a, map",
    )
    .unwrap();
    assert!(
        read_pack_scope(temp.path()).is_none(),
        "malformed YAML is ignored"
    );

    std::fs::write(temp.path().join("applicability.yaml"), "pack: unit\n").unwrap();
    let scope = read_pack_scope(temp.path());
    assert!(scope.is_none(), "a sidecar without pack_scope has no scope");
}

#[test]
fn oversized_values_and_lists_are_clipped() {
    let temp = tempfile::tempdir().unwrap();
    let long = "x".repeat(500);
    let many: String = (0..100).map(|i| format!("  - t{i}\n")).collect();
    std::fs::write(
        temp.path().join("applicability.yaml"),
        format!("pack_scope:\n  basis: {long}\n  triggers:\n{many}"),
    )
    .unwrap();
    let scope = read_pack_scope(temp.path()).unwrap();
    assert_eq!(scope.basis.chars().count(), 160);
    assert_eq!(scope.triggers.len(), 40);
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
async fn endpoint_lists_every_pack_with_or_without_scope_and_requires_auth() {
    let temp = tempfile::tempdir().unwrap();
    let plugins_dir = temp.path().join("plugins");
    write_pack(
        &plugins_dir,
        "unit.scoped",
        "unit.scoped",
        "SCOPED",
        Some(SCOPED_SIDECAR),
    );
    write_pack(&plugins_dir, "unit.plain", "unit.plain", "PLAIN", None);

    let mut settings = Settings::for_test(temp.path());
    settings.plugins_dir = plugins_dir;
    let state = AppState::initialize(settings, None).unwrap();
    let app = build_router(state);

    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/applicability/packs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let boot = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "org_name": "Scope Org",
                        "entity_name": "Scope Entity",
                        "industry": "SaaS",
                        "admin_email": "admin@example.com",
                        "admin_name": "Scope Admin",
                        "admin_password": "StrongAdminPassword123!"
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

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/applicability/packs")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_json(resp).await;
    let packs = body["packs"].as_array().unwrap();
    assert_eq!(packs.len(), 2);

    // Ordered by framework name.
    assert_eq!(packs[0]["framework"], "PLAIN");
    assert_eq!(packs[0]["plugin_id"], "unit.plain");
    assert_eq!(packs[0]["control_count"], 1);
    assert!(packs[0]["scope"].is_null());

    assert_eq!(packs[1]["framework"], "SCOPED");
    assert_eq!(packs[1]["scope"]["basis"], "law");
    assert_eq!(packs[1]["scope"]["jurisdictions"], json!(["XX"]));
    assert_eq!(packs[1]["scope"]["exclusions"], json!(["household_use"]));
}
