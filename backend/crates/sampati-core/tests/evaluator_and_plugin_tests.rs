use std::collections::HashMap;
use std::path::PathBuf;

use chrono::{Duration, Utc};
use sampati_core::contracts::{
    ControlDefinition, EvaluationStatus, LegalCitation, ManualEvidenceSpec, RuleClause, RuleEngine,
    RuleSpec, Severity,
};
use sampati_core::core::exporters::{generate_export, neutralize_csv_cell};
use sampati_core::core::extensions::NoopExtensionHooks;
use sampati_core::core::pipeline::evaluate_controls_for_tenant;
use sampati_core::core::plugin_loader::{
    PluginExecutor, SubprocessPluginExecutor, discover_plugins, reconcile_compliance_plugins,
};
use sampati_core::core::rule_evaluator::evaluate_control;
use sampati_core::db::{Database, EvidenceRow, ManualEvidenceRow, TenantScope, now_iso};
use serde_json::json;

fn make_yaml_control(id: &str, requires: &str, all_of: Vec<RuleClause>) -> ControlDefinition {
    ControlDefinition {
        schema_version: "1.0.0".to_string(),
        control_id: id.to_string(),
        framework: "TEST-FW".to_string(),
        framework_version: "1.0.0".to_string(),
        title: "Test Control".to_string(),
        description: "Test".to_string(),
        category: "identity".to_string(),
        severity: Severity::High,
        requires: vec![requires.to_string()],
        max_evidence_age_hours: 24,
        rule: RuleSpec {
            engine: RuleEngine::Yaml,
            quantifier: "all".to_string(),
            all_of,
            any_of: vec![],
            none_of: vec![],
            check_function: None,
            params: Default::default(),
        },
        manual_evidence: None,
        citations: vec![LegalCitation {
            source: "Test Act".to_string(),
            clause: "Sec 1".to_string(),
            excerpt: "Excerpt".to_string(),
            url: None,
            reviewed_by: None,
            reviewed_at: None,
        }],
        remediation: "Fix it".to_string(),
        owner_role_hint: "admin".to_string(),
    }
}

fn make_evidence(
    resource_id: &str,
    status: &str,
    collected_at: chrono::DateTime<Utc>,
    normalized: serde_json::Value,
) -> EvidenceRow {
    EvidenceRow {
        id: format!("ev-{resource_id}"),
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
        plugin_instance_id: Some("inst-1".to_string()),
        schema_version: "1.0.0".to_string(),
        source_plugin_id: "ref.mock_platform".to_string(),
        evidence_type: "ref.identity_mfa".to_string(),
        resource_id: resource_id.to_string(),
        resource_name: resource_id.to_string(),
        collection_status: status.to_string(),
        collection_error: if status == "complete" {
            None
        } else {
            Some("Upstream error".to_string())
        },
        raw: json!({}),
        normalized,
        content_hash: "hash".to_string(),
        supersedes_id: None,
        collected_at,
    }
}

#[tokio::test]
async fn test_deterministic_rule_evaluator_never_defaults_missing_stale_partial_to_pass() {
    let scope = TenantScope {
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
    };
    let executor = SubprocessPluginExecutor::default();
    let now = Utc::now();

    let ctrl = make_yaml_control(
        "C-1",
        "ref.identity_mfa",
        vec![
            RuleClause {
                field: "normalized.mfa_enabled".to_string(),
                op: "eq".to_string(),
                value: Some(json!(true)),
                description: None,
            },
            RuleClause {
                field: "normalized.retention_days".to_string(),
                op: "gte".to_string(),
                value: Some(json!(180)),
                description: None,
            },
            RuleClause {
                field: "normalized.auth_method".to_string(),
                op: "in".to_string(),
                value: Some(json!(["totp", "webauthn"])),
                description: None,
            },
            RuleClause {
                field: "normalized.email".to_string(),
                op: "regex".to_string(),
                value: Some(json!("^.+@acme\\.in$")),
                description: None,
            },
        ],
    );

    // 1. Missing evidence -> MUST be unknown
    let empty_ev = HashMap::new();
    let res = evaluate_control(&ctrl, &scope, &empty_ev, &[], None, &executor, now).await;
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].status, EvaluationStatus::Unknown);

    // 2. Partial collection status -> MUST be unknown even if fields match passing rule
    let partial_ev = HashMap::from([(
        "ref.identity_mfa".to_string(),
        vec![make_evidence(
            "u-partial",
            "partial",
            now,
            json!({"mfa_enabled": true, "retention_days": 365, "auth_method": "totp", "email": "a@acme.in"}),
        )],
    )]);
    let res = evaluate_control(&ctrl, &scope, &partial_ev, &[], None, &executor, now).await;
    assert_eq!(res[0].status, EvaluationStatus::Unknown);

    // 3. Stale evidence (>24h old) -> MUST be unknown
    let stale_ev = HashMap::from([(
        "ref.identity_mfa".to_string(),
        vec![make_evidence(
            "u-stale",
            "complete",
            now - Duration::hours(48),
            json!({"mfa_enabled": true, "retention_days": 365, "auth_method": "totp", "email": "a@acme.in"}),
        )],
    )]);
    let res = evaluate_control(&ctrl, &scope, &stale_ev, &[], None, &executor, now).await;
    assert_eq!(res[0].status, EvaluationStatus::Unknown);

    // 4. Fresh & complete -> evaluates Pass / Fail accurately
    let live_ev = HashMap::from([(
        "ref.identity_mfa".to_string(),
        vec![
            make_evidence(
                "u-pass",
                "complete",
                now,
                json!({"mfa_enabled": true, "retention_days": 180, "auth_method": "totp", "email": "ciso@acme.in"}),
            ),
            make_evidence(
                "u-fail",
                "complete",
                now,
                json!({"mfa_enabled": false, "retention_days": 90, "auth_method": "sms", "email": "bad"}),
            ),
        ],
    )]);
    let res = evaluate_control(&ctrl, &scope, &live_ev, &[], None, &executor, now).await;
    assert_eq!(res[0].status, EvaluationStatus::Pass);
    assert_eq!(res[1].status, EvaluationStatus::Fail);
}

#[tokio::test]
async fn test_manual_control_expiry_and_submission() {
    let scope = TenantScope {
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
    };
    let executor = SubprocessPluginExecutor::default();
    let now = Utc::now();

    let mut ctrl = make_yaml_control("MAN-1", "manual", vec![]);
    ctrl.requires = vec![];
    ctrl.rule.engine = RuleEngine::Manual;
    ctrl.manual_evidence = Some(ManualEvidenceSpec {
        accepted_types: vec!["pdf".to_string()],
        guidance: "Upload signed policy".to_string(),
        review_interval_days: 365,
    });

    // No manual uploads -> unknown
    let res = evaluate_control(&ctrl, &scope, &HashMap::new(), &[], None, &executor, now).await;
    assert_eq!(res[0].status, EvaluationStatus::Unknown);

    // Expired upload -> unknown
    let expired = ManualEvidenceRow {
        id: "m1".to_string(),
        control_id: "MAN-1".to_string(),
        title: "IR Policy".to_string(),
        document_ref: "doc://1".to_string(),
        file_type: "pdf".to_string(),
        summary: "v1".to_string(),
        content_hash: "abc".to_string(),
        submitted_by: "admin@acme.in".to_string(),
        expires_at: Some(now - Duration::days(1)),
        storage_key: None,
        original_filename: None,
        mime_type: None,
        size_bytes: None,
        created_at: now - Duration::days(30),
    };
    let res = evaluate_control(
        &ctrl,
        &scope,
        &HashMap::new(),
        &[expired],
        None,
        &executor,
        now,
    )
    .await;
    assert_eq!(res[0].status, EvaluationStatus::Unknown);

    // Active upload -> pass
    let active = ManualEvidenceRow {
        id: "m2".to_string(),
        control_id: "MAN-1".to_string(),
        title: "IR Policy 2026".to_string(),
        document_ref: "doc://2".to_string(),
        file_type: "pdf".to_string(),
        summary: "Signed".to_string(),
        content_hash: "def".to_string(),
        submitted_by: "admin@acme.in".to_string(),
        expires_at: Some(now + Duration::days(90)),
        storage_key: None,
        original_filename: None,
        mime_type: None,
        size_bytes: None,
        created_at: now,
    };
    let res = evaluate_control(
        &ctrl,
        &scope,
        &HashMap::new(),
        &[active],
        None,
        &executor,
        now,
    )
    .await;
    assert_eq!(res[0].status, EvaluationStatus::Pass);
}

#[tokio::test]
async fn test_node_subprocess_plugins_end_to_end() {
    let sdk_examples = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../sampati-sdk/examples")
        .canonicalize();
    let Ok(plugins_dir) = sdk_examples else {
        panic!("Expected sibling sampati-sdk/examples fixture plugins directory");
    };

    let registry = discover_plugins(&plugins_dir);
    assert!(
        registry.load_errors.is_empty(),
        "Unexpected plugin load errors: {:?}",
        registry.load_errors
    );
    assert!(registry.platform_plugins.contains_key("ref.mock_platform"));
    assert!(registry.compliance_plugins.contains_key("ref.baseline"));

    let platform = &registry.platform_plugins["ref.mock_platform"];
    let executor = SubprocessPluginExecutor::default();
    let mut cfg = sampati_core::contracts::MapValue::new();
    cfg.insert("org_slug".to_string(), json!("acme-in"));
    cfg.insert("api_mode".to_string(), json!("mixed"));
    cfg.insert("simulate_audit_retention_days".to_string(), json!(180));

    let ctx = sampati_core::contracts::CollectContext {
        instance_id: "inst-1".to_string(),
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
        config: cfg,
        secrets: HashMap::from([(
            "api_token".to_string(),
            "tok-super-secret-value".to_string(),
        )]),
    };

    let health = executor.health_check(platform, &ctx).await.unwrap();
    assert!(health.ok, "Health check failed: {}", health.message);

    let batch = executor.collect(platform, &ctx).await.unwrap();
    assert!(!batch.records.is_empty());

    // Now test REF-003 (RuleEngine::Subprocess TypeScript checkAuditRetention) end-to-end via DB + evaluate_controls_for_tenant
    let db = Database::open_in_memory().unwrap();
    let scope = TenantScope {
        org_id: "org-1".to_string(),
        entity_id: "ent-1".to_string(),
    };
    {
        let conn = db.lock();
        let now = now_iso();
        conn.execute(
            "INSERT INTO organizations (id, name, slug, plan, edition, created_at, updated_at) VALUES ('org-1', 'Acme', 'acme', 'community', 'ce', ?1, ?1)",
            [&now],
        ).unwrap();
        conn.execute(
            "INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at) VALUES ('ent-1', 'org-1', 'Acme IN', 'acme-in', 'Tech', 'IN', ?1, ?1)",
            [&now],
        ).unwrap();
        let sync = reconcile_compliance_plugins(&conn, &registry).unwrap();
        assert_eq!(sync.synced_controls, 4);

        for rec in &batch.records {
            let raw_json = serde_json::to_string(&rec.raw).unwrap();
            let norm_json = serde_json::to_string(&rec.normalized).unwrap();
            conn.execute(
                "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
                 VALUES (?1, 'org-1', 'ent-1', NULL, '1.0.0', 'ref.mock_platform', ?2, ?3, ?4, 'complete', NULL, ?5, ?6, 'h', NULL, ?7, ?7)",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    &rec.evidence_type,
                    &rec.resource_id,
                    &rec.resource_name,
                    &raw_json,
                    &norm_json,
                    &now
                ],
            ).unwrap();
        }
    }

    let hooks = NoopExtensionHooks;
    let summary = evaluate_controls_for_tenant(
        &db,
        &scope,
        &registry,
        &executor,
        &hooks,
        "test-actor",
        Some("REF-BASELINE"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(summary.evaluated_controls, 4);
    assert!(summary.pass_count >= 1);
    assert!(summary.fail_count >= 1);
    assert!(summary.unknown_count >= 1); // REF-004 manual control has no upload yet
}

#[test]
fn test_csv_formula_injection_neutralization() {
    assert_eq!(
        neutralize_csv_cell("=CMD|'/C calc'!A0"),
        "'=CMD|'/C calc'!A0"
    );
    assert_eq!(neutralize_csv_cell("+1+1"), "'+1+1");
    assert_eq!(neutralize_csv_cell("-2+3"), "'-2+3");
    assert_eq!(neutralize_csv_cell("@SUM(A1)"), "'@SUM(A1)");
    assert_eq!(neutralize_csv_cell("normal value"), "normal value");

    let db = Database::open_in_memory().unwrap();
    let conn = db.lock();
    let now = now_iso();
    conn.execute("INSERT INTO organizations (id, name, slug, plan, edition, created_at, updated_at) VALUES ('o1', 'O', 'o', 'community', 'ce', ?1, ?1)", [&now]).unwrap();
    conn.execute("INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at) VALUES ('e1', 'o1', 'E', 'e', 'Tech', 'IN', ?1, ?1)", [&now]).unwrap();
    conn.execute(
        "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen, created_at, updated_at)
         VALUES ('f1', 'o1', 'e1', 'REF', '1.0', 'C1', '=HYPERLINK(\"http://evil\")', 'high', 'r1', 'fail', 'bad', 'fix', '[]', '{}', NULL, '+formula', ?1, ?1, ?1, ?1)",
        [&now],
    ).unwrap();

    let scope = TenantScope {
        org_id: "o1".to_string(),
        entity_id: "e1".to_string(),
    };
    let exp = generate_export(&conn, &scope, "auditor", "csv", None, None).unwrap();
    assert!(exp.content.contains("'=HYPERLINK"));
    assert!(exp.content.contains("'+formula"));
    assert_eq!(exp.row_count, 1);
}
