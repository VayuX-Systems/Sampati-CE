use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use chrono::{Duration, Utc};
use flate2::read::ZlibDecoder;
use sampati_core::contracts::{
    ControlDefinition, EvaluationStatus, LegalCitation, ManualEvidenceSpec, RuleClause, RuleEngine,
    RuleSpec, Severity,
};
use sampati_core::core::exporters::{
    EvidenceReferenceKind, build_audit_report_data, generate_export, neutralize_csv_cell,
};
use sampati_core::core::extensions::NoopExtensionHooks;
use sampati_core::core::pdf_report::{normalize_pdf_text, render_pdf_report};
use sampati_core::core::pipeline::evaluate_controls_for_tenant;
use sampati_core::core::plugin_loader::{
    PluginExecutor, SubprocessPluginExecutor, discover_plugins, reconcile_compliance_plugins,
};
use sampati_core::core::rule_evaluator::evaluate_control;
use sampati_core::db::{Database, EvidenceRow, ManualEvidenceRow, TenantScope, now_iso};
use serde_json::json;
use sha2::{Digest, Sha256};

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
            sampati_core::db::compat::params![&now],
        ).unwrap();
        conn.execute(
            "INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at) VALUES ('ent-1', 'org-1', 'Entity IN', 'entity-in', 'Tech', 'IN', ?1, ?1)",
            sampati_core::db::compat::params![&now],
        ).unwrap();
        let sync = reconcile_compliance_plugins(&conn, &registry).unwrap();
        assert_eq!(sync.synced_controls, 4);

        for rec in &batch.records {
            let raw_json = serde_json::to_string(&rec.raw).unwrap();
            let norm_json = serde_json::to_string(&rec.normalized).unwrap();
            conn.execute(
                "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
                 VALUES (?1, 'org-1', 'ent-1', NULL, '1.0.0', 'unit.platform', ?2, ?3, ?4, 'complete', NULL, ?5, ?6, 'h', NULL, ?7, ?7)",
                sampati_core::db::compat::params![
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
    conn.execute("INSERT INTO organizations (id, name, slug, plan, edition, created_at, updated_at) VALUES ('o1', 'O', 'o', 'community', 'ce', ?1, ?1)", sampati_core::db::compat::params![&now]).unwrap();
    conn.execute("INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at) VALUES ('e1', 'o1', 'E', 'e', 'Tech', 'IN', ?1, ?1)", sampati_core::db::compat::params![&now]).unwrap();
    conn.execute(
        "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen, created_at, updated_at)
         VALUES ('f1', 'o1', 'e1', 'REF', '1.0', 'C1', '=HYPERLINK(\"http://evil\")', 'high', 'r1', 'fail', 'bad', 'fix', '[]', '{}', NULL, '+formula', ?1, ?1, ?1, ?1)",
        sampati_core::db::compat::params![&now],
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

fn seed_export_fixture(conn: &sampati_core::db::compat::Connection) -> (TenantScope, TenantScope) {
    let now = Utc::now();
    let now_s = now.to_rfc3339();
    let past_s = (now - Duration::days(3)).to_rfc3339();
    let future_s = (now + Duration::days(90)).to_rfc3339();

    conn.execute(
        "INSERT INTO organizations (id, name, slug, plan, edition, created_at, updated_at)
         VALUES ('o1', 'Acme India Pvt Ltd', 'acme-in', 'community', 'ce', ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at)
         VALUES ('e1', 'o1', 'Acme Bengaluru', 'acme-blr', 'FinTech', 'IN', ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO organizations (id, name, slug, plan, edition, created_at, updated_at)
         VALUES ('o2', 'Other Tenant Ltd', 'other-co', 'community', 'ce', ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at)
         VALUES ('e2', 'o2', 'Other Entity', 'other-ent', 'SaaS', 'IN', ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, created_at, updated_at)
         VALUES ('u1', 'o1', 'e1', 'priya@acme.in', 'Priya Nair', 'hash', 'admin', 1, ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();

    // Controls: 3 in DPDP (2 evaluated, 1 unevaluated), 1 in ISO (must be excluded by DPDP filter)
    let dpdp_cite =
        json!([{"source": "DPDP Act 2023", "clause": "Section 8(5)", "excerpt": "Security safeguards"}])
            .to_string();
    let iso_cite = json!([{"source": "ISO 27001", "clause": "A.5.1"}]).to_string();
    for (id, fw, ver, cid, title, sev, cites) in [
        (
            "c-dpdp-1",
            "DPDP",
            "2023",
            "DPDP-01",
            "MFA enforced",
            "high",
            dpdp_cite.as_str(),
        ),
        (
            "c-dpdp-2",
            "DPDP",
            "2023",
            "DPDP-02",
            "Policy attested",
            "medium",
            dpdp_cite.as_str(),
        ),
        (
            "c-dpdp-3",
            "DPDP",
            "2023",
            "DPDP-03",
            "Breach drill",
            "low",
            dpdp_cite.as_str(),
        ),
        (
            "c-iso-1",
            "ISO27001",
            "2022",
            "ISO-01",
            "InfoSec policy",
            "high",
            iso_cite.as_str(),
        ),
    ] {
        conn.execute(
            "INSERT INTO controls (id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint, created_at, updated_at)
             VALUES (?1, 'pack', ?4, ?2, ?3, ?5, 'desc', 'cat', ?6, '[]', 168, '{}', NULL, ?7, 'Fix it', 'admin', ?8, ?8)",
            sampati_core::db::compat::params![id, fw, ver, cid, title, sev, cites, &now_s],
        )
        .unwrap();
    }

    // Collected evidence in o1/e1 and o2/e2
    conn.execute(
        "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
         VALUES ('ev-col-1', 'o1', 'e1', NULL, '1.0.0', 'platform.aws', 'aws.iam_mfa', 'arn:aws:iam::1:user/a', 'user-a', 'complete', NULL, '{}', '{}', 'hash-col-1', NULL, ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
         VALUES ('ev-other-tenant', 'o2', 'e2', NULL, '1.0.0', 'platform.aws', 'aws.iam_mfa', 'arn:aws:iam::2:user/b', 'user-b', 'complete', NULL, '{}', '{}', 'hash-secret-o2', NULL, ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();

    // Manual evidence: one valid, one expired
    conn.execute(
        "INSERT INTO manual_evidence_uploads (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at)
         VALUES ('man-valid', 'o1', 'e1', 'DPDP-02', 'Security Policy 2026', 'docs/sec-2026.pdf', 'pdf', 'Approved', 'hash-man-valid', 'priya@acme.in', ?1, NULL, 'sec-2026.pdf', 'application/pdf', 1024, ?2)",
        sampati_core::db::compat::params![&future_s, &now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO manual_evidence_uploads (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at)
         VALUES ('man-expired', 'o1', 'e1', 'DPDP-02', 'Old Policy 2024', 'docs/sec-2024.pdf', 'pdf', 'Expired', 'hash-man-expired', 'priya@acme.in', ?1, NULL, 'sec-2024.pdf', 'application/pdf', 512, ?2)",
        sampati_core::db::compat::params![&past_s, &now_s],
    )
    .unwrap();

    // Findings in o1/e1:
    // DPDP-01 -> pass (collected ev-col-1 + missing ev-missing + cross-tenant ev-other-tenant)
    // DPDP-02 -> fail (manual:man-valid + manual:man-expired + shared ev-col-1 to test deduplication)
    // ISO-01  -> pass (different framework)
    // Plus a finding in o2/e2 (different tenant)
    conn.execute(
        "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen, created_at, updated_at)
         VALUES ('f-dpdp-1', 'o1', 'e1', 'DPDP', '2023', 'DPDP-01', 'MFA enforced', 'high', 'arn:aws:iam::1:user/a', 'pass', 'All users have MFA', 'Keep MFA on', '[\"ev-col-1\",\"ev-missing\",\"ev-other-tenant\"]', '{}', 'u1', 'Verified', ?1, ?1, ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen, created_at, updated_at)
         VALUES ('f-dpdp-2', 'o1', 'e1', 'DPDP', '2023', 'DPDP-02', 'Policy attested', 'medium', 'org:e1', 'fail', 'Renewal overdue', 'Renew policy', '[\"manual:man-valid\",\"manual:man-expired\",\"ev-col-1\"]', '{}', NULL, '', ?1, ?1, ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen, created_at, updated_at)
         VALUES ('f-iso-1', 'o1', 'e1', 'ISO27001', '2022', 'ISO-01', 'InfoSec policy', 'high', 'org:e1', 'pass', 'Policy valid', 'Maintain', '[]', '{}', NULL, '', ?1, ?1, ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen, created_at, updated_at)
         VALUES ('f-o2-1', 'o2', 'e2', 'DPDP', '2023', 'DPDP-01', 'MFA enforced', 'high', 'arn:aws:iam::2:user/b', 'pass', 'Other tenant', 'None', '[\"ev-other-tenant\"]', '{}', NULL, '', ?1, ?1, ?1, ?1)",
        sampati_core::db::compat::params![&now_s],
    )
    .unwrap();

    (
        TenantScope {
            org_id: "o1".to_string(),
            entity_id: "e1".to_string(),
        },
        TenantScope {
            org_id: "o2".to_string(),
            entity_id: "e2".to_string(),
        },
    )
}

#[test]
fn test_audit_report_data_assembly_and_evidence_resolution() {
    let db = Database::open_in_memory().unwrap();
    let conn = db.lock();
    let (scope_o1, _scope_o2) = seed_export_fixture(&conn);

    let report =
        build_audit_report_data(&conn, &scope_o1, "priya@acme.in", Some("DPDP"), None).unwrap();

    // Metadata & framework summary
    assert_eq!(report.metadata.organization_name, "Acme India Pvt Ltd");
    assert_eq!(report.metadata.entity_name, "Acme Bengaluru");
    assert_eq!(report.metadata.framework.as_deref(), Some("DPDP"));
    assert_eq!(report.metadata.framework_version.as_deref(), Some("2023"));
    assert_eq!(report.framework_summaries.len(), 1);
    assert_eq!(report.total_controls, 3);
    assert_eq!(report.passing_controls, 1);
    assert_eq!(report.framework_summaries[0].fail_count, 1);
    assert_eq!(report.framework_summaries[0].unknown_count, 1);

    // Framework & tenant isolation: 2 evaluated DPDP findings + 1 unevaluated DPDP-03 = 3 rows
    assert_eq!(report.rows.len(), 3);
    assert!(report.rows.iter().all(|r| r.finding.framework == "DPDP"));
    assert!(report.rows.iter().all(|r| r.finding.org_id == "o1"));

    // Owner, citations, collected + missing + cross-tenant evidence
    let row1 = report
        .rows
        .iter()
        .find(|r| r.finding.control_id == "DPDP-01")
        .unwrap();
    assert!(!row1.is_unevaluated);
    assert_eq!(row1.owner_name.as_deref(), Some("Priya Nair"));
    assert_eq!(row1.citations.len(), 1);
    assert_eq!(row1.citations[0].source, "DPDP Act 2023");
    assert_eq!(row1.citations[0].clause, "Section 8(5)");
    assert_eq!(row1.evidence_references.len(), 3);
    assert_eq!(
        row1.evidence_references[0].kind,
        EvidenceReferenceKind::Collected
    );
    assert_eq!(
        row1.evidence_references[0].content_hash.as_deref(),
        Some("hash-col-1")
    );
    assert_eq!(row1.evidence_references[0].source, "platform.aws");
    assert_eq!(
        row1.evidence_references[1].kind,
        EvidenceReferenceKind::Unresolved
    );
    assert_eq!(row1.evidence_references[1].reference_id, "ev-missing");
    // Cross-tenant evidence ID must NOT resolve across org/entity boundary
    assert_eq!(
        row1.evidence_references[2].kind,
        EvidenceReferenceKind::Unresolved
    );
    assert_eq!(row1.evidence_references[2].content_hash, None);

    // Manual evidence (valid + expired)
    let row2 = report
        .rows
        .iter()
        .find(|r| r.finding.control_id == "DPDP-02")
        .unwrap();
    let valid_man = row2
        .evidence_references
        .iter()
        .find(|e| e.reference_id == "manual:man-valid")
        .unwrap();
    assert_eq!(valid_man.kind, EvidenceReferenceKind::Manual);
    assert!(!valid_man.expired);
    assert_eq!(valid_man.collection_status, "valid");
    assert_eq!(valid_man.content_hash.as_deref(), Some("hash-man-valid"));
    assert_eq!(valid_man.source, "docs/sec-2026.pdf");

    let exp_man = row2
        .evidence_references
        .iter()
        .find(|e| e.reference_id == "manual:man-expired")
        .unwrap();
    assert_eq!(exp_man.kind, EvidenceReferenceKind::Manual);
    assert!(exp_man.expired);
    assert_eq!(exp_man.collection_status, "expired");
    assert_eq!(exp_man.content_hash.as_deref(), Some("hash-man-expired"));

    // Unevaluated control synthesized as unknown
    let row3 = report
        .rows
        .iter()
        .find(|r| r.finding.control_id == "DPDP-03")
        .unwrap();
    assert!(row3.is_unevaluated);
    assert_eq!(row3.finding.status, "unknown");
    assert!(row3.evidence_references.is_empty());

    // Deduplicated evidence appendix: ev-col-1 referenced twice appears once (5 unique refs total)
    assert_eq!(report.evidence_appendix.len(), 5);
    assert_eq!(
        report
            .evidence_appendix
            .iter()
            .filter(|e| e.reference_id == "ev-col-1")
            .count(),
        1
    );
}

#[test]
fn test_audit_report_status_filtering_and_unevaluated_controls() {
    let db = Database::open_in_memory().unwrap();
    let conn = db.lock();
    let (scope_o1, _) = seed_export_fixture(&conn);

    // Filtering by pass excludes unevaluated controls
    let pass_report = build_audit_report_data(
        &conn,
        &scope_o1,
        "priya@acme.in",
        Some("DPDP"),
        Some("pass"),
    )
    .unwrap();
    assert_eq!(pass_report.rows.len(), 1);
    assert_eq!(pass_report.rows[0].finding.control_id, "DPDP-01");
    assert!(!pass_report.rows[0].is_unevaluated);

    // Filtering by fail excludes unevaluated controls
    let fail_report = build_audit_report_data(
        &conn,
        &scope_o1,
        "priya@acme.in",
        Some("DPDP"),
        Some("fail"),
    )
    .unwrap();
    assert_eq!(fail_report.rows.len(), 1);
    assert_eq!(fail_report.rows[0].finding.control_id, "DPDP-02");

    // Filtering by unknown includes ONLY unevaluated DPDP-03 (not pass DPDP-01 or fail DPDP-02)
    let unk_report = build_audit_report_data(
        &conn,
        &scope_o1,
        "priya@acme.in",
        Some("DPDP"),
        Some("unknown"),
    )
    .unwrap();
    assert_eq!(unk_report.rows.len(), 1);
    assert_eq!(unk_report.rows[0].finding.control_id, "DPDP-03");
    assert!(unk_report.rows[0].is_unevaluated);

    // Export row_count matches filtered rows
    let exp_pass = generate_export(
        &conn,
        &scope_o1,
        "priya@acme.in",
        "csv",
        Some("DPDP"),
        Some("pass"),
    )
    .unwrap();
    assert_eq!(exp_pass.row_count, 1);

    let exp_all =
        generate_export(&conn, &scope_o1, "priya@acme.in", "csv", Some("DPDP"), None).unwrap();
    assert_eq!(exp_all.row_count, 3);

    // JSON export preserves backward compatibility: evaluated findings only (no synthesized rows)
    let exp_json = generate_export(
        &conn,
        &scope_o1,
        "priya@acme.in",
        "json",
        Some("DPDP"),
        None,
    )
    .unwrap();
    assert_eq!(exp_json.row_count, 2);
    let parsed: serde_json::Value = serde_json::from_str(&exp_json.content).unwrap();
    assert_eq!(parsed["count"], 2);
    assert_eq!(parsed["findings"].as_array().unwrap().len(), 2);
}

#[test]
fn test_enriched_csv_columns_and_formula_neutralization_on_new_fields() {
    let db = Database::open_in_memory().unwrap();
    let conn = db.lock();
    let (scope_o1, _) = seed_export_fixture(&conn);

    // Inject formula-like strings into user full_name and control citation
    conn.execute(
        "UPDATE users SET full_name = '=HYPERLINK(\"http://evil\")' WHERE id = 'u1'",
        [],
    )
    .unwrap();
    let evil_cite = json!([{"source": "@EVIL_SOURCE", "clause": "Sec 1"}]).to_string();
    conn.execute(
        "UPDATE controls SET citations = ?1 WHERE control_id = 'DPDP-01'",
        sampati_core::db::compat::params![&evil_cite],
    )
    .unwrap();

    let exp =
        generate_export(&conn, &scope_o1, "priya@acme.in", "csv", Some("DPDP"), None).unwrap();
    assert_eq!(exp.row_count, 3);

    let mut rdr = csv::Reader::from_reader(exp.content.as_bytes());
    let headers: Vec<String> = rdr.headers().unwrap().iter().map(str::to_string).collect();
    assert_eq!(
        headers,
        vec![
            "finding_id",
            "framework",
            "framework_version",
            "control_id",
            "control_title",
            "severity",
            "resource_id",
            "status",
            "reason",
            "remediation",
            "owner_user_id",
            "triage_note",
            "first_seen",
            "last_seen",
            "evidence_ids",
            "owner_name",
            "citations",
            "evidence_hashes",
            "evidence_refs",
        ]
    );

    let records: Vec<csv::StringRecord> = rdr.records().map(|r| r.unwrap()).collect();
    assert_eq!(records.len() as i64, exp.row_count);

    let dpdp1 = records.iter().find(|r| &r[3] == "DPDP-01").unwrap();
    // Newly added columns must be formula-neutralized and contain resolved hashes/refs
    assert!(dpdp1[15].starts_with("'=HYPERLINK"));
    assert!(dpdp1[16].starts_with("'@EVIL_SOURCE"));
    assert!(dpdp1[17].contains("ev-col-1=hash-col-1"));
    assert!(dpdp1[17].contains("ev-missing=missing"));
    assert!(dpdp1[18].contains("collected:aws.iam_mfa"));
    assert!(dpdp1[18].contains("ev-missing (unresolved:missing)"));

    let dpdp2 = records.iter().find(|r| &r[3] == "DPDP-02").unwrap();
    assert!(dpdp2[17].contains("manual:man-valid=hash-man-valid"));
    assert!(dpdp2[17].contains("manual:man-expired=hash-man-expired"));
    assert!(dpdp2[18].contains("status=expired"));
}

fn extract_pdf_stream_text(pdf_bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut pos = 0usize;
    let start_marker = b"stream\n";
    let end_marker = b"\nendstream";
    while let Some(s_rel) = pdf_bytes[pos..]
        .windows(start_marker.len())
        .position(|w| w == start_marker)
    {
        let stream_start = pos + s_rel + start_marker.len();
        if let Some(e_rel) = pdf_bytes[stream_start..]
            .windows(end_marker.len())
            .position(|w| w == end_marker)
        {
            let compressed = &pdf_bytes[stream_start..stream_start + e_rel];
            let mut decoder = ZlibDecoder::new(compressed);
            let mut text = String::new();
            if decoder.read_to_string(&mut text).is_ok() {
                out.push_str(&text);
                out.push('\n');
            }
            pos = stream_start + e_rel + end_marker.len();
        } else {
            break;
        }
    }
    out
}

#[test]
fn test_pdf_generation_structure_multipage_wrapping_and_evidence() {
    let db = Database::open_in_memory().unwrap();
    let conn = db.lock();
    let (scope_o1, _) = seed_export_fixture(&conn);
    let now_s = Utc::now().to_rfc3339();

    // Add 24 extra controls with long wrapping descriptions/remediations to force multi-page layout
    for i in 4..=27 {
        let cid = format!("DPDP-{i:02}");
        let long_rem = format!(
            "Implement deterministic control safeguard {i} across every production cluster, verify encryption at rest and in transit, and retain immutable audit artifacts for 365 days."
        );
        conn.execute(
            "INSERT INTO controls (id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint, created_at, updated_at)
             VALUES (?1, 'pack', ?2, 'DPDP', '2023', ?3, 'desc', 'cat', 'medium', '[]', 168, '{}', NULL, '[{\"source\":\"DPDP Act 2023\",\"clause\":\"Sec 8\"}]', ?4, 'admin', ?5, ?5)",
            sampati_core::db::compat::params![format!("c-dpdp-{i}"), cid, format!("Safeguard control {i} with extended title text"), long_rem, &now_s],
        )
        .unwrap();
    }

    let report =
        build_audit_report_data(&conn, &scope_o1, "priya@acme.in", Some("DPDP"), None).unwrap();
    let rendered = render_pdf_report(&report, "report-test-123456").unwrap();

    assert!(rendered.bytes.starts_with(b"%PDF-1.4\n"));
    assert!(rendered.bytes.ends_with(b"%%EOF\n"));
    assert!(rendered.page_count >= 2, "expected multi-page PDF");
    assert_eq!(rendered.normalized_char_count, 0);

    let raw_pdf = String::from_utf8_lossy(&rendered.bytes);
    assert!(raw_pdf.contains(&format!("/Count {}", rendered.page_count)));
    assert!(raw_pdf.contains("xref\n"));
    assert!(raw_pdf.contains("trailer\n"));

    let stream_text = extract_pdf_stream_text(&rendered.bytes);
    assert!(stream_text.contains("Compliance Audit Report"));
    assert!(stream_text.contains("Acme India Pvt Ltd"));
    assert!(stream_text.contains("DPDP v2023"));
    assert!(stream_text.contains("Executive Summary"));
    assert!(stream_text.contains("Control Assessment Details"));
    assert!(stream_text.contains("Evidence Reference Appendix"));
    assert!(stream_text.contains("DPDP-01"));
    assert!(stream_text.contains("DPDP-27"));
    assert!(stream_text.contains("hash-col-1"));
    assert!(stream_text.contains("manual:man-expired"));
    assert!(stream_text.contains("ev-missing"));
    assert!(stream_text.contains(&format!("Page 1 of {}", rendered.page_count)));
    assert!(stream_text.contains(&format!(
        "Page {} of {}",
        rendered.page_count, rendered.page_count
    )));
    // Repeating table header must appear more than once across continuation pages
    assert!(stream_text.matches("Control / Status").count() >= 2);
}

#[test]
fn test_pdf_unicode_normalization_and_visible_notice() {
    let (norm, count) = normalize_pdf_text("₹500 — “सुरक्षा” → ok…");
    assert!(count > 0);
    assert!(norm.contains("INR 500"));
    assert!(norm.contains("- \""));
    assert!(norm.contains("-> ok..."));
    // Unsupported Devanagari characters are visibly marked with '?' rather than silently dropped
    assert!(norm.contains("??????"));

    let db = Database::open_in_memory().unwrap();
    let conn = db.lock();
    let (scope_o1, _) = seed_export_fixture(&conn);

    conn.execute(
        "UPDATE organizations SET name = 'सुरक्षा भारत — ₹100' WHERE id = 'o1'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE findings SET triage_note = '“Verified” → ok' WHERE id = 'f-dpdp-1'",
        [],
    )
    .unwrap();

    let report =
        build_audit_report_data(&conn, &scope_o1, "priya@acme.in", Some("DPDP"), None).unwrap();
    // Original UTF-8 is preserved in AuditReportData
    assert_eq!(report.metadata.organization_name, "सुरक्षा भारत — ₹100");

    // CSV preserves original UTF-8 text
    let csv_exp =
        generate_export(&conn, &scope_o1, "priya@acme.in", "csv", Some("DPDP"), None).unwrap();
    assert!(csv_exp.content.contains("“Verified” → ok"));

    // PDF normalizes unsupported glyphs and renders a visible normalization notice
    let rendered = render_pdf_report(&report, "report-unicode-1").unwrap();
    assert!(rendered.normalized_char_count > 0);
    let stream_text = extract_pdf_stream_text(&rendered.bytes);
    assert!(stream_text.contains("Text Normalization Notice:"));
    assert!(stream_text.contains("INR 100"));
}

#[test]
fn test_pdf_export_storage_checksum_isolation_and_empty_scope() {
    let db = Database::open_in_memory().unwrap();
    let conn = db.lock();
    let (scope_o1, _) = seed_export_fixture(&conn);

    let exp =
        generate_export(&conn, &scope_o1, "priya@acme.in", "pdf", Some("DPDP"), None).unwrap();
    assert_eq!(exp.format, "pdf");
    assert_eq!(exp.row_count, 3);

    // Base64 storage decodes to raw PDF matching stored SHA-256 checksum
    let decoded = BASE64_STANDARD.decode(&exp.content).unwrap();
    assert!(decoded.starts_with(b"%PDF-1.4\n"));
    assert!(decoded.ends_with(b"%%EOF\n"));
    let mut hasher = Sha256::new();
    hasher.update(&decoded);
    assert_eq!(hex::encode(hasher.finalize()), exp.checksum);

    // Framework & tenant isolation inside PDF text
    let stream_text = extract_pdf_stream_text(&decoded);
    assert!(stream_text.contains("DPDP-01"));
    assert!(!stream_text.contains("ISO-01"));
    assert!(!stream_text.contains("hash-secret-o2"));

    // Empty scope produces a valid PDF with row_count == 0
    let empty_exp = generate_export(
        &conn,
        &scope_o1,
        "priya@acme.in",
        "pdf",
        Some("DPDP"),
        Some("partial"),
    )
    .unwrap();
    assert_eq!(empty_exp.row_count, 0);
    let empty_decoded = BASE64_STANDARD.decode(&empty_exp.content).unwrap();
    assert!(empty_decoded.starts_with(b"%PDF-1.4\n"));
    let empty_text = extract_pdf_stream_text(&empty_decoded);
    assert!(
        empty_text.contains("No assessment rows match the selected framework or status scope.")
    );
}
