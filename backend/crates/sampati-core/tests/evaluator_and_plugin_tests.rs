use std::collections::HashMap;
use std::path::Path;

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
        source_plugin_id: "unit.platform".to_string(),
        evidence_type: "unit.identity_mfa".to_string(),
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
        "unit.identity_mfa",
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
        "unit.identity_mfa".to_string(),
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
        "unit.identity_mfa".to_string(),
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
        "unit.identity_mfa".to_string(),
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

fn write_ephemeral_test_plugins(plugins_dir: &Path) {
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
description: "Ephemeral Node stdio test platform plugin."
provides_evidence_types:
  - "unit.identity_mfa"
  - "unit.storage_encryption"
  - "unit.audit_logging"
config_schema:
  - name: "org_slug"
    label: "Workspace Slug"
    type: "string"
    required: true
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
        mkRec("unit.identity_mfa", `${slug}:u1`, "User 1", { mfa_enabled: true }),
        mkRec("unit.identity_mfa", `${slug}:u2`, "User 2", { mfa_enabled: false }),
        mkRec("unit.storage_encryption", `${slug}:b1`, "Bucket 1", { encrypted_at_rest: true, public_access: false }),
        mkRec("unit.audit_logging", `${slug}:logs`, "Audit Stream", { enabled: true, retention_days: 180 }),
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
    title: "Enforce MFA on users"
    description: "Every account must enable MFA."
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
    title: "Encrypt buckets"
    description: "Buckets encrypted and non-public."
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
        - field: "public_access"
          op: "eq"
          value: false
    remediation: "Enable encryption."
  - schema_version: "1.0.0"
    control_id: "UNIT-003"
    framework: "UNIT-BASE"
    framework_version: "1.0.0"
    title: "Subprocess audit retention"
    description: "Subprocess check on audit retention days."
    category: "logging"
    severity: "high"
    requires: ["unit.audit_logging"]
    max_evidence_age_hours: 168
    rule:
      engine: "subprocess"
      check_function: "checkAuditRetention"
    remediation: "Set retention to 180+ days."
  - schema_version: "1.0.0"
    control_id: "UNIT-004"
    framework: "UNIT-BASE"
    framework_version: "1.0.0"
    title: "Incident response policy upload"
    description: "Manual policy evidence."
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

#[tokio::test]
async fn test_node_subprocess_plugins_end_to_end() {
    let temp = tempfile::tempdir().unwrap();
    let plugins_dir = temp.path();
    write_ephemeral_test_plugins(plugins_dir);

    let registry = discover_plugins(plugins_dir);
    assert!(
        registry.load_errors.is_empty(),
        "Unexpected plugin load errors: {:?}",
        registry.load_errors
    );
    assert!(registry.platform_plugins.contains_key("unit.platform"));
    assert!(registry.compliance_plugins.contains_key("unit.compliance"));

    let platform = &registry.platform_plugins["unit.platform"];
    let executor = SubprocessPluginExecutor::default();
    let mut cfg = sampati_core::contracts::MapValue::new();
    cfg.insert("org_slug".to_string(), json!("org-in"));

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
        ).unwrap();
        conn.execute(
            "INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at) VALUES ('ent-1', 'org-1', 'Entity IN', 'entity-in', 'Tech', 'IN', ?1, ?1)",
            [&now],
        ).unwrap();
        let sync = reconcile_compliance_plugins(&conn, &registry).unwrap();
        assert_eq!(sync.synced_controls, 4);

        for rec in &batch.records {
            let raw_json = serde_json::to_string(&rec.raw).unwrap();
            let norm_json = serde_json::to_string(&rec.normalized).unwrap();
            conn.execute(
                "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
                 VALUES (?1, 'org-1', 'ent-1', NULL, '1.0.0', 'unit.platform', ?2, ?3, ?4, 'complete', NULL, ?5, ?6, 'h', NULL, ?7, ?7)",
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
        Some("UNIT-BASE"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(summary.evaluated_controls, 4);
    assert!(summary.pass_count >= 1);
    assert!(summary.fail_count >= 1);
    assert!(summary.unknown_count >= 1); // UNIT-004 manual control has no upload yet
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
