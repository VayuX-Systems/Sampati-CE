use std::path::PathBuf;

use axum::body::{Body, to_bytes};
use axum::http::{HeaderValue, Request, StatusCode, header};
use sampati_core::ai::evals::run_all_evals;
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = to_bytes(resp.into_body(), 10 * 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[test]
fn test_ai_pii_and_mapping_evals_suite() {
    let evals_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals");
    let plugins_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../sampati-sdk/examples")
        .canonicalize()
        .ok();
    let report = run_all_evals(&evals_dir, plugins_dir.as_deref()).unwrap();
    assert!(report.passed, "AI eval suite failed: {:?}", report.failures);
    assert_eq!(report.pii_passed, 6);
    assert_eq!(report.mapping_passed, 4);
}

#[tokio::test]
async fn test_full_http_vertical_slice_and_security_controls() {
    let temp = tempfile::tempdir().unwrap();
    let mut settings = Settings::for_test(temp.path());
    settings.plugins_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../sampati-sdk/examples")
        .canonicalize()
        .unwrap();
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
    assert_eq!(create_viewer.status(), StatusCode::CREATED);

    // Login as viewer
    let viewer_login = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"email": "auditor@acme.in", "password": "ViewerStrongPassword123!"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(viewer_login.status(), StatusCode::OK);
    let viewer_token = body_json(viewer_login).await["access_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Viewer cannot create plugin instances (403)
    let viewer_forbidden = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/plugins/instances")
                .header(header::AUTHORIZATION, format!("Bearer {viewer_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"plugin_id": "ref.mock_platform", "display_name": "X", "config": {}, "secrets": {}})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(viewer_forbidden.status(), StatusCode::FORBIDDEN);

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
    assert_eq!(demote_sole.status(), StatusCode::BAD_REQUEST);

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
                        "plugin_id": "ref.mock_platform",
                        "display_name": "Acme Demo Platform",
                        "config": {
                            "org_slug": "acme-in",
                            "api_mode": "mixed",
                            "simulate_audit_retention_days": 180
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
    let valid_multipart = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"control_id\"\r\n\r\nREF-004\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nIR Policy 2026\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"summary\"\r\n\r\nBoard approved\r\n\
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
    let mut settings = Settings::for_test(temp.path());
    settings.plugins_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../sampati-sdk/examples")
        .canonicalize()
        .unwrap();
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
        "--{boundary}\r\nContent-Disposition: form-data; name=\"control_id\"\r\n\r\nREF-004\r\n\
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
                        "plugin_id": "ref.mock_platform",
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
