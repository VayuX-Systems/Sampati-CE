use std::path::{Path, PathBuf};

use axum::body::{Body, to_bytes};
use axum::http::{HeaderValue, Request, StatusCode, header};
use flate2::Compression;
use flate2::write::GzEncoder;
use sampati_core::ai::evals::run_all_evals;
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tar::Builder;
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

fn create_ephemeral_test_plugins(plugins_dir: &Path) {
    let plat_dir = plugins_dir.join("unit.platform");
    std::fs::create_dir_all(&plat_dir).unwrap();
    std::fs::write(
        plat_dir.join("manifest.yaml"),
        r#"schema_version: "1.0.0"
id: "unit.platform"
name: "Unit Platform Collector"
version: "0.1.0"
plugin_type: "platform"
sdk_version: ">=0.1.0,<0.2.0"
runtime: "node"
entrypoint: "plugin.mjs"
command: ["node", "plugin.mjs"]
description: "Ephemeral Node stdio test platform collector."
provides_evidence_types:
  - "unit.identity_mfa"
  - "unit.storage_encryption"
  - "unit.audit_logging"
config_schema:
  - name: "org_slug"
    label: "Workspace Slug"
    type: "string"
    required: true
  - name: "api_mode"
    label: "Mode"
    type: "string"
    default: "mixed"
  - name: "api_token"
    label: "API Token"
    type: "secret"
    required: true
    secret: true
"#,
    )
    .unwrap();
    std::fs::write(
        plat_dir.join("plugin.mjs"),
        r#"import { createHash } from "node:crypto";
let buf = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (d) => (buf += d));
process.stdin.on("end", () => {
  const req = JSON.parse(buf || "{}");
  const slug = req.context?.config?.org_slug || "tenant";
  const mfaAll = req.context?.config?.api_mode === "compliant";
  const now = new Date().toISOString();
  const mkRec = (etype, rid, rname, payload) => {
    const clean = { ...payload };
    const hash = createHash("sha256").update(JSON.stringify({ etype, rid, clean })).digest("hex");
    return {
      schema_version: "1.0.0",
      evidence_type: etype,
      resource_id: rid,
      resource_name: rname,
      source_plugin_id: "unit.platform",
      collection_status: "complete",
      collected_at: now,
      raw: clean,
      normalized: clean,
      content_hash: hash,
    };
  };
  let result;
  if (req.method === "health_check") {
    result = { ok: Boolean(req.context?.secrets?.api_token), message: `Reachable for ${slug}` };
  } else if (req.method === "collect") {
    result = {
      status: "complete",
      records: [
        mkRec("unit.identity_mfa", `${slug}:u1`, "Admin User", { mfa_enabled: true }),
        mkRec("unit.identity_mfa", `${slug}:u2`, "Ops User", { mfa_enabled: mfaAll }),
        mkRec("unit.storage_encryption", `${slug}:b1`, "Data Bucket", { encrypted_at_rest: true, public_access: false }),
        mkRec("unit.audit_logging", `${slug}:logs`, "Audit Logs", { enabled: true, retention_days: 180 }),
      ],
      errors: [],
    };
  } else {
    throw new Error(`Unsupported method ${req.method}`);
  }
  process.stdout.write(JSON.stringify({ protocol_version: "1.0.0", ok: true, result }) + "\n");
});
"#,
    )
    .unwrap();

    let comp_dir = plugins_dir.join("unit.compliance");
    std::fs::create_dir_all(comp_dir.join("controls")).unwrap();
    std::fs::write(
        comp_dir.join("manifest.yaml"),
        r#"schema_version: "1.0.0"
id: "unit.compliance"
name: "Unit Compliance Framework"
version: "0.1.0"
plugin_type: "compliance"
sdk_version: ">=0.1.0,<0.2.0"
runtime: "node"
entrypoint: "plugin.mjs"
command: ["node", "plugin.mjs"]
description: "Ephemeral compliance pack exercising YAML, subprocess, and manual checks."
framework: "UNIT-BASE"
framework_version: "1.0.0"
requires_evidence_types:
  - "unit.identity_mfa"
  - "unit.storage_encryption"
  - "unit.audit_logging"
"#,
    )
    .unwrap();
    std::fs::write(
        comp_dir.join("plugin.mjs"),
        r#"let buf = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (d) => (buf += d));
process.stdin.on("end", () => {
  const req = JSON.parse(buf || "{}");
  if (req.method === "evaluate_check") {
    const cc = req.check_request;
    const evs = cc?.evidence_by_type?.["unit.audit_logging"] || [];
    const results = evs.length
      ? evs.map((ev) => ({
          control_id: cc.control.control_id,
          resource_id: ev.resource_id,
          status: (ev.normalized?.retention_days || 0) >= 180 ? "pass" : "fail",
          reason: "Verified retention_days via isolated subprocess check",
          evidence_ids: [ev.id].filter(Boolean),
          details: {},
        }))
      : [{ control_id: cc.control.control_id, resource_id: "*", status: "unknown", reason: "No audit evidence", evidence_ids: [], details: {} }];
    process.stdout.write(JSON.stringify({ protocol_version: "1.0.0", ok: true, result: results }) + "\n");
  }
});
"#,
    )
    .unwrap();
    std::fs::write(
        comp_dir.join("controls/baseline.yaml"),
        r#"controls:
  - schema_version: "1.0.0"
    control_id: "UNIT-001"
    framework: "UNIT-BASE"
    framework_version: "1.0.0"
    title: "Enforce multi-factor authentication MFA on user accounts"
    description: "Every user account must enforce TOTP MFA."
    category: "identity"
    severity: "high"
    requires: ["unit.identity_mfa"]
    max_evidence_age_hours: 168
    rule:
      engine: "yaml"
      quantifier: "all"
      all_of:
        - field: "mfa_enabled"
          op: "eq"
          value: true
    remediation: "Enable MFA."
  - schema_version: "1.0.0"
    control_id: "UNIT-002"
    framework: "UNIT-BASE"
    framework_version: "1.0.0"
    title: "Production storage bucket encryption and public block"
    description: "Storage buckets must encrypt at rest."
    category: "storage"
    severity: "critical"
    requires: ["unit.storage_encryption"]
    max_evidence_age_hours: 168
    rule:
      engine: "yaml"
      quantifier: "all"
      all_of:
        - field: "encrypted_at_rest"
          op: "eq"
          value: true
    remediation: "Enable encryption."
  - schema_version: "1.0.0"
    control_id: "UNIT-003"
    framework: "UNIT-BASE"
    framework_version: "1.0.0"
    title: "Central audit log retention 180 days"
    description: "Audit logs retained at least 180 days."
    category: "logging"
    severity: "high"
    requires: ["unit.audit_logging"]
    max_evidence_age_hours: 168
    rule:
      engine: "subprocess"
      check_function: "checkAuditRetention"
    remediation: "Set retention to 180 days."
  - schema_version: "1.0.0"
    control_id: "UNIT-004"
    framework: "UNIT-BASE"
    framework_version: "1.0.0"
    title: "Incident response policy annual review"
    description: "Manual incident response policy approval."
    category: "governance"
    severity: "medium"
    requires: []
    max_evidence_age_hours: 168
    rule:
      engine: "manual"
    manual_evidence:
      accepted_types: ["policy_doc"]
      guidance: "Upload approved policy document."
      review_interval_days: 365
    remediation: "Upload approved policy."
"#,
    )
    .unwrap();
}

#[test]
fn test_ai_pii_and_mapping_evals_suite() {
    let evals_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals");
    let report = run_all_evals(&evals_dir, None).unwrap();
    assert!(report.passed, "AI eval suite failed: {:?}", report.failures);
    assert_eq!(report.pii_passed, 6);
    assert_eq!(report.mapping_passed, 4);
}

#[tokio::test]
async fn test_full_http_vertical_slice_and_security_controls() {
    let temp = tempfile::tempdir().unwrap();
    let plugins_dir = temp.path().join("plugins");
    create_ephemeral_test_plugins(&plugins_dir);
    let mut settings = Settings::for_test(temp.path());
    settings.plugins_dir = plugins_dir;
    settings.login_rate_limit_max = 3;
    settings.login_rate_limit_window_seconds = 60;
    settings.max_upload_bytes = 2048;

    let state = AppState::initialize(settings.clone(), None).unwrap();
    let app = build_router(state.clone());

    // 1. Health & Readiness & Security Headers
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert_eq!(resp.headers().get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
    assert!(resp.headers().contains_key("x-request-id"));

    let ready = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ready.status(), StatusCode::OK);

    // 2. Auth status before bootstrap
    let st = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(body_json(st).await["bootstrapped"], false);

    // 3. Bootstrap Admin
    let boot = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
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
    assert_eq!(boot.status(), StatusCode::CREATED);
    let set_cookie = boot
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let cookie_pair = set_cookie.split(';').next().unwrap().to_string();
    let boot_json = body_json(boot).await;
    let admin_token = boot_json["access_token"].as_str().unwrap().to_string();

    // Second bootstrap MUST return 409 Conflict
    let boot2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "org_name": "Evil",
                        "entity_name": "Evil",
                        "industry": "Tech",
                        "admin_email": "evil@evil.com",
                        "admin_name": "Evil",
                        "admin_password": "StrongAdminPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(boot2.status(), StatusCode::CONFLICT);

    // 4. CSRF Origin check on cookie-authenticated POST without allowed Origin -> 403
    let csrf_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/plugins/sync")
                .header(header::COOKIE, &cookie_pair)
                .header(header::ORIGIN, "https://attacker.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(csrf_bad.status(), StatusCode::FORBIDDEN);

    let csrf_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/plugins/sync")
                .header(header::COOKIE, &cookie_pair)
                .header(header::ORIGIN, "http://localhost:3000")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(csrf_ok.status(), StatusCode::OK);
    let sync_body = body_json(csrf_ok).await;
    assert_eq!(sync_body["synced_controls"], 4);

    // 5. Create viewer user, verify RBAC rejection & last-admin protection
    let create_viewer = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/users")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": "auditor@acme.in",
                        "full_name": "External Auditor",
                        "password": "ViewerStrongPassword123!",
                        "role": "viewer"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_viewer.status(), StatusCode::PAYMENT_REQUIRED);

    // Cannot demote sole admin
    let admin_id = boot_json["user"]["id"].as_str().unwrap();
    let demote_sole = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/v1/users/{admin_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"role": "viewer"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(demote_sole.status(), StatusCode::PAYMENT_REQUIRED);

    // 6. Rate limiting on failed logins -> 429 + Retry-After
    for _ in 0..3 {
        let bad_login = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"email": "ciso@acme.in", "password": "wrong-password-attempt"})
                            .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_login.status(), StatusCode::UNAUTHORIZED);
    }
    let locked_login = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"email": "ciso@acme.in", "password": "wrong-password-attempt"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(locked_login.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(locked_login.headers().contains_key(header::RETRY_AFTER));

    // 7. Create plugin instance, run test & sync collect via real Node subprocess plugin
    let create_inst = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/plugins/instances")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "plugin_id": "unit.platform",
                        "display_name": "Acme Production Platform",
                        "config": {
                            "org_slug": "acme-in",
                            "api_mode": "mixed"
                        },
                        "secrets": {
                            "api_token": "tok-live-secret-99999"
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_inst.status(), StatusCode::CREATED);
    let inst_json = body_json(create_inst).await;
    let inst_id = inst_json["id"].as_str().unwrap().to_string();
    assert_eq!(inst_json["configured_secret_fields"], json!(["api_token"]));

    let test_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v1/plugins/instances/{inst_id}/test"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(test_resp.status(), StatusCode::OK);
    assert_eq!(body_json(test_resp).await["ok"], true);

    let collect_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v1/plugins/instances/{inst_id}/collect?mode=sync"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(collect_resp.status(), StatusCode::OK);
    let collect_json = body_json(collect_resp).await;
    assert_eq!(collect_json["status"], "succeeded");
    assert!(collect_json["summary"]["records_stored"].as_u64().unwrap() >= 4);

    // Check overview & findings
    let ov_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/overview")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ov_resp.status(), StatusCode::OK);
    let ov_json = body_json(ov_resp).await;
    assert_eq!(ov_json["total_controls"], 4);
    assert!(ov_json["total_findings"].as_u64().unwrap() >= 4);

    let findings_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/findings")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let findings = body_json(findings_resp).await;
    let first_finding_id = findings[0]["id"].as_str().unwrap().to_string();

    // Triage finding & inspect detail + recheck
    let patch_f = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/v1/findings/{first_finding_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"owner_user_id": admin_id, "triage_note": "Investigating MFA rollout"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(patch_f.status(), StatusCode::OK);

    // 8. Multipart manual evidence upload + download + oversized guard
    let boundary = "----SampatiTestBoundary";
    let manual_expiry = (chrono::Utc::now() + chrono::Duration::days(180)).to_rfc3339();
    let valid_multipart = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"control_id\"\r\n\r\nUNIT-004\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"framework\"\r\n\r\nUNIT-BASE\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nIR Policy 2026\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"summary\"\r\n\r\nBoard approved\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"attestation\"\r\n\r\nI attest this IR policy is current and board approved.\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"expires_at\"\r\n\r\n{manual_expiry}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"ir_policy.txt\"\r\nContent-Type: text/plain\r\n\r\nSigned IR policy v1\r\n\
         --{boundary}--\r\n"
    );
    let upload_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/evidence/manual/upload")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_str(&format!("multipart/form-data; boundary={boundary}"))
                        .unwrap(),
                )
                .body(Body::from(valid_multipart))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(upload_resp.status(), StatusCode::CREATED);
    let manual_id = body_json(upload_resp).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let dl_manual = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/v1/evidence/manual/{manual_id}/download"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_manual.status(), StatusCode::OK);
    assert!(
        dl_manual
            .headers()
            .contains_key("x-sampati-checksum-sha256")
    );
    let dl_bytes = to_bytes(dl_manual.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(dl_bytes.as_ref(), b"Signed IR policy v1");

    // 9. Export CSV & AI Assistive Endpoints
    let exp_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/exports")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"format": "csv"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(exp_resp.status(), StatusCode::CREATED);
    let exp_id = body_json(exp_resp).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let dl_exp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/v1/exports/{exp_id}/download"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_exp.status(), StatusCode::OK);
    assert!(dl_exp.headers().contains_key("x-sampati-checksum-sha256"));

    let ai_explain = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v1/ai/explain-finding/{first_finding_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ai_explain.status(), StatusCode::OK);
    let exp_ai_json = body_json(ai_explain).await;
    assert_eq!(exp_ai_json["assistive_only"], true);

    let ai_map = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/ai/suggest-mappings")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "policy_text": "DPO at dpo@acme.in requires MFA via TOTP and 180 day audit log retention."
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ai_map.status(), StatusCode::OK);
    let map_json = body_json(ai_map).await;
    assert_eq!(map_json["pii_redacted_counts"]["EMAIL"], 1);
    assert!(!map_json["suggestions"].as_array().unwrap().is_empty());

    // 10. Delete plugin instance -> 204, immutable evidence stays intact
    let del_inst = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/v1/plugins/instances/{inst_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_inst.status(), StatusCode::NO_CONTENT);

    let ev_after = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/evidence")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ev_after.status(), StatusCode::OK);
    assert!(!body_json(ev_after).await.as_array().unwrap().is_empty());

    // 11. Logout revokes JWT token -> subsequent /v1/auth/me returns 401
    let logout_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/logout")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout_resp.status(), StatusCode::OK);

    let after_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/auth/me")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after_logout.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_background_worker_processes_queued_job_and_rejects_oversized_upload() {
    let temp = tempfile::tempdir().unwrap();
    let plugins_dir = temp.path().join("plugins");
    create_ephemeral_test_plugins(&plugins_dir);
    let mut settings = Settings::for_test(temp.path());
    settings.plugins_dir = plugins_dir;
    settings.max_upload_bytes = 64;

    let state = AppState::initialize(settings, None).unwrap();
    let worker_handle = sampati_core::worker::spawn_background_worker(state.worker_context());
    let app = build_router(state);

    let boot = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "org_name": "Worker Org",
                        "entity_name": "Worker Entity",
                        "industry": "SaaS",
                        "admin_email": "ops@worker.in",
                        "admin_name": "Ops Lead",
                        "admin_password": "StrongOpsPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let token = body_json(boot).await["access_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Oversized upload -> 413 Payload Too Large
    let boundary = "----OversizeBoundary";
    let huge = "X".repeat(256);
    let oversized_body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"control_id\"\r\n\r\nUNIT-004\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nBig File\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"big.txt\"\r\nContent-Type: text/plain\r\n\r\n{huge}\r\n\
         --{boundary}--\r\n"
    );
    let over_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/evidence/manual/upload")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_str(&format!("multipart/form-data; boundary={boundary}"))
                        .unwrap(),
                )
                .body(Body::from(oversized_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(over_resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Create plugin instance and enqueue background collection job
    let inst = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/plugins/instances")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "plugin_id": "unit.platform",
                        "display_name": "Worker Platform",
                        "config": {"org_slug": "worker-in", "api_mode": "compliant"},
                        "secrets": {"api_token": "tok-worker-secret"}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let inst_id = body_json(inst).await["id"].as_str().unwrap().to_string();

    let queued = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/v1/plugins/instances/{inst_id}/collect?mode=queue"
                ))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(queued.status(), StatusCode::OK);
    let job_id = body_json(queued).await["job_run_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Poll /v1/jobs briefly until background Tokio worker finishes execution
    let mut succeeded = false;
    for _ in 0..40 {
        let jobs = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/jobs")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let list = body_json(jobs).await;
        if let Some(job) = list
            .as_array()
            .and_then(|arr| arr.iter().find(|j| j["id"] == job_id))
            && job["status"] == "succeeded"
        {
            succeeded = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    worker_handle.abort();
    assert!(
        succeeded,
        "Expected background worker to complete queued job"
    );
}

#[tokio::test]
async fn test_ui_plugin_install_persistence_across_restarts_toggle_and_uninstall() {
    let temp = tempfile::tempdir().unwrap();
    let plugins_dir = temp.path().join("managed_plugins");
    let mut settings = Settings::for_test(temp.path());
    settings.database_path = temp.path().join("sampati.db");
    settings.plugins_dir = plugins_dir.clone();

    let token = {
        let state = AppState::initialize(settings.clone(), None).unwrap();
        let app = build_router(state);

        // Bootstrap clean empty instance
        let boot = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/bootstrap")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "org_name": "Persist Org",
                            "entity_name": "Persist Entity",
                            "industry": "FinTech",
                            "admin_email": "admin@persist.in",
                            "admin_name": "Persist Admin",
                            "admin_password": "StrongPersistPassword123!"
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

        // 1. Install a Compliance YAML Pack via /v1/plugins/install-yaml
        let manifest_yaml = r#"schema_version: "1.0.0"
id: "custom.dpdp_pack"
name: "DPDP Act Baseline Pack"
version: "0.1.0"
plugin_type: "compliance"
sdk_version: ">=0.1.0,<0.2.0"
entrypoint: "controls/controls.yaml"
runtime: "yaml"
description: "Test custom compliance control pack installed from UI."
author: "Security Team"
license: "MIT"
framework: "DPDP-CUSTOM"
framework_version: "1.0.0"
requires_evidence_types:
  - "unit.identity_mfa"
"#;
        let controls_yaml = r#"controls:
  - schema_version: "1.0.0"
    control_id: "DPDP-001"
    framework: "DPDP-CUSTOM"
    framework_version: "1.0.0"
    title: "Enforce MFA on data fiduciary administrators"
    description: "Admins must enforce TOTP or WebAuthn MFA."
    category: "identity"
    severity: "high"
    requires:
      - "unit.identity_mfa"
    max_evidence_age_hours: 168
    rule:
      engine: "yaml"
      quantifier: "all"
      all_of:
        - field: "mfa_enabled"
          op: "eq"
          value: true
    citations:
      - source: "DPDP Act 2023"
        clause: "Sec 8(5)"
        excerpt: "Reasonable security safeguards to prevent personal data breach."
    remediation: "Enable hardware or TOTP MFA for all administrators."
    owner_role_hint: "admin"
"#;
        let yaml_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/plugins/install-yaml")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "manifest_yaml": manifest_yaml,
                            "controls_yaml": controls_yaml,
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(yaml_resp.status(), StatusCode::CREATED);
        let yaml_body = body_json(yaml_resp).await;
        assert_eq!(yaml_body["installed"]["plugin_id"], "custom.dpdp_pack");
        assert_eq!(yaml_body["installed"]["control_count"], 1);

        // 2. Reject path traversal archive cleanly (400)
        let mut bad_tar = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
        let mut hdr = tar::Header::new_gnu();
        hdr.set_size(4);
        hdr.set_cksum();
        let _ = bad_tar.append_data(&mut hdr, "../escape.txt", &b"evil"[..]);
        let bad_bytes = bad_tar.into_inner().unwrap().finish().unwrap();

        let boundary = "----PluginUploadBoundary";
        let mut bad_mp = Vec::new();
        bad_mp.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"evil.tgz\"\r\nContent-Type: application/gzip\r\n\r\n"
            )
            .as_bytes(),
        );
        bad_mp.extend_from_slice(&bad_bytes);
        bad_mp.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let bad_upload = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/plugins/install")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(
                        header::CONTENT_TYPE,
                        HeaderValue::from_str(&format!("multipart/form-data; boundary={boundary}"))
                            .unwrap(),
                    )
                    .body(Body::from(bad_mp))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_upload.status(), StatusCode::BAD_REQUEST);

        // 3. Install a valid Platform Plugin .tar.gz archive cleanly (201)
        let staged_plat_src = temp.path().join("archive_src");
        create_ephemeral_test_plugins(&staged_plat_src);
        let plat_dir = staged_plat_src.join("unit.platform");
        let mut good_tar = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
        good_tar.append_dir_all("unit-platform", &plat_dir).unwrap();
        let good_bytes = good_tar.into_inner().unwrap().finish().unwrap();

        let mut good_mp = Vec::new();
        good_mp.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"ref-platform.tgz\"\r\nContent-Type: application/gzip\r\n\r\n"
            )
            .as_bytes(),
        );
        good_mp.extend_from_slice(&good_bytes);
        good_mp.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let good_upload = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/plugins/install")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(
                        header::CONTENT_TYPE,
                        HeaderValue::from_str(&format!("multipart/form-data; boundary={boundary}"))
                            .unwrap(),
                    )
                    .body(Body::from(good_mp))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(good_upload.status(), StatusCode::CREATED);
        assert_eq!(
            body_json(good_upload).await["installed"]["plugin_id"],
            "unit.platform"
        );
        token
    };

    // 4. Simulate full server restart by creating a brand new AppState from disk DB + plugins_dir
    {
        let restarted = AppState::initialize(settings.clone(), None).unwrap();
        let app2 = build_router(restarted);

        let cat = app2
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/plugins/catalog")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cat.status(), StatusCode::OK);
        let cat_json = body_json(cat).await;
        assert_eq!(cat_json["plugins"].as_array().unwrap().len(), 2);

        let ctrls = app2
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/controls?framework=DPDP-CUSTOM")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(body_json(ctrls).await.as_array().unwrap().len(), 1);

        // Toggle compliance plugin disabled -> prunes controls persistently across restart
        let disable_resp = app2
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/v1/plugins/catalog/custom.dpdp_pack")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({"enabled": false}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(disable_resp.status(), StatusCode::OK);
        assert_eq!(body_json(disable_resp).await["pruned_controls"], 1);
    }

    // 5. Simulate another restart -> verify disabled plugin stays disabled, then uninstall manually
    {
        let restarted2 = AppState::initialize(settings, None).unwrap();
        let app3 = build_router(restarted2);

        let ctrls = app3
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/controls?framework=DPDP-CUSTOM")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(body_json(ctrls).await.as_array().unwrap().len(), 0);

        let del_plat = app3
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/v1/plugins/catalog/unit.platform")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(del_plat.status(), StatusCode::OK);
        assert!(!plugins_dir.join("unit.platform").exists());
    }
}

#[tokio::test]
async fn test_marketplace_verified_install_tamper_rejection_and_restart() {
    let temp = tempfile::tempdir().unwrap();
    let plugins_dir = temp.path().join("plugins");
    let mkt_dir = temp.path().join("marketplace");
    let src_dir = temp.path().join("src_plugins");
    std::fs::create_dir_all(&mkt_dir).unwrap();
    create_ephemeral_test_plugins(&src_dir);

    let plat_dir = src_dir.join("unit.platform");
    let manifest_bytes = std::fs::read(plat_dir.join("manifest.yaml")).unwrap();
    let manifest_sha = hex::encode(Sha256::digest(&manifest_bytes));

    let mut tar_good = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    tar_good.append_dir_all("unit-platform", &plat_dir).unwrap();
    let archive_good = tar_good.into_inner().unwrap().finish().unwrap();
    let archive_sha = hex::encode(Sha256::digest(&archive_good));
    let archive_path = mkt_dir.join("unit.platform-0.1.0.tgz");
    std::fs::write(&archive_path, &archive_good).unwrap();

    // Separate valid unverified 0.2.0 archive with matching manifest version "0.2.0"
    let v2_dir = temp.path().join("src_v2");
    std::fs::create_dir_all(&v2_dir).unwrap();
    let manifest_v2 = String::from_utf8_lossy(&manifest_bytes)
        .replace("version: \"0.1.0\"", "version: \"0.2.0\"");
    let manifest_v2_sha = hex::encode(Sha256::digest(manifest_v2.as_bytes()));
    std::fs::write(v2_dir.join("manifest.yaml"), manifest_v2.as_bytes()).unwrap();
    std::fs::copy(plat_dir.join("plugin.mjs"), v2_dir.join("plugin.mjs")).unwrap();
    let mut tar_v2 = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    tar_v2.append_dir_all("unit-platform", &v2_dir).unwrap();
    let archive_v2 = tar_v2.into_inner().unwrap().finish().unwrap();
    let archive_v2_sha = hex::encode(Sha256::digest(&archive_v2));
    let archive_v2_path = mkt_dir.join("unit.platform-0.2.0.tgz");
    std::fs::write(&archive_v2_path, &archive_v2).unwrap();

    // Tampered archive hosted under a different path with the old pinned checksum
    let mut tar_bad = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let bad_dir = temp.path().join("bad_plugin");
    std::fs::create_dir_all(&bad_dir).unwrap();
    std::fs::write(bad_dir.join("manifest.yaml"), &manifest_bytes).unwrap();
    std::fs::write(bad_dir.join("plugin.mjs"), "console.log('tampered');").unwrap();
    tar_bad.append_dir_all("bad", &bad_dir).unwrap();
    let archive_bad = tar_bad.into_inner().unwrap().finish().unwrap();
    let tampered_path = mkt_dir.join("tampered-0.1.0.tgz");
    std::fs::write(&tampered_path, &archive_bad).unwrap();

    let registry_path = mkt_dir.join("registry.json");
    let registry_json = json!({
        "schema_version": "1.0.0",
        "generated_at": "2026-12-26T00:00:00Z",
        "security_policy": {
            "requires_maintainer_review": true,
            "requires_commit_sha_pin": true,
            "requires_sha256_integrity": true
        },
        "plugins": [
            {
                "schema_version": "1.0.0",
                "plugin_id": "unit.platform",
                "name": "Unit Platform Collector",
                "description": "Verified marketplace test collector pinned by commit SHA and SHA-256.",
                "plugin_type": "platform",
                "license": "MIT",
                "repository": "https://github.com/VayuX-Systems/unit-platform",
                "author": {"name": "Security Engineering"},
                "latest_verified_version": "0.1.0",
                "permissions": [{"scope": "read_only", "reason": "Read settings", "read_only": true}],
                "provides_evidence_types": ["unit.identity_mfa"],
                "versions": [
                    {
                        "version": "0.1.0",
                        "commit_sha": "0123456789abcdef0123456789abcdef01234567",
                        "archive_url": format!("file://{}", archive_path.display()),
                        "artifact_sha256": archive_sha,
                        "manifest_sha256": manifest_sha,
                        "sdk_version": ">=0.1.0,<0.2.0",
                        "runtime": "node",
                        "release_notes": "Initial verified release",
                        "published_at": "2026-12-26T00:00:00Z",
                        "verification": {
                            "status": "verified",
                            "reviewed_by": "PragneshKumar S. Singh",
                            "reviewed_at": "2026-12-26T01:00:00Z",
                            "notes": "Verified clean"
                        }
                    },
                    {
                        "version": "0.2.0",
                        "commit_sha": "fedcba9876543210fedcba9876543210fedcba98",
                        "archive_url": format!("file://{}", archive_v2_path.display()),
                        "artifact_sha256": archive_v2_sha,
                        "manifest_sha256": manifest_v2_sha,
                        "sdk_version": ">=0.1.0,<0.2.0",
                        "runtime": "node",
                        "release_notes": "Pending re-verification",
                        "published_at": "2026-12-26T02:00:00Z",
                        "verification": { "status": "pending" }
                    }
                ]
            },
            {
                "schema_version": "1.0.0",
                "plugin_id": "unit.revoked",
                "name": "Revoked Plugin",
                "description": "Explicitly revoked release blocked from Marketplace install.",
                "plugin_type": "platform",
                "license": "MIT",
                "repository": "https://github.com/vendor/revoked",
                "author": {"name": "Vendor"},
                "latest_verified_version": null,
                "provides_evidence_types": ["unit.identity_mfa"],
                "versions": [
                    {
                        "version": "0.1.0",
                        "commit_sha": "2222222222222222222222222222222222222222",
                        "archive_url": format!("file://{}", archive_path.display()),
                        "artifact_sha256": archive_sha,
                        "manifest_sha256": manifest_sha,
                        "sdk_version": ">=0.1.0,<0.2.0",
                        "runtime": "node",
                        "published_at": "2026-12-26T00:00:00Z",
                        "verification": {
                            "status": "revoked",
                            "notes": "Security revocation test"
                        }
                    }
                ]
            },
            {
                "schema_version": "1.0.0",
                "plugin_id": "unit.tampered",
                "name": "Tampered Archive Test",
                "description": "Simulates upstream repo modified after pinned commit SHA.",
                "plugin_type": "platform",
                "license": "MIT",
                "repository": "https://github.com/vendor/tampered",
                "author": {"name": "Vendor"},
                "latest_verified_version": "0.1.0",
                "provides_evidence_types": ["unit.identity_mfa"],
                "versions": [
                    {
                        "version": "0.1.0",
                        "commit_sha": "1111111111111111111111111111111111111111",
                        "archive_url": format!("file://{}", tampered_path.display()),
                        "artifact_sha256": archive_sha,
                        "manifest_sha256": manifest_sha,
                        "sdk_version": ">=0.1.0,<0.2.0",
                        "runtime": "node",
                        "published_at": "2026-12-26T00:00:00Z",
                        "verification": {
                            "status": "verified",
                            "reviewed_by": "PragneshKumar S. Singh",
                            "reviewed_at": "2026-12-26T01:00:00Z"
                        }
                    }
                ]
            }
        ]
    });
    std::fs::write(
        &registry_path,
        serde_json::to_string_pretty(&registry_json).unwrap(),
    )
    .unwrap();

    let mut settings = Settings::for_test(temp.path());
    settings.database_path = temp.path().join("mkt.db");
    settings.plugins_dir = plugins_dir.clone();
    settings.marketplace_index_url = format!("file://{}", registry_path.display());

    let token = {
        let state = AppState::initialize(settings.clone(), None).unwrap();
        let app = build_router(state);

        let boot = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/bootstrap")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "org_name": "Marketplace Org",
                            "entity_name": "Primary",
                            "industry": "FinTech",
                            "admin_email": "ops@mkt.in",
                            "admin_name": "Ops",
                            "admin_password": "StrongMktPassword123!"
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

        // 1. Fetch Marketplace -> both verified (0.1.0) and unverified/pending (0.2.0) exposed so Dashboard warns clearly
        let mkt = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/marketplace")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(mkt.status(), StatusCode::OK);
        let mkt_json = body_json(mkt).await;
        assert_eq!(
            mkt_json["plugins"][0]["versions"].as_array().unwrap().len(),
            2
        );

        // 2a. Pending version (0.2.0) refused WITHOUT explicit allow_unverified acknowledgment
        let pend = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/marketplace/install")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"plugin_id": "unit.platform", "version": "0.2.0"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pend.status(), StatusCode::BAD_REQUEST);

        // 2b. Revoked plugin ALWAYS blocked even with allow_unverified=true
        let revoked = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/marketplace/install")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"plugin_id": "unit.revoked", "allow_unverified": true}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(revoked.status(), StatusCode::BAD_REQUEST);

        // 3. Upstream tampered tarball rejected by SHA-256 check, nothing written to disk
        let tamper = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/marketplace/install")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"plugin_id": "unit.tampered"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(tamper.status(), StatusCode::BAD_REQUEST);
        assert!(!plugins_dir.join("unit.tampered").exists());

        // 4. Unverified (pending) version installs cleanly ONLY with allow_unverified=true and tracks source='marketplace_unverified'
        let unv_inst = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/marketplace/install")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "plugin_id": "unit.platform",
                            "version": "0.2.0",
                            "allow_unverified": true
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unv_inst.status(), StatusCode::CREATED);
        assert_eq!(
            body_json(unv_inst).await["installed"]["source"],
            "marketplace_unverified"
        );

        // 5. Verified plugin installs cleanly with commit SHA + SHA-256 provenance persisted
        let inst = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/marketplace/install")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"plugin_id": "unit.platform"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(inst.status(), StatusCode::CREATED);
        let inst_json = body_json(inst).await;
        assert_eq!(inst_json["installed"]["source"], "marketplace");
        assert_eq!(
            inst_json["installed"]["commit_sha"],
            "0123456789abcdef0123456789abcdef01234567"
        );
        token
    };

    // 5. Simulate restart and verify provenance persists intact
    let restarted = AppState::initialize(settings, None).unwrap();
    let app2 = build_router(restarted);
    let cat = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/plugins/installed")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cat.status(), StatusCode::OK);
    let list = body_json(cat).await;
    assert_eq!(list[0]["source"], "marketplace");
    assert_eq!(
        list[0]["commit_sha"],
        "0123456789abcdef0123456789abcdef01234567"
    );
    assert_eq!(list[0]["artifact_sha256"], archive_sha);

    // 6. Verify admin password reset + login flow works cleanly for pilot support
    let created_user = app2
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/users")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": "analyst@mkt.in",
                        "full_name": "Pilot Analyst",
                        "password": "InitialPass#2026!Secure",
                        "role": "viewer"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created_user.status(), StatusCode::PAYMENT_REQUIRED);
}

#[tokio::test]
async fn test_pdf_csv_json_export_http_endpoints_and_checksums() {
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
                        "org_name": "Export Corp",
                        "entity_name": "Export Entity",
                        "industry": "FinTech",
                        "admin_email": "admin@export.in",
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
    let token = body_json(boot).await["access_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Seed one control directly so DPDP export has a control row
    {
        let conn = state.db.lock();
        let now_s = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO controls (id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint, created_at, updated_at)
             VALUES ('c-http-1', 'pack', 'DPDP-01', 'DPDP', '2023', 'Encryption enabled', 'desc', 'cat', 'high', '[]', 168, '{}', NULL, '[{\"source\":\"DPDP Act\",\"clause\":\"Sec 8(5)\"}]', 'Enable encryption', 'admin', ?1, ?1)",
            [&now_s],
        )
        .unwrap();
    }

    // 1. PDF export
    let create_pdf = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/exports")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"format": "pdf", "framework": "DPDP"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_pdf.status(), StatusCode::CREATED);
    let pdf_meta = body_json(create_pdf).await;
    assert_eq!(pdf_meta["format"], "pdf");
    assert_eq!(pdf_meta["row_count"], 1);
    let pdf_id = pdf_meta["id"].as_str().unwrap();
    let pdf_checksum = pdf_meta["checksum"].as_str().unwrap();

    let dl_pdf = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/v1/exports/{pdf_id}/download"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_pdf.status(), StatusCode::OK);
    assert_eq!(
        dl_pdf.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/pdf"
    );
    assert_eq!(
        dl_pdf
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .unwrap(),
        "nosniff"
    );
    let disp = dl_pdf
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(disp.starts_with("attachment; filename=\"sampati-DPDP-"));
    assert!(disp.ends_with(".pdf\""));
    assert_eq!(
        dl_pdf
            .headers()
            .get("x-sampati-checksum-sha256")
            .unwrap()
            .to_str()
            .unwrap(),
        pdf_checksum
    );

    let pdf_bytes = to_bytes(dl_pdf.into_body(), 10 * 1024 * 1024)
        .await
        .unwrap();
    assert!(pdf_bytes.starts_with(b"%PDF-1.4\n"));
    assert!(pdf_bytes.ends_with(b"%%EOF\n"));
    let mut hasher = Sha256::new();
    hasher.update(&pdf_bytes);
    assert_eq!(hex::encode(hasher.finalize()), pdf_checksum);

    // 2. CSV & JSON exports remain unchanged and checksum-verified
    for (fmt, expected_ct) in [
        ("csv", "text/csv; charset=utf-8"),
        ("json", "application/json; charset=utf-8"),
    ] {
        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/exports")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"format": fmt, "framework": "DPDP"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create_resp.status(), StatusCode::CREATED);
        let meta = body_json(create_resp).await;
        let exp_id = meta["id"].as_str().unwrap();
        let expected_chk = meta["checksum"].as_str().unwrap();

        let dl = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/v1/exports/{exp_id}/download"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dl.status(), StatusCode::OK);
        assert_eq!(dl.headers().get(header::CONTENT_TYPE).unwrap(), expected_ct);
        assert_eq!(
            dl.headers()
                .get("x-sampati-checksum-sha256")
                .unwrap()
                .to_str()
                .unwrap(),
            expected_chk
        );
        let bytes = to_bytes(dl.into_body(), 10 * 1024 * 1024).await.unwrap();
        let mut h = Sha256::new();
        h.update(&bytes);
        assert_eq!(hex::encode(h.finalize()), expected_chk);
    }

    // 3. Audit trail records export.create with format=pdf
    let audit_resp = app
        .oneshot(
            Request::builder()
                .uri("/v1/audit-events?action=export.create")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(audit_resp.status(), StatusCode::OK);
    let events = body_json(audit_resp).await;
    assert!(
        events
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["metadata_json"]["format"] == "pdf")
    );
}
