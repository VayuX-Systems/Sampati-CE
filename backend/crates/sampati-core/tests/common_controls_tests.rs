// SPDX-License-Identifier: AGPL-3.0-or-later
use std::collections::BTreeMap;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use sampati_core::contracts::{
    EvaluationStatus, MappingType, validate_common_control, validate_control_mapping,
};
use sampati_core::core::common_controls::{
    MappingEvaluation, builtin_common_controls, counts, derive_row_status, load_bundle,
    load_from_db, resolve_legacy_alias, sync_bundle, validate, validate_bundle,
};
use sampati_core::core::extensions::NoopExtensionHooks;
use sampati_core::core::pipeline::evaluate_controls_for_tenant;
use sampati_core::core::plugin_loader::{PluginRegistry, SubprocessPluginExecutor};
use sampati_core::db::{Database, TenantScope, now_iso};
use serde_json::{Value, json};
use tower::ServiceExt;

const EIGHT_PACKS: [&str; 8] = [
    "DPDP",
    "CERT-In",
    "ISO/IEC 27001",
    "NIST CSF",
    "CIS Controls",
    "GDPR",
    "Essential Eight",
    "IT-SPDI",
];

#[test]
fn bundled_library_covers_the_eight_packs_with_final_mappings() {
    let controls = builtin_common_controls();
    validate(&controls).unwrap();
    // Every shipped definition carries at least one mapped CE requirement
    // after round 2, including DAT-02 (encryption in transit), which the
    // legacy CC-05 alias resolves to.
    assert_eq!(controls.len(), 211);
    let counts = counts(&controls);
    assert_eq!(counts.unique_controls, 211);
    assert_eq!(counts.total_mappings, 985);
    for pack in EIGHT_PACKS {
        assert!(
            counts.mappings_per_framework.contains_key(pack),
            "no mappings for {pack}"
        );
    }
    let summed: usize = counts.mappings_per_framework.values().sum();
    assert_eq!(counts.total_mappings, summed);

    let mut by_type: BTreeMap<&str, usize> = BTreeMap::new();
    for control in &controls {
        assert_eq!(control.status, "active", "{}", control.id);
        assert!(
            !control.description.contains("Expert review is pending"),
            "{}",
            control.id
        );
        assert!(!control.test_rule.is_empty(), "{}", control.id);
        for mapping in &control.mappings {
            *by_type.entry(mapping.mapping_type.as_str()).or_insert(0) += 1;
            assert!(matches!(
                mapping.confidence.as_str(),
                "high" | "medium" | "low"
            ));
            if mapping.mapping_type == MappingType::Superset {
                assert!(mapping.delta.is_some(), "{}", mapping.control_id);
            }
        }
    }
    // Conservative mapping rule: equivalent only where the obligation is
    // genuinely the same, narrower rows are superset with a delta, loosely
    // related rows are informational only and never auto-pass.
    assert_eq!(by_type["equivalent"], 118);
    assert_eq!(by_type["superset"], 789);
    assert_eq!(by_type["related"], 78);

    // Round 2 mapped rows onto every shipped definition, DAT-02 included.
    assert!(controls.iter().all(|c| !c.mappings.is_empty()));
}

#[test]
fn legacy_aliases_resolve_and_bundle_validates_against_schemas() {
    for n in 1..=28 {
        let legacy = format!("CC-{n:02}");
        let resolved =
            resolve_legacy_alias(&legacy).unwrap_or_else(|| panic!("{legacy} has no alias"));
        assert!(
            builtin_common_controls().iter().any(|c| c.id == resolved),
            "{legacy} -> {resolved} is not a shipped definition"
        );
    }
    assert_eq!(resolve_legacy_alias("CC-01").as_deref(), Some("IAM-07"));
    assert_eq!(resolve_legacy_alias("CC-99"), None);

    let bundle = load_bundle().unwrap();
    validate_bundle(&bundle).unwrap();
    assert_eq!(bundle.definitions.len(), 211);
    assert_eq!(bundle.mappings.len(), 985);
    // Sample definitions/mappings validate against the shipped JSON schemas.
    let def = serde_json::to_value(&bundle.definitions[0]).unwrap();
    validate_common_control(&def).unwrap();
    for mapping in bundle.mappings.iter().take(50) {
        let value = serde_json::to_value(mapping).unwrap();
        validate_control_mapping(&value).unwrap();
    }
    // A superset mapping without a delta must be rejected by the schema.
    let bad = json!({
        "control_id": "X-1",
        "common_control_id": "IAM-07",
        "mapping_type": "superset",
        "confidence": "high",
    });
    assert!(validate_control_mapping(&bad).is_err());
}

fn eval(
    id: &str,
    mapping_type: MappingType,
    cc: EvaluationStatus,
    delta: Option<EvaluationStatus>,
) -> MappingEvaluation {
    MappingEvaluation {
        common_control_id: id.to_string(),
        mapping_type,
        common_control_status: cc,
        delta_status: delta,
    }
}

#[test]
fn derivation_inherits_equivalent_and_subset() {
    for mapping_type in [MappingType::Equivalent, MappingType::Subset] {
        let derived = derive_row_status(
            EvaluationStatus::Unknown,
            &[eval("IAM-07", mapping_type, EvaluationStatus::Pass, None)],
        );
        assert_eq!(derived.status, EvaluationStatus::Pass);
        assert!(derived.derived);
        let derived = derive_row_status(
            EvaluationStatus::Unknown,
            &[eval("IAM-07", mapping_type, EvaluationStatus::Fail, None)],
        );
        assert_eq!(derived.status, EvaluationStatus::Fail);
    }
}

#[test]
fn derivation_superset_needs_the_delta() {
    // Common control passes, delta not yet satisfied: partial, never pass.
    let derived = derive_row_status(
        EvaluationStatus::Unknown,
        &[eval(
            "IAM-07",
            MappingType::Superset,
            EvaluationStatus::Pass,
            Some(EvaluationStatus::Unknown),
        )],
    );
    assert_eq!(derived.status, EvaluationStatus::Partial);
    // Both pass: pass.
    let derived = derive_row_status(
        EvaluationStatus::Unknown,
        &[eval(
            "IAM-07",
            MappingType::Superset,
            EvaluationStatus::Pass,
            Some(EvaluationStatus::Pass),
        )],
    );
    assert_eq!(derived.status, EvaluationStatus::Pass);
    // Delta fails: fail even though the common control passes.
    let derived = derive_row_status(
        EvaluationStatus::Fail,
        &[eval(
            "IAM-07",
            MappingType::Superset,
            EvaluationStatus::Pass,
            Some(EvaluationStatus::Fail),
        )],
    );
    assert_eq!(derived.status, EvaluationStatus::Fail);
    // Requirement's own evidence passes on its own: pass.
    let derived = derive_row_status(
        EvaluationStatus::Pass,
        &[eval(
            "IAM-07",
            MappingType::Superset,
            EvaluationStatus::Unknown,
            Some(EvaluationStatus::Pass),
        )],
    );
    assert_eq!(derived.status, EvaluationStatus::Pass);
}

#[test]
fn derivation_related_and_unmapped_fall_back_to_direct() {
    let derived = derive_row_status(
        EvaluationStatus::Fail,
        &[eval(
            "IAM-07",
            MappingType::Related,
            EvaluationStatus::Pass,
            None,
        )],
    );
    assert_eq!(derived.status, EvaluationStatus::Fail);
    assert!(!derived.derived);
    // Unmapped requirement: no mapping evaluations at all.
    let derived = derive_row_status(EvaluationStatus::Partial, &[]);
    assert_eq!(derived.status, EvaluationStatus::Partial);
    assert!(!derived.derived);
}

#[test]
fn derivation_multi_control_precedence_fail_unknown_partial_pass() {
    let pass = eval(
        "A-01",
        MappingType::Equivalent,
        EvaluationStatus::Pass,
        None,
    );
    let partial = eval(
        "B-01",
        MappingType::Equivalent,
        EvaluationStatus::Partial,
        None,
    );
    let unknown = eval(
        "C-01",
        MappingType::Equivalent,
        EvaluationStatus::Unknown,
        None,
    );
    let fail = eval(
        "D-01",
        MappingType::Equivalent,
        EvaluationStatus::Fail,
        None,
    );
    let direct = EvaluationStatus::Unknown;
    assert_eq!(
        derive_row_status(direct.clone(), &[pass.clone(), partial.clone()]).status,
        EvaluationStatus::Partial
    );
    assert_eq!(
        derive_row_status(direct.clone(), &[pass.clone(), unknown.clone()]).status,
        EvaluationStatus::Unknown
    );
    assert_eq!(
        derive_row_status(direct.clone(), &[unknown.clone(), fail.clone()]).status,
        EvaluationStatus::Fail
    );
    assert_eq!(
        derive_row_status(direct, &[pass.clone(), pass]).status,
        EvaluationStatus::Pass
    );
    // A direct pass is not downgraded by unknown/partial common controls,
    // but a failing common control still fails the requirement.
    assert_eq!(
        derive_row_status(EvaluationStatus::Pass, &[unknown]).status,
        EvaluationStatus::Pass
    );
    assert_eq!(
        derive_row_status(EvaluationStatus::Pass, &[fail]).status,
        EvaluationStatus::Fail
    );
}

#[test]
fn bundle_syncs_into_sqlite_idempotently() {
    let db = Database::open_in_memory().unwrap();
    let conn = db.lock();
    let first = sync_bundle(&conn).unwrap();
    assert_eq!(first.definitions, 211);
    assert_eq!(first.mappings, 985);
    let second = sync_bundle(&conn).unwrap();
    assert_eq!(first, second);
    let loaded = load_from_db(&conn).unwrap();
    assert_eq!(loaded.len(), 211);
    assert_eq!(counts(&loaded).total_mappings, 985);
    // Manual evidence column exists and is nullable.
    let columns: Vec<String> = conn
        .prepare("PRAGMA table_info(manual_evidence_uploads)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(columns.iter().any(|c| c == "common_control_id"));
}

fn insert_control(
    conn: &rusqlite::Connection,
    framework: &str,
    version: &str,
    control_id: &str,
    rule: Value,
    requires: Value,
) {
    let now = now_iso();
    conn.execute(
        "INSERT INTO controls (id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint, created_at, updated_at)
         VALUES (?1, 'test.pack', ?2, ?3, ?4, ?5, 'desc', 'privacy', 'high', ?6, 720, ?7, NULL, '[]', 'fix', 'admin', ?8, ?8)",
        rusqlite::params![
            format!("row-{framework}-{control_id}"),
            control_id,
            framework,
            version,
            format!("Requirement {control_id}"),
            requires.to_string(),
            rule.to_string(),
            now,
        ],
    )
    .unwrap();
}

fn finding_status(conn: &rusqlite::Connection, framework: &str, control_id: &str) -> String {
    conn.query_row(
        "SELECT status FROM findings WHERE framework = ?1 AND control_id = ?2",
        rusqlite::params![framework, control_id],
        |r| r.get(0),
    )
    .unwrap()
}

/// One upload against PRI-02 (consent collection) must pass the equivalent
/// DPDP and GDPR requirements, give the superset DPDP requirement partial
/// credit until its own evidence passes, and leave an unmapped requirement
/// to direct evaluation.
#[tokio::test]
async fn one_common_control_upload_passes_multiple_frameworks() {
    let db = Database::open_in_memory().unwrap();
    let scope = TenantScope {
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
    };
    {
        let conn = db.lock();
        let now = now_iso();
        conn.execute(
            "INSERT INTO organizations (id, name, slug, plan, edition, created_at, updated_at) VALUES ('org-1', 'Org', 'org', 'community', 'ce', ?1, ?1)",
            [&now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at) VALUES ('ent-1', 'org-1', 'Entity', 'entity', 'Tech', 'IN', ?1, ?1)",
            [&now],
        )
        .unwrap();
        let manual = json!({"engine": "manual", "quantifier": "all"});
        insert_control(
            &conn,
            "DPDP",
            "Act 2023",
            "DPDP-07",
            manual.clone(),
            json!([]),
        );
        insert_control(
            &conn,
            "GDPR",
            "2016/679",
            "GDPR-11",
            manual.clone(),
            json!([]),
        );
        insert_control(
            &conn,
            "DPDP",
            "Act 2023",
            "DPDP-08",
            json!({
                "engine": "yaml", "quantifier": "all",
                "all_of": [{"field": "consent_withdrawal_easy", "op": "eq", "value": true}]
            }),
            json!(["consent_record"]),
        );
        insert_control(&conn, "DPDP", "Act 2023", "DPDP-99", manual, json!([]));
        // The single piece of evidence, uploaded against the common control.
        conn.execute(
            "INSERT INTO manual_evidence_uploads (id, org_id, entity_id, control_id, common_control_id, title, document_ref, file_type, summary, attestation, content_hash, submitted_by, expires_at, created_at)
             VALUES ('up-1', 'org-1', 'ent-1', 'PRI-02', 'PRI-02', 'Consent flow evidence', 'doc://consent', 'pdf', '', 'I attest the consent flow evidence is current.', 'hash', 'admin@acme.in', ?2, ?1)",
            rusqlite::params![
                &now,
                (chrono::Utc::now() + chrono::Duration::days(180)).to_rfc3339()
            ],
        )
        .unwrap();
    }

    let registry = PluginRegistry::default();
    let executor = SubprocessPluginExecutor::default();
    let hooks = NoopExtensionHooks;
    let summary = evaluate_controls_for_tenant(
        &db,
        &scope,
        &registry,
        &executor,
        &hooks,
        "test-actor",
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(summary.evaluated_controls, 4);
    assert!(summary.common_controls_evaluated >= 1);
    assert!(summary.derived_findings >= 2);

    {
        let conn = db.lock();
        let cc_status: String = conn
            .query_row(
                "SELECT status FROM common_control_findings WHERE common_control_id = 'PRI-02'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cc_status, "pass");
        // Evidence reuse across frameworks via equivalent mappings.
        assert_eq!(finding_status(&conn, "DPDP", "DPDP-07"), "pass");
        assert_eq!(finding_status(&conn, "GDPR", "GDPR-11"), "pass");
        // Superset: common control alone is only partial.
        assert_eq!(finding_status(&conn, "DPDP", "DPDP-08"), "partial");
        // Unmapped: direct evaluation, no upload, stays unknown.
        assert_eq!(finding_status(&conn, "DPDP", "DPDP-99"), "unknown");
        // Derivation is recorded on the finding for audit.
        let details: String = conn
            .query_row(
                "SELECT details FROM findings WHERE control_id = 'DPDP-07'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let details: Value = serde_json::from_str(&details).unwrap();
        assert_eq!(details["direct_status"], "unknown");
        assert_eq!(
            details["derived_from_common_controls"][0]["common_control_id"],
            "PRI-02"
        );
    }

    // Now the superset requirement's own evidence arrives and passes.
    {
        let conn = db.lock();
        let now = now_iso();
        conn.execute(
            "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
             VALUES ('ev-1', 'org-1', 'ent-1', NULL, '1.0.0', 'test.platform', 'consent_record', 'org:ent-1', 'Consent', 'complete', NULL, '{}', '{\"consent_withdrawal_easy\": true}', 'h', NULL, ?1, ?1)",
            [&now],
        )
        .unwrap();
    }
    evaluate_controls_for_tenant(
        &db,
        &scope,
        &registry,
        &executor,
        &hooks,
        "test-actor",
        None,
        None,
    )
    .await
    .unwrap();
    let conn = db.lock();
    assert_eq!(finding_status(&conn, "DPDP", "DPDP-08"), "pass");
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
    let bytes = to_bytes(resp.into_body(), 10 * 1024 * 1024).await.unwrap();
    let mut value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let (Some(token), Some(obj)) = (cookie_token, value.as_object_mut()) {
        obj.entry("access_token".to_string())
            .or_insert(Value::String(token));
    }
    value
}

#[tokio::test]
async fn common_control_api_list_detail_posture_and_overview() {
    let temp = tempfile::tempdir().unwrap();
    let mut settings = Settings::for_test(temp.path());
    settings.plugins_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let state = AppState::initialize(settings, None).unwrap();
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
                        "org_name": "Acme",
                        "entity_name": "Acme India",
                        "industry": "SaaS",
                        "admin_email": "admin@acme.in",
                        "admin_name": "Admin",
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
    let auth = format!("Bearer {token}");

    // Unauthenticated requests are rejected.
    let denied = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/common-controls")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

    let list = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/common-controls")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list.status(), StatusCode::OK);
    let list = body_json(list).await;
    assert_eq!(list["common_controls"].as_array().unwrap().len(), 211);
    assert_eq!(list["coverage"]["mappings"], 985);
    assert_eq!(list["coverage"]["mapped_controls"], 985);
    assert_eq!(list["coverage"]["total_controls"], 986);
    assert_eq!(list["posture"]["total"], 211);
    let pri02 = list["common_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "PRI-02")
        .unwrap();
    assert_eq!(pri02["definition_status"], "active");
    assert_eq!(pri02["status"], "unknown");
    assert_eq!(pri02["mapped_control_count"], 10);
    assert_eq!(pri02["covers_count"], 10);
    assert_eq!(pri02["mapped_controls"].as_array().unwrap().len(), 10);

    let detail = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/common-controls/PRI-02")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail.status(), StatusCode::OK);
    let detail = body_json(detail).await;
    assert_eq!(detail["mapped_controls"].as_array().unwrap().len(), 10);
    assert!(
        detail["mapped_controls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["title"].is_string())
    );

    // Legacy ids resolve to the current definition.
    let legacy = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/common-controls/CC-01")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(legacy.status(), StatusCode::OK);
    assert_eq!(body_json(legacy).await["common_control"]["id"], "IAM-07");

    let posture = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/common-controls/posture")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(posture.status(), StatusCode::OK);
    let posture = body_json(posture).await;
    assert_eq!(posture["frameworks"].as_array().unwrap().len(), 8);
    let dpdp = posture["frameworks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["framework"] == "DPDP")
        .unwrap();
    assert_eq!(dpdp["total_controls"], 78);
    assert_eq!(dpdp["mapped_controls"], 78);

    // One upload against the common control, through the public API.
    let created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/evidence/manual")
                .header(header::AUTHORIZATION, &auth)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "common_control_id": "PRI-02",
                        "title": "Consent flow evidence",
                        "document_ref": "doc://consent",
                        "attestation": "I attest the consent flow evidence is current.",
                        "expires_at": (chrono::Utc::now() + chrono::Duration::days(180)).to_rfc3339()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(body_json(created).await["common_control_id"], "PRI-02");

    let detail = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/common-controls/PRI-02")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let detail = body_json(detail).await;
    assert_eq!(detail["common_control"]["status"], "pass");
    let dpdp07 = detail["mapped_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["control_id"] == "DPDP-07")
        .unwrap();
    assert_eq!(dpdp07["finding_status"], "pass");

    let overview = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/overview")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(overview.status(), StatusCode::OK);
    let overview = body_json(overview).await;
    assert_eq!(overview["common_control_posture"]["total"], 211);
    assert_eq!(overview["common_control_posture"]["pass_count"], 1);
    assert_eq!(overview["common_control_posture"]["mapped_controls"], 985);
}
