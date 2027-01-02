// SPDX-License-Identifier: AGPL-3.0-or-later
//! Issue #151: upgrade/migration safety, audit completeness and
//! tamper detection, and lawful erasure that keeps the audit hash
//! chain valid.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use sampati_core::core::audit::{append_audit_event, erase_user_personal_data, verify_audit_chain};
use sampati_core::db::Database;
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

fn seed_org(db: &Database) {
    let conn = db.lock();
    conn.execute_batch(
        "INSERT INTO organizations (id, name, slug, created_at, updated_at)
         VALUES ('org-1', 'Acme', 'acme', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
         INSERT INTO entities (id, org_id, name, slug, created_at, updated_at)
         VALUES ('ent-1', 'org-1', 'Acme India', 'acme-india', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
         INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, created_at, updated_at)
         VALUES ('user-admin', 'org-1', 'ent-1', 'admin@acme.in', 'Asha Rao', 'hash', 'admin', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
         INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, created_at, updated_at)
         VALUES ('user-1', 'org-1', 'ent-1', 'ravi@acme.in', 'Ravi Kumar', 'hash', 'editor', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
    )
    .unwrap();
}

const SCHEMA_V1_SQL: &str = include_str!("fixtures/schema_v1.sql");
const SCHEMA_V2_SQL: &str = include_str!("fixtures/schema_v2.sql");
const SCHEMA_V7A_SQL: &str = include_str!("fixtures/schema_v7a.sql");
const SCHEMA_V7B_SQL: &str = include_str!("fixtures/schema_v7b.sql");
const SCHEMA_V10_SQL: &str = include_str!("fixtures/schema_v10.sql");
const SCHEMA_V11_SQL: &str = include_str!("fixtures/schema_v11.sql");
const SCHEMA_V13_SQL: &str = include_str!("fixtures/schema_v13.sql");

fn has_column(conn: &rusqlite::Connection, table: &str, col: &str) -> bool {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .filter_map(Result::ok)
        .any(|c| c == col)
}

fn has_sqlite_object(conn: &rusqlite::Connection, kind: &str, name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)",
        rusqlite::params![kind, name],
        |r| r.get::<_, i64>(0),
    )
    .map(|v| v != 0)
    .unwrap_or(false)
}

fn list_matching_files(dir: &std::path::Path, contains: &str, ends_with: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().to_string()))
        .filter(|n| n.contains(contains) && n.ends_with(ends_with))
        .collect();
    out.sort();
    out
}

fn create_historical_db(path: &std::path::Path, fixture_sql: &str, seed_sql: &str) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    conn.execute_batch(fixture_sql).unwrap();
    if !seed_sql.is_empty() {
        conn.execute_batch(seed_sql).unwrap();
    }
}

/// Baseline historical rows compatible with schema v7a through v13.
const HISTORICAL_BASE_SEED: &str = "
INSERT INTO organizations (id, name, slug, created_at, updated_at)
VALUES ('org-1', 'Acme', 'acme', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
INSERT INTO entities (id, org_id, name, slug, created_at, updated_at)
VALUES ('ent-1', 'org-1', 'Acme India', 'acme-india', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, created_at, updated_at)
VALUES ('user-admin', 'org-1', 'ent-1', 'admin@acme.in', 'Asha Rao', 'hash', 'admin', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
INSERT INTO controls (id, plugin_id, control_id, framework, framework_version, title, description, severity, requires, max_evidence_age_hours, rule, citations, remediation, created_at, updated_at)
VALUES ('ctrl-1', 'pack-dpdp', 'DPDP-01', 'DPDP', '1', 'Encrypt buckets', 'Buckets must be encrypted', 'high', '[\"aws.s3\"]', 24, '{}', '[]', 'Enable SSE', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
INSERT INTO evidence (id, org_id, entity_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, raw, normalized, content_hash, collected_at, created_at)
VALUES ('ev-1', 'org-1', 'ent-1', '1.0.0', 'aws', 'aws.s3', 'bucket-1', 'bucket-1', 'complete', '{}', '{\"encrypted\":true}', 'sha-ev-1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, first_seen, last_seen, created_at, updated_at)
VALUES ('find-1', 'org-1', 'ent-1', 'DPDP', '1', 'DPDP-01', 'Encrypt buckets', 'high', 'bucket-1', 'pass', 'Encrypted', 'Enable SSE', '[\"ev-1\"]', '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
INSERT INTO installed_plugins (plugin_id, plugin_type, dir_name, source, enabled, version, name, installed_by, installed_at, updated_at)
VALUES ('aws-collector', 'platform', 'aws-collector', 'filesystem', 1, '1.0.0', 'AWS', 'admin@acme.in', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
INSERT INTO audit_events (id, org_id, entity_id, actor, action, target, metadata_json, at)
VALUES ('aud-1', 'org-1', 'ent-1', 'admin@acme.in', 'auth.login', 'user-admin', '{}', '2026-01-01T00:00:00Z');
";

#[test]
fn upgrade_takes_pre_migration_backup_and_records_status() {
    // Issue #212: use a genuine historical v7a fixture (before attestation,
    // audit hash chain, finding workflow, FTS5, and evidence expiry).
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sampati.db");
    let v7a_seed = format!(
        "{HISTORICAL_BASE_SEED}
         INSERT INTO manual_evidence_uploads
            (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, created_at)
         VALUES ('me-v7a', 'org-1', 'ent-1', 'DPDP-01', 'Legacy Policy', 'legacy.pdf', 'pdf', 'Pre-attestation upload', 'hash-me-1', 'admin@acme.in', '2028-01-01T00:00:00Z', '2026-01-01T00:00:00Z');"
    );
    create_historical_db(&path, SCHEMA_V7A_SQL, &v7a_seed);

    // Prove authenticity of the v7a fixture before upgrading.
    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        let ver: i64 = raw
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 7);
        assert!(!has_column(&raw, "manual_evidence_uploads", "attestation"));
        assert!(!has_column(&raw, "entities", "focus_framework"));
        assert!(!has_column(&raw, "findings", "remediation_status"));
        assert!(!has_column(&raw, "findings", "stale_at"));
    }

    let db = Database::open(&path).unwrap();
    let status = db.migration_status();
    assert!(status.migrated, "upgrade must be reported: {status:?}");
    assert_eq!(status.from_version, 7);
    assert_eq!(status.to_version, Database::CURRENT_SCHEMA_VERSION);
    let backup_name = status
        .pre_migration_backup
        .clone()
        .expect("pre-migration backup must be taken");
    let backup_path = temp.path().join(&backup_name);
    assert!(backup_path.is_file(), "backup file must exist beside db");

    // Verify upgraded DB integrity, repaired attestation column, audit chain, and preserved data.
    {
        let conn = db.lock();
        let integrity: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        assert!(has_column(&conn, "manual_evidence_uploads", "attestation"));
        let att: String = conn
            .query_row(
                "SELECT attestation FROM manual_evidence_uploads WHERE id = 'me-v7a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            att, "",
            "legacy pre-attestation row defaults to empty string"
        );
        assert!(has_sqlite_object(
            &conn,
            "index",
            "ix_findings_tenant_remediation"
        ));
        assert!(has_sqlite_object(&conn, "index", "ix_findings_tenant_due"));
        assert!(has_sqlite_object(
            &conn,
            "index",
            "ix_findings_tenant_expiry"
        ));
        assert!(has_sqlite_object(
            &conn,
            "trigger",
            "trg_audit_events_no_update"
        ));
        let report = verify_audit_chain(&conn, "org-1").unwrap();
        assert_eq!(report.events, 1);

        // Migration history recorded.
        let history: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM migration_history WHERE from_version = 7",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(history, 1);
    }

    // The backup holds the pre-upgrade data at v7 and can itself be opened cleanly.
    let backup_raw = rusqlite::Connection::open(&backup_path).unwrap();
    let backup_ver: i64 = backup_raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(backup_ver, 7);
    let orgs: i64 = backup_raw
        .query_row("SELECT COUNT(*) FROM organizations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(orgs, 1);
    drop(backup_raw);

    // Reopening at the current version takes no new backup.
    drop(db);
    let db = Database::open(&path).unwrap();
    assert!(!db.migration_status().migrated);
    assert!(db.migration_status().pre_migration_backup.is_none());
}

#[test]
fn downgrade_refusal_leaves_data_untouched() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sampati.db");
    {
        let db = Database::open(&path).unwrap();
        seed_org(&db);
        db.lock()
            .execute_batch("PRAGMA user_version = 99;")
            .unwrap();
    }
    let err = Database::open(&path).err().expect("downgrade must refuse");
    assert!(
        err.contains("refusing to downgrade"),
        "clear refusal: {err}"
    );
    assert!(err.contains("not touched"), "data-intact promise: {err}");
    // No backup/migration artefacts were created.
    let files: Vec<String> = std::fs::read_dir(temp.path())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().to_string()))
        .collect();
    assert!(
        !files.iter().any(|f| f.contains("pre-migration")),
        "no migration attempted on downgrade: {files:?}"
    );
}

#[test]
fn audit_chain_detects_tampering() {
    let db = Database::open_in_memory().unwrap();
    seed_org(&db);
    let conn = db.lock();
    append_audit_event(
        &conn,
        "org-1",
        Some("ent-1"),
        "admin@acme.in",
        "auth.login",
        "user-admin",
        json!({"email": "admin@acme.in"}),
    )
    .unwrap();
    append_audit_event(
        &conn,
        "org-1",
        Some("ent-1"),
        "ravi@acme.in",
        "export.download",
        "exp-1",
        json!({"format": "pdf"}),
    )
    .unwrap();
    let report = verify_audit_chain(&conn, "org-1").unwrap();
    assert_eq!(report.events, 2);
    assert_eq!(report.redacted_events, 0);

    // A local attacker with DB write drops the trigger and edits
    // history: verification must still catch it.
    conn.execute_batch(
        "DROP TRIGGER trg_audit_events_no_update;
         UPDATE audit_events SET actor = 'mallory@evil.example' WHERE action = 'export.download';",
    )
    .unwrap();
    let err = verify_audit_chain(&conn, "org-1").err().unwrap();
    assert!(err.contains("commitment"), "tamper detected: {err}");
}

#[test]
fn erasure_scrubs_personal_data_and_chain_still_verifies() {
    let db = Database::open_in_memory().unwrap();
    seed_org(&db);
    let conn = db.lock();
    append_audit_event(
        &conn,
        "org-1",
        Some("ent-1"),
        "ravi@acme.in",
        "auth.login",
        "user-1",
        json!({"email": "ravi@acme.in", "name": "Ravi Kumar"}),
    )
    .unwrap();
    append_audit_event(
        &conn,
        "org-1",
        Some("ent-1"),
        "admin@acme.in",
        "users.update",
        "user-1",
        json!({"target_email": "ravi@acme.in"}),
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO manual_evidence_uploads
            (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, created_at)
         VALUES ('me-1', 'org-1', 'ent-1', 'DPDP-1', 'Policy', 'doc', 'pdf', 's', 'abc', 'ravi@acme.in', '2027-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
         INSERT INTO exports (id, org_id, entity_id, format, created_by, checksum, created_at)
         VALUES ('exp-1', 'org-1', 'ent-1', 'pdf', 'ravi@acme.in', 'sum', '2026-01-01T00:00:00Z');",
    )
    .unwrap();

    let summary = erase_user_personal_data(&conn, "org-1", "user-1", "admin@acme.in").unwrap();
    assert_eq!(summary.audit_events_redacted, 2);
    assert_eq!(summary.manual_evidence_rows_scrubbed, 1);
    assert_eq!(summary.export_rows_scrubbed, 1);

    // No personal data left in account/attribution/audit content.
    let (email, name, active): (String, String, i64) = conn
        .query_row(
            "SELECT email, full_name, is_active FROM users WHERE id = 'user-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert!(email.ends_with("@erased.invalid"));
    assert_eq!(name, "Erased user");
    assert_eq!(active, 0);
    let leaks: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_events
             WHERE actor LIKE '%ravi@acme.in%' OR metadata_json LIKE '%ravi@acme.in%'
                OR metadata_json LIKE '%Ravi Kumar%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(leaks, 0, "audit content must not retain erased data");

    // Chain verifies, redactions are countable, erasure itself logged.
    let report = verify_audit_chain(&conn, "org-1").unwrap();
    assert_eq!(report.events, 3);
    assert_eq!(report.redacted_events, 2);
    let erasure_events: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_events WHERE action = 'privacy.erasure'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(erasure_events, 1);

    // Second erasure and last-admin erasure are refused.
    assert!(erase_user_personal_data(&conn, "org-1", "user-1", "admin@acme.in").is_err());
    let err = erase_user_personal_data(&conn, "org-1", "user-admin", "local-operator")
        .err()
        .unwrap();
    assert!(err.contains("last active admin"), "{err}");
}

#[tokio::test]
async fn signin_failures_downloads_and_assistant_queries_are_audited() {
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings::for_test(temp.path());
    let state = AppState::initialize(settings, None).unwrap();
    let app = build_router(state.clone());

    // Health surfaces version + schema + migration status.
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
    let health = body_json(resp).await;
    assert!(health["version"].is_string(), "health: {health}");
    assert_eq!(
        health["schema_version"],
        json!(Database::CURRENT_SCHEMA_VERSION)
    );
    assert!(health["migration"].is_object());

    // Bootstrap admin.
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
    let boot_json = body_json(boot).await;
    let token = boot_json["access_token"].as_str().unwrap().to_string();
    let auth = format!("Bearer {token}");

    // Failed sign-ins: known account and unknown account.
    for email in ["ciso@acme.in", "ghost@acme.in"] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"email": email, "password": "WrongPassword123!"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // Assistant query (redact preview needs no provider).
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/ai/redact-preview")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(
                    json!({"text": "Contact ravi@acme.in for the policy"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Manual evidence upload + download.
    let boundary = "----Sampati151Boundary";
    let expiry = (chrono::Utc::now() + chrono::Duration::days(180)).to_rfc3339();
    let multipart = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"common_control_id\"\r\n\r\nPRI-02\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nPrivacy policy\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"summary\"\r\n\r\nApproved privacy policy\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"attestation\"\r\n\r\nI attest this is the approved privacy policy.\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"expires_at\"\r\n\r\n{expiry}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"policy.txt\"\r\nContent-Type: text/plain\r\n\r\nApproved policy v1\r\n\
         --{boundary}--\r\n"
    );
    let create = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/evidence/manual/upload")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(multipart))
                .unwrap(),
        )
        .await
        .unwrap();
    let create_status = create.status();
    let created = body_json(create).await;
    assert!(
        create_status == StatusCode::CREATED || create_status == StatusCode::OK,
        "manual evidence create: {create_status} {created}"
    );
    let evidence_id = created["id"].as_str().unwrap().to_string();
    let download = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/v1/evidence/manual/{evidence_id}/download"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(download.status(), StatusCode::OK);

    // Audit log answers who did what, and the chain verifies via API.
    let conn = state.db.lock();
    for action in [
        "auth.login_failed",
        "ai.redact_preview",
        "evidence.manual.download",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM audit_events WHERE action = ?1",
                [action],
                |r| r.get(0),
            )
            .unwrap();
        assert!(count >= 1, "missing audit action {action}");
    }
    let failures: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_events WHERE action = 'auth.login_failed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(failures, 2, "known + unknown sign-in failures audited");
    // Raw assistant text is not stored in the audit log.
    let raw_leak: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_events WHERE metadata_json LIKE '%ravi@acme.in for the policy%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw_leak, 0);
    drop(conn);

    let verify = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/audit-events/verify")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(verify.status(), StatusCode::OK);
    let report = body_json(verify).await;
    assert_eq!(report["valid"], json!(true), "verify: {report}");
}

// ---------------------------------------------------------------------------
// Issue #212: Authentic historical upgrades, attestation repair,
// transactional rollback, backup deduplication, concurrency & diagnostics.
// ---------------------------------------------------------------------------

#[test]
fn upgrade_from_genuine_v7b_preserves_existing_attestation_values() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sampati-v7b.db");
    let seed = format!(
        "{HISTORICAL_BASE_SEED}
         INSERT INTO manual_evidence_uploads
            (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, attestation, content_hash, submitted_by, expires_at, created_at)
         VALUES ('me-v7b', 'org-1', 'ent-1', 'DPDP-01', 'Attested Policy', 'att.pdf', 'pdf', 'Summary', 'I attest this policy is current for 2026.', 'hash-v7b', 'admin@acme.in', '2028-01-01T00:00:00Z', '2026-01-01T00:00:00Z');"
    );
    create_historical_db(&path, SCHEMA_V7B_SQL, &seed);

    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        assert!(has_column(&raw, "manual_evidence_uploads", "attestation"));
        assert!(!has_column(&raw, "entities", "focus_framework"));
        assert!(!has_column(&raw, "findings", "remediation_status"));
    }

    let db = Database::open(&path).unwrap();
    assert_eq!(
        db.schema_version().unwrap(),
        Database::CURRENT_SCHEMA_VERSION
    );
    let conn = db.lock();
    let att: String = conn
        .query_row(
            "SELECT attestation FROM manual_evidence_uploads WHERE id = 'me-v7b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(att, "I attest this policy is current for 2026.");
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
}

#[test]
fn upgrade_from_genuine_v10_creates_v11_and_v14_indexes_and_preserves_data() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sampati-v10.db");
    let seed = format!(
        "{HISTORICAL_BASE_SEED}
         INSERT INTO user_sessions (jti, org_id, user_id, token_version, created_at, last_seen_at, expires_at)
         VALUES ('sess-1', 'org-1', 'user-admin', 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '2028-01-01T00:00:00Z');"
    );
    create_historical_db(&path, SCHEMA_V10_SQL, &seed);

    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        let ver: i64 = raw
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 10);
        assert!(!has_column(&raw, "findings", "remediation_status"));
        assert!(!has_column(&raw, "findings", "due_date"));
        assert!(!has_column(&raw, "findings", "stale_at"));
        assert!(!has_column(&raw, "findings", "evidence_expires_at"));
    }

    let db = Database::open(&path).unwrap();
    assert!(db.migration_status().migrated);
    assert_eq!(db.migration_status().from_version, 10);
    let conn = db.lock();
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        Database::CURRENT_SCHEMA_VERSION
    );
    for idx in [
        "ix_findings_tenant_remediation",
        "ix_findings_tenant_due",
        "ix_findings_tenant_expiry",
        "ix_cc_findings_tenant_expiry",
        "ix_job_runs_due",
    ] {
        assert!(
            has_sqlite_object(&conn, "index", idx),
            "missing index {idx}"
        );
    }
    let sessions: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM user_sessions WHERE jti = 'sess-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sessions, 1);
    let fts_hits: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM findings_fts WHERE findings_fts MATCH '\"Encrypt\"'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fts_hits, 1);
}

#[test]
fn upgrade_from_genuine_v11_preserves_workflow_data_and_applies_later_migrations() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sampati-v11.db");
    let seed = format!(
        "{HISTORICAL_BASE_SEED}
         UPDATE findings SET due_date = '2027-06-01', remediation_status = 'in_progress', remediation_reason = 'Scheduled patch' WHERE id = 'find-1';"
    );
    create_historical_db(&path, SCHEMA_V11_SQL, &seed);

    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            raw.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            11
        );
        assert!(has_column(&raw, "findings", "remediation_status"));
        assert!(!has_column(&raw, "installed_plugins", "tree_sha256"));
        assert!(!has_column(&raw, "job_runs", "next_attempt_at"));
        assert!(!has_column(&raw, "findings", "stale_at"));
    }

    let db = Database::open(&path).unwrap();
    assert_eq!(db.migration_status().from_version, 11);
    let conn = db.lock();
    let (due, rem_status, rem_reason): (Option<String>, String, String) = conn
        .query_row(
            "SELECT due_date, remediation_status, remediation_reason FROM findings WHERE id = 'find-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(due.as_deref(), Some("2027-06-01"));
    assert_eq!(rem_status, "in_progress");
    assert_eq!(rem_reason, "Scheduled patch");
    assert!(has_column(&conn, "installed_plugins", "tree_sha256"));
    assert!(has_column(&conn, "job_runs", "next_attempt_at"));
    assert!(has_column(&conn, "findings", "decision_review_date"));
    assert!(has_sqlite_object(
        &conn,
        "table",
        "collected_resource_inventory"
    ));
}

#[test]
fn upgrade_from_genuine_v13_applies_v14_columns_indexes_and_backfill() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sampati-v13.db");
    create_historical_db(&path, SCHEMA_V13_SQL, HISTORICAL_BASE_SEED);

    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            raw.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            13
        );
        assert!(!has_column(&raw, "findings", "evidence_expires_at"));
        assert!(!has_column(&raw, "findings", "stale_at"));
        assert!(!has_column(&raw, "findings", "decision_review_date"));
        assert!(!has_column(&raw, "common_control_findings", "stale_at"));
    }

    let db = Database::open(&path).unwrap();
    assert_eq!(db.migration_status().from_version, 13);
    let conn = db.lock();
    assert!(has_column(&conn, "findings", "evidence_expires_at"));
    assert!(has_column(&conn, "findings", "stale_at"));
    assert!(has_column(&conn, "findings", "decision_review_date"));
    assert!(has_sqlite_object(
        &conn,
        "index",
        "ix_findings_tenant_expiry"
    ));
    assert!(has_sqlite_object(
        &conn,
        "index",
        "ix_cc_findings_tenant_expiry"
    ));
    let exp: Option<String> = conn
        .query_row(
            "SELECT evidence_expires_at FROM findings WHERE id = 'find-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        exp.is_some(),
        "v14 backfill must populate evidence_expires_at for existing pass findings"
    );
}

#[test]
fn fresh_database_init_creates_all_tables_indexes_triggers_and_fts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("fresh.db");
    let db = Database::open(&path).unwrap();
    assert!(!db.migration_status().migrated);
    assert!(db.migration_status().pre_migration_backup.is_none());
    assert!(list_matching_files(temp.path(), "pre-migration", ".db.bak").is_empty());

    let conn = db.lock();
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        Database::CURRENT_SCHEMA_VERSION
    );
    for idx in [
        "ix_findings_tenant_remediation",
        "ix_findings_tenant_due",
        "ix_findings_tenant_expiry",
        "ix_cc_findings_tenant_expiry",
        "ix_collected_resource_inventory_active",
        "ix_job_runs_due",
    ] {
        assert!(
            has_sqlite_object(&conn, "index", idx),
            "missing index {idx}"
        );
    }
    for trig in [
        "trg_audit_events_no_update",
        "trg_audit_events_no_delete",
        "trg_evidence_no_update",
        "trg_findings_fts_insert",
    ] {
        assert!(
            has_sqlite_object(&conn, "trigger", trig),
            "missing trigger {trig}"
        );
    }
    for tbl in [
        "findings_fts",
        "controls_fts",
        "collected_resource_inventory",
    ] {
        assert!(
            has_sqlite_object(&conn, "table", tbl),
            "missing table {tbl}"
        );
    }
}

#[test]
fn missing_attestation_column_is_repaired_regardless_of_schema_version() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("repair-attestation.db");
    {
        let db = Database::open(&path).unwrap();
        seed_org(&db);
        let conn = db.lock();
        conn.execute_batch(
            "INSERT INTO manual_evidence_uploads
                (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, attestation, content_hash, submitted_by, expires_at, created_at)
             VALUES ('me-keep', 'org-1', 'ent-1', 'DPDP-01', 'Doc', 'doc.pdf', 'pdf', 'sum', 'orig', 'h1', 'admin@acme.in', '2028-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
        )
        .unwrap();
        // Simulate a database at the latest schema version that is missing
        // the `attestation` column.
        conn.execute_batch("ALTER TABLE manual_evidence_uploads DROP COLUMN attestation;")
            .unwrap();
        assert!(!has_column(&conn, "manual_evidence_uploads", "attestation"));
        assert_eq!(
            conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            Database::CURRENT_SCHEMA_VERSION
        );
    }

    let db = Database::open(&path).unwrap();
    let conn = db.lock();
    assert!(
        has_column(&conn, "manual_evidence_uploads", "attestation"),
        "attestation column must be repaired even when user_version is already current"
    );
    let att: String = conn
        .query_row(
            "SELECT attestation FROM manual_evidence_uploads WHERE id = 'me-keep'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(att, "");
}

#[test]
fn mid_migration_failure_rolls_back_transaction_and_preserves_schema_version() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("rollback-v10.db");
    // Conflicting table name forces migration v11 (`migrate_finding_workflow`)
    // to fail AFTER adding `due_date`, `remediation_status`, `remediation_reason`
    // to `findings`, proving DDL + `user_version` roll back atomically.
    let seed = format!(
        "{HISTORICAL_BASE_SEED}
         CREATE TABLE ix_findings_tenant_remediation (id INTEGER);"
    );
    create_historical_db(&path, SCHEMA_V10_SQL, &seed);

    let err = Database::open(&path)
        .err()
        .expect("conflicting index name must fail migration v11");
    assert!(
        err.contains("migration v11 (finding_workflow)"),
        "error must name failed migration stage: {err}"
    );
    assert!(
        err.contains("Transaction rolled back cleanly"),
        "error must report clean rollback: {err}"
    );

    let raw = rusqlite::Connection::open(&path).unwrap();
    let ver: i64 = raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ver, 10, "user_version must stay at 10 after v11 rollback");
    assert!(
        !has_column(&raw, "findings", "remediation_status"),
        "partial v11 column addition must be rolled back"
    );
    assert!(
        !has_column(&raw, "findings", "due_date"),
        "partial v11 column addition must be rolled back"
    );
    assert_eq!(
        raw.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
}

#[test]
fn repeated_failed_startups_reuse_identical_backup_and_report_diagnostics() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("crashloop-v10.db");
    let seed = format!(
        "{HISTORICAL_BASE_SEED}
         CREATE TABLE ix_findings_tenant_remediation (id INTEGER);"
    );
    create_historical_db(&path, SCHEMA_V10_SQL, &seed);

    let err1 = Database::open(&path).err().unwrap();
    let backups_after_1 = list_matching_files(temp.path(), "pre-migration", ".db.bak");
    assert_eq!(backups_after_1.len(), 1);
    assert!(list_matching_files(temp.path(), "pre-migration", ".tmp").is_empty());

    let expected_backup_path = temp.path().join(&backups_after_1[0]);
    let expected_backup_str = expected_backup_path.to_string_lossy().to_string();

    // Verify rich startup diagnostics on first failure.
    assert!(err1.contains(&path.to_string_lossy().to_string()), "{err1}");
    assert!(
        err1.contains(&format!("v10 -> v{}", Database::CURRENT_SCHEMA_VERSION)),
        "{err1}"
    );
    assert!(err1.contains("migration v11 (finding_workflow)"), "{err1}");
    assert!(err1.contains("ix_findings_tenant_remediation"), "{err1}");
    assert!(err1.contains("Transaction rolled back cleanly"), "{err1}");
    assert!(err1.contains(&expected_backup_str), "{err1}");

    // Simulate two more crash-loop restarts on the unchanged DB.
    let err2 = Database::open(&path).err().unwrap();
    let err3 = Database::open(&path).err().unwrap();

    let backups_after_3 = list_matching_files(temp.path(), "pre-migration", ".db.bak");
    assert_eq!(
        backups_after_3, backups_after_1,
        "repeated failed starts must reuse the exact same backup without creating duplicates"
    );
    assert!(
        list_matching_files(temp.path(), "pre-migration", ".tmp").is_empty(),
        "no temporary backup files may remain"
    );
    assert!(err2.contains(&expected_backup_str), "{err2}");
    assert!(err3.contains(&expected_backup_str), "{err3}");
}

#[test]
fn changed_source_database_creates_new_backup_while_preserving_previous() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("changed-v10.db");
    let seed = format!(
        "{HISTORICAL_BASE_SEED}
         CREATE TABLE ix_findings_tenant_remediation (id INTEGER);"
    );
    create_historical_db(&path, SCHEMA_V10_SQL, &seed);

    let _ = Database::open(&path).err().unwrap();
    let backups_1 = list_matching_files(temp.path(), "pre-migration", ".db.bak");
    assert_eq!(backups_1.len(), 1);

    // Mutate the source database between restarts.
    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute(
            "INSERT INTO organizations (id, name, slug, created_at, updated_at)
             VALUES ('org-2', 'Beta', 'beta', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z')",
            [],
        )
        .unwrap();
    }

    let _ = Database::open(&path).err().unwrap();
    let backups_2 = list_matching_files(temp.path(), "pre-migration", ".db.bak");
    assert_eq!(
        backups_2.len(),
        2,
        "modified source DB must create a new backup while preserving the original: {backups_2:?}"
    );
    assert!(backups_2.contains(&backups_1[0]));
}

#[test]
fn corrupt_existing_backup_is_not_reused_and_replaced_with_valid_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("corrupt-bak-v10.db");
    create_historical_db(&path, SCHEMA_V10_SQL, HISTORICAL_BASE_SEED);

    // Plant a corrupt backup file matching the expected v10 -> current prefix.
    let corrupt_name = format!(
        "corrupt-bak-v10.pre-migration-v10-to-v{}-20260101000000.db.bak",
        Database::CURRENT_SCHEMA_VERSION
    );
    let corrupt_path = temp.path().join(&corrupt_name);
    std::fs::write(&corrupt_path, b"not a valid sqlite database").unwrap();

    let db = Database::open(&path).unwrap();
    let chosen_name = db
        .migration_status()
        .pre_migration_backup
        .clone()
        .expect("valid backup must be created");
    assert_ne!(
        chosen_name, corrupt_name,
        "corrupt existing backup must never be reused"
    );
    assert!(
        corrupt_path.is_file(),
        "existing file must not be deleted during deduplication"
    );
    let valid_backup_path = temp.path().join(&chosen_name);
    let bak_conn = rusqlite::Connection::open(&valid_backup_path).unwrap();
    assert_eq!(
        bak_conn
            .query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(
        bak_conn
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        10
    );
}

#[test]
fn concurrent_startup_upgrades_do_not_create_duplicate_identical_backups() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("concurrent-v10.db");
    create_historical_db(&path, SCHEMA_V10_SQL, HISTORICAL_BASE_SEED);

    let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
    let mut handles = Vec::new();
    for _ in 0..3 {
        let p = path.clone();
        let b = std::sync::Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            Database::open(&p)
        }));
    }

    let mut migrated_count = 0usize;
    for h in handles {
        let db = h
            .join()
            .unwrap()
            .expect("concurrent Database::open must succeed");
        assert_eq!(
            db.schema_version().unwrap(),
            Database::CURRENT_SCHEMA_VERSION
        );
        if db.migration_status().migrated {
            migrated_count += 1;
        }
    }
    assert_eq!(
        migrated_count, 1,
        "exactly one concurrent starter should perform the upgrade"
    );
    let backups = list_matching_files(temp.path(), "pre-migration", ".db.bak");
    assert_eq!(
        backups.len(),
        1,
        "concurrent startups must produce exactly 1 permanent backup: {backups:?}"
    );
    assert!(list_matching_files(temp.path(), "pre-migration", ".tmp").is_empty());
}

#[test]
fn upgrade_from_genuine_v1_creates_integration_and_common_control_tables_and_preserves_data() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sampati-v1.db");
    let v1_seed = format!(
        "{HISTORICAL_BASE_SEED}
         INSERT INTO manual_evidence_uploads
            (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, created_at)
         VALUES ('me-v1', 'org-1', 'ent-1', 'DPDP-01', 'V1 Policy', 'v1.pdf', 'pdf', 'Original v1 upload', 'hash-v1', 'admin@acme.in', '2028-01-01T00:00:00Z', '2026-01-01T00:00:00Z');"
    );
    create_historical_db(&path, SCHEMA_V1_SQL, &v1_seed);

    // Prove authenticity of the v1 fixture before upgrading.
    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            raw.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(!has_sqlite_object(&raw, "table", "api_keys"));
        assert!(!has_sqlite_object(&raw, "table", "common_controls"));
        assert!(!has_sqlite_object(&raw, "table", "common_control_findings"));
        assert!(!has_column(
            &raw,
            "manual_evidence_uploads",
            "common_control_id"
        ));
        assert!(!has_column(&raw, "manual_evidence_uploads", "attestation"));
    }

    let db = Database::open(&path).unwrap();
    assert!(db.migration_status().migrated);
    assert_eq!(db.migration_status().from_version, 1);
    assert_eq!(
        db.schema_version().unwrap(),
        Database::CURRENT_SCHEMA_VERSION
    );

    let conn = db.lock();
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    for tbl in [
        "api_keys",
        "webhook_subscriptions",
        "common_controls",
        "control_mappings",
        "common_control_findings",
        "collected_resource_inventory",
        "findings_fts",
    ] {
        assert!(
            has_sqlite_object(&conn, "table", tbl),
            "missing table {tbl} after v1 upgrade"
        );
    }
    assert!(has_column(
        &conn,
        "manual_evidence_uploads",
        "common_control_id"
    ));
    assert!(has_column(&conn, "manual_evidence_uploads", "attestation"));
    assert!(has_column(&conn, "common_control_findings", "stale_at"));
    assert!(has_sqlite_object(
        &conn,
        "index",
        "ix_cc_findings_tenant_expiry"
    ));
    let org_name: String = conn
        .query_row(
            "SELECT name FROM organizations WHERE id = 'org-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(org_name, "Acme");
    let report = verify_audit_chain(&conn, "org-1").unwrap();
    assert_eq!(report.events, 1);
}

#[test]
fn upgrade_from_genuine_v2_creates_common_control_tables_and_preserves_data() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sampati-v2.db");
    let v2_seed = format!(
        "{HISTORICAL_BASE_SEED}
         INSERT INTO api_keys (id, org_id, entity_id, name, secret_digest, scopes_json, created_at, created_by)
         VALUES ('key-v2', 'org-1', 'ent-1', 'CI Key', X'01020304', '[\"findings:read\"]', '2026-01-01T00:00:00Z', 'admin@acme.in');"
    );
    create_historical_db(&path, SCHEMA_V2_SQL, &v2_seed);

    // Prove authenticity of the v2 fixture before upgrading.
    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            raw.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert!(has_sqlite_object(&raw, "table", "api_keys"));
        assert!(!has_sqlite_object(&raw, "table", "common_controls"));
        assert!(!has_sqlite_object(&raw, "table", "common_control_findings"));
        assert!(!has_column(
            &raw,
            "manual_evidence_uploads",
            "common_control_id"
        ));
    }

    let db = Database::open(&path).unwrap();
    assert!(db.migration_status().migrated);
    assert_eq!(db.migration_status().from_version, 2);
    assert_eq!(
        db.schema_version().unwrap(),
        Database::CURRENT_SCHEMA_VERSION
    );

    let conn = db.lock();
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert!(has_sqlite_object(&conn, "table", "common_controls"));
    assert!(has_sqlite_object(&conn, "table", "common_control_findings"));
    assert!(has_column(&conn, "common_control_findings", "stale_at"));
    assert!(has_column(&conn, "manual_evidence_uploads", "attestation"));
    let key_name: String = conn
        .query_row("SELECT name FROM api_keys WHERE id = 'key-v2'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(key_name, "CI Key");
}

#[test]
fn historical_upgrades_pass_foreign_key_check_and_reopen_idempotently() {
    // Follow-up to issue #212: integrity_check alone does not report
    // foreign-key violations, and reopening an upgraded database must not
    // run the migration (or record it) a second time.
    let fixtures: [(&str, &str, i64); 7] = [
        ("v1", SCHEMA_V1_SQL, 1),
        ("v2", SCHEMA_V2_SQL, 2),
        ("v7a", SCHEMA_V7A_SQL, 7),
        ("v7b", SCHEMA_V7B_SQL, 7),
        ("v10", SCHEMA_V10_SQL, 10),
        ("v11", SCHEMA_V11_SQL, 11),
        ("v13", SCHEMA_V13_SQL, 13),
    ];
    for (name, fixture_sql, from_version) in fixtures {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join(format!("sampati-{name}.db"));
        create_historical_db(&path, fixture_sql, HISTORICAL_BASE_SEED);

        let history_rows = {
            let db = Database::open(&path).unwrap();
            assert!(db.migration_status().migrated, "{name} must migrate");
            assert_eq!(db.migration_status().from_version, from_version);
            assert_eq!(
                db.schema_version().unwrap(),
                Database::CURRENT_SCHEMA_VERSION,
                "{name} must reach the current schema"
            );
            let conn = db.lock();
            let mut stmt = conn.prepare("PRAGMA foreign_key_check").unwrap();
            let violations = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .count();
            assert_eq!(violations, 0, "{name} upgrade left foreign-key violations");
            conn.query_row("SELECT COUNT(*) FROM migration_history", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        };

        let db = Database::open(&path).unwrap();
        assert!(
            !db.migration_status().migrated,
            "{name} must not migrate again on reopen"
        );
        assert_eq!(
            db.schema_version().unwrap(),
            Database::CURRENT_SCHEMA_VERSION
        );
        let conn = db.lock();
        let history_after: i64 = conn
            .query_row("SELECT COUNT(*) FROM migration_history", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            history_after, history_rows,
            "{name} reopen must not record another migration"
        );
    }
}
