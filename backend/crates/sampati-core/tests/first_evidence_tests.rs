// SPDX-License-Identifier: AGPL-3.0-or-later
//! Issue #123: bundled local collector, per-control guidance, checklist,
//! and unknown-never-failing evaluation.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Utc;
use sampati_core::contracts::{
    ControlDefinition, EvaluationStatus, ManualEvidenceSpec, RuleClause, RuleEngine, RuleSpec,
    Severity,
};
use sampati_core::core::first_evidence::{
    EvidenceRoute, build_checklist, collect_local_system, guidance_for_control,
    guidance_for_evidence_type,
};
use sampati_core::core::plugin_loader::SubprocessPluginExecutor;
use sampati_core::core::rule_evaluator::evaluate_control;
use sampati_core::db::{EvidenceRow, TenantScope};
use serde_json::json;

fn fixture_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "sampati-first-evidence-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn control(id: &str, requires: &str, engine: RuleEngine, field: &str) -> ControlDefinition {
    ControlDefinition {
        schema_version: "1.0.0".into(),
        control_id: id.into(),
        framework: "TEST-FW".into(),
        framework_version: "1.0.0".into(),
        title: "Test control".into(),
        description: "Test".into(),
        category: "general".into(),
        severity: Severity::Medium,
        requires: vec![requires.into()],
        max_evidence_age_hours: 168,
        rule: RuleSpec {
            engine: engine.clone(),
            quantifier: "all".into(),
            all_of: if engine == RuleEngine::Yaml {
                vec![RuleClause {
                    field: field.into(),
                    op: "eq".into(),
                    value: Some(json!(true)),
                    description: None,
                }]
            } else {
                vec![]
            },
            any_of: vec![],
            none_of: vec![],
            check_function: None,
            params: Default::default(),
        },
        manual_evidence: if engine == RuleEngine::Manual {
            Some(ManualEvidenceSpec {
                accepted_types: vec!["pdf".into()],
                guidance: "Upload the approved document.".into(),
                review_interval_days: 365,
            })
        } else {
            None
        },
        citations: vec![],
        remediation: "Fix it".into(),
        owner_role_hint: "admin".into(),
    }
}

#[test]
fn collector_asserts_only_detected_facts() {
    let root = fixture_root("detected");
    write(&root, "etc/hostname", "server-1\n");
    write(
        &root,
        "etc/os-release",
        "PRETTY_NAME=\"Debian GNU/Linux 12\"\nID=debian\nVERSION_ID=\"12\"\n",
    );
    write(&root, "proc/sys/kernel/osrelease", "6.1.0\n");
    write(&root, "etc/ufw/ufw.conf", "ENABLED=yes\n");
    write(
        &root,
        "etc/chrony/chrony.conf",
        "pool pool.ntp.org iburst\n",
    );
    write(
        &root,
        "etc/apt/apt.conf.d/20auto-upgrades",
        "APT::Periodic::Unattended-Upgrade \"1\";\n",
    );
    write(
        &root,
        "proc/mounts",
        "/dev/mapper/vg-root / ext4 rw 0 0\nproc /proc proc rw 0 0\n",
    );
    std::fs::create_dir_all(root.join("var/log/journal")).unwrap();

    let records = collect_local_system(&root);
    let by_type: HashMap<&str, _> = records
        .iter()
        .map(|r| (r.evidence_type.as_str(), r))
        .collect();
    assert_eq!(
        by_type["endpoint_config"].normalized["endpoint_firewall_enabled"],
        json!(true)
    );
    assert_eq!(
        by_type["endpoint_config"].normalized["os_name"],
        json!("Debian GNU/Linux 12")
    );
    assert_eq!(
        by_type["logging_config"].normalized["time_sync_configured"],
        json!(true)
    );
    assert_eq!(
        by_type["encryption_config"].normalized["encryption_at_rest"],
        json!(true)
    );
    // One host is not an enterprise register: no inventory-current claim.
    assert!(
        !by_type["asset_inventory"]
            .normalized
            .contains_key("hardware_inventory_current")
    );
    assert_eq!(
        by_type["asset_inventory"].normalized["scope"],
        json!("single_host")
    );
    for r in &records {
        assert_eq!(r.source_plugin_id, "bundled-local-system");
        assert!(r.raw.contains_key("detection_basis"));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn collector_omits_undetected_and_reports_explicit_disabled() {
    let root = fixture_root("bare");
    write(&root, "etc/hostname", "container-1\n");
    let records = collect_local_system(&root);
    let endpoint = records
        .iter()
        .find(|r| r.evidence_type == "endpoint_config")
        .unwrap();
    // Undetected in a container: omitted, never false.
    assert!(
        !endpoint
            .normalized
            .contains_key("endpoint_firewall_enabled")
    );
    assert!(!endpoint.normalized.contains_key("os_patching_current"));

    write(&root, "etc/ufw/ufw.conf", "ENABLED=no\n");
    let records = collect_local_system(&root);
    let endpoint = records
        .iter()
        .find(|r| r.evidence_type == "endpoint_config")
        .unwrap();
    assert_eq!(
        endpoint.normalized["endpoint_firewall_enabled"],
        json!(false),
        "explicitly disabled is a detected fact"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn missing_field_is_unknown_not_failing_and_detected_fact_passes() {
    let scope = TenantScope {
        org_id: "o1".into(),
        entity_id: "e1".into(),
    };
    let executor = SubprocessPluginExecutor::default();
    let ctrl = control(
        "TEST-1",
        "logging_config",
        RuleEngine::Yaml,
        "time_sync_configured",
    );
    let row = |normalized: serde_json::Value| EvidenceRow {
        id: "ev1".into(),
        org_id: "o1".into(),
        entity_id: "e1".into(),
        plugin_instance_id: None,
        schema_version: "1.0.0".into(),
        source_plugin_id: "bundled-local-system".into(),
        evidence_type: "logging_config".into(),
        resource_id: "host:server-1".into(),
        resource_name: "server-1".into(),
        collection_status: "complete".into(),
        collection_error: None,
        raw: json!({}),
        normalized,
        content_hash: "abc".into(),
        supersedes_id: None,
        collected_at: Utc::now(),
    };

    // Evidence present but field not detected: unknown, never fail.
    let mut ev = HashMap::new();
    ev.insert("logging_config".to_string(), vec![row(json!({}))]);
    let res = evaluate_control(&ctrl, &scope, &ev, &[], None, &executor, Utc::now()).await;
    assert_eq!(res[0].status, EvaluationStatus::Unknown);
    assert!(res[0].reason.contains("Not evaluated"));

    // Detected fact: real pass on day one.
    let mut ev = HashMap::new();
    ev.insert(
        "logging_config".to_string(),
        vec![row(json!({"time_sync_configured": true}))],
    );
    let res = evaluate_control(&ctrl, &scope, &ev, &[], None, &executor, Utc::now()).await;
    assert_eq!(res[0].status, EvaluationStatus::Pass);

    // Present but wrong value: fail.
    let mut ev = HashMap::new();
    ev.insert(
        "logging_config".to_string(),
        vec![row(json!({"time_sync_configured": false}))],
    );
    let res = evaluate_control(&ctrl, &scope, &ev, &[], None, &executor, Utc::now()).await;
    assert_eq!(res[0].status, EvaluationStatus::Fail);
}

#[test]
fn guidance_names_missing_type_route_and_fields() {
    let ctrl = control("TEST-2", "identity_config", RuleEngine::Yaml, "mfa_enabled");
    let g = guidance_for_control(&ctrl, &HashSet::new(), &HashSet::new());
    assert_eq!(g.missing.len(), 1);
    assert_eq!(g.missing[0].evidence_type, "identity_config");
    assert_eq!(g.missing[0].route, EvidenceRoute::Connector);
    assert!(g.missing[0].provider.contains("Google Workspace"));
    assert_eq!(
        g.missing[0].required_fields,
        vec!["mfa_enabled".to_string()]
    );
    assert!(g.summary.contains("not failing"));

    let manual = control("TEST-3", "security_policy", RuleEngine::Manual, "");
    let g = guidance_for_control(&manual, &HashSet::new(), &HashSet::new());
    assert_eq!(g.missing[0].route, EvidenceRoute::ManualUpload);
    assert!(g.missing[0].action.contains("expiry"));
    assert!(g.missing[0].action.contains("attestation"));
}

#[test]
fn checklist_orders_collector_manual_then_specific_connectors() {
    let controls = vec![
        control(
            "A",
            "logging_config",
            RuleEngine::Yaml,
            "time_sync_configured",
        ),
        control("B", "security_policy", RuleEngine::Manual, ""),
        control("C", "identity_config", RuleEngine::Yaml, "mfa_enabled"),
        control("D", "identity_config", RuleEngine::Yaml, "mfa_enabled"),
        control("E", "vulnerability_scan", RuleEngine::Yaml, "scan_current"),
    ];
    let checklist = build_checklist(
        Some("TEST-FW"),
        &controls,
        &HashSet::new(),
        &HashSet::new(),
        false,
    );
    assert_eq!(checklist.steps[0].id, "bundled-local-collector");
    assert_eq!(checklist.steps[1].id, "manual-evidence");
    // Identity unlocks 2 controls, scanner 1: identity first, named.
    assert_eq!(checklist.steps[2].id, "connector-identity_config");
    assert!(checklist.steps[2].action.contains("Okta"));
    assert_eq!(checklist.steps[3].id, "connector-vulnerability_scan");
    assert!(checklist.enterprise_note.contains("No bundled"));
}

#[test]
fn every_bundled_evidence_type_has_a_named_route() {
    // No control is silently impossible: every evidence type required
    // by the 8 bundled packs maps to a named provider/action.
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let mut types = HashSet::new();
    for pack in std::fs::read_dir(&plugins).unwrap() {
        let controls_dir = pack.unwrap().path().join("controls");
        if !controls_dir.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(&controls_dir).unwrap() {
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            for line in text.lines() {
                let line = line.trim();
                if let Some(rest) = line.strip_prefix("- ")
                    && !rest.contains(' ')
                    && rest.contains('_')
                {
                    // Only requires entries are bare snake_case list items
                    // at this shape in practice; guidance must still name
                    // a route for anything collected here.
                    types.insert(rest.to_string());
                }
            }
        }
    }
    assert!(types.contains("endpoint_config"));
    assert!(types.contains("identity_config"));
    for t in &types {
        let g = guidance_for_evidence_type(t);
        assert!(!g.provider.is_empty(), "{t} has no provider");
        assert!(!g.action.is_empty(), "{t} has no action");
    }
}
