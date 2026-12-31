use std::collections::{HashMap, HashSet};

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::contracts::{
    CheckResult, CollectContext, ControlDefinition, EvaluationStatus, EvidenceRecord,
    HealthCheckResult, MapValue, MappingType, RuleEngine, RuleSpec, Severity,
};
use crate::core::audit::append_audit_event;
use crate::core::common_controls::{
    CommonControl, CommonControlFinding, FrameworkMapping, MappingEvaluation, derive_row_status,
    evaluate_common_controls, load_from_db as load_common_controls_from_db, sync_bundle,
    worst_status,
};
use crate::core::crypto::{KeyRing, decrypt_instance_secrets};
use crate::core::extensions::AppExtensionHooks;
use crate::core::marketplace::is_version_revoked;
use crate::core::normalizer::normalize_evidence_record;
use crate::core::plugin_loader::{LoadedCompliancePlugin, PluginExecutor, PluginRegistry};
use crate::core::posture::record_posture_snapshot_filtered;
use crate::core::rule_evaluator::evaluate_control;
use crate::db::{
    Database, EvidenceRow, FindingRow, ManualEvidenceRow, PluginInstanceRow, TenantScope, now_iso,
    parse_dt, parse_opt_dt,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionOutcome {
    pub instance_id: String,
    pub plugin_id: String,
    pub status: String,
    pub records_stored: usize,
    pub errors: Vec<String>,
    pub evaluation: Option<EvaluationSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationSummary {
    pub evaluated_controls: usize,
    /// Common controls evaluated from evidence in this run.
    #[serde(default)]
    pub common_controls_evaluated: usize,
    /// Framework findings whose status was derived from common controls.
    #[serde(default)]
    pub derived_findings: usize,
    pub pass_count: usize,
    pub fail_count: usize,
    pub partial_count: usize,
    pub unknown_count: usize,
    pub total_findings: usize,
}

pub fn load_plugin_instance_row(
    conn: &Connection,
    scope: &TenantScope,
    instance_id: &str,
) -> Result<PluginInstanceRow, String> {
    conn.query_row(
        "SELECT id, org_id, entity_id, plugin_id, plugin_version, display_name, config, secret_refs, schedule_cron, status, last_error, last_health_check_at, last_collected_at, enabled, created_at, updated_at
         FROM plugin_instances
         WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
        params![instance_id, &scope.org_id, &scope.entity_id],
        |r| {
            let cfg_str: String = r.get(6)?;
            let sec_str: String = r.get(7)?;
            let config: Value = serde_json::from_str(&cfg_str).unwrap_or_else(|_| json!({}));
            let secret_refs: HashMap<String, String> =
                serde_json::from_str(&sec_str).unwrap_or_default();
            Ok(PluginInstanceRow {
                id: r.get(0)?,
                org_id: r.get(1)?,
                entity_id: r.get(2)?,
                plugin_id: r.get(3)?,
                plugin_version: r.get(4)?,
                display_name: r.get(5)?,
                config,
                secret_refs,
                schedule_cron: r.get(8)?,
                status: r.get(9)?,
                last_error: r.get(10)?,
                last_health_check_at: parse_opt_dt(r.get(11)?),
                last_collected_at: parse_opt_dt(r.get(12)?),
                enabled: r.get::<_, i64>(13)? != 0,
                created_at: parse_dt(&r.get::<_, String>(14)?),
                updated_at: parse_dt(&r.get::<_, String>(15)?),
            })
        },
    )
    .optional()
    .map_err(|e| format!("Failed loading plugin instance: {e}"))?
    .ok_or_else(|| format!("Plugin instance '{instance_id}' not found"))
}

fn json_to_map(v: &Value) -> MapValue {
    v.as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

/// A version revoked in the marketplace registry stops running: collection
/// and health checks refuse before any secret is decrypted or plugin code
/// executes, even if the version was installed before it was revoked.
fn ensure_not_revoked(conn: &Connection, instance: &PluginInstanceRow) -> Result<(), String> {
    let installed_version: Option<String> = conn
        .query_row(
            "SELECT version FROM installed_plugins WHERE plugin_id = ?1",
            params![&instance.plugin_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None);
    for version in
        std::iter::once(instance.plugin_version.as_str()).chain(installed_version.as_deref())
    {
        if is_version_revoked(conn, &instance.plugin_id, version)? {
            return Err(format!(
                "Plugin '{}' version {} has been revoked in the marketplace registry and will not run. Update to a non-revoked version or uninstall it.",
                instance.plugin_id, version
            ));
        }
    }
    Ok(())
}

pub async fn test_instance_connection(
    db: &Database,
    scope: &TenantScope,
    keyring: &KeyRing,
    registry: &PluginRegistry,
    executor: &dyn PluginExecutor,
    instance_id: &str,
    actor: &str,
) -> Result<HealthCheckResult, String> {
    let (instance, secrets) = {
        let conn = db.lock();
        let instance = load_plugin_instance_row(&conn, scope, instance_id)?;
        let plugin_enabled: Option<i64> = conn
            .query_row(
                "SELECT enabled FROM installed_plugins WHERE plugin_id = ?1",
                params![&instance.plugin_id],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        if !instance.enabled || plugin_enabled == Some(0) {
            return Err(format!(
                "Plugin instance '{}' or plugin '{}' is disabled",
                instance.display_name, instance.plugin_id
            ));
        }
        ensure_not_revoked(&conn, &instance)?;
        let secrets = decrypt_instance_secrets(&conn, scope, &instance.secret_refs, keyring)?;
        (instance, secrets)
    };

    let plugin = registry
        .platform_plugins
        .get(&instance.plugin_id)
        .ok_or_else(|| {
            format!(
                "Platform plugin '{}' is not currently loaded in registry",
                instance.plugin_id
            )
        })?;

    let ctx = CollectContext {
        instance_id: instance.id.clone(),
        org_id: scope.org_id.clone(),
        entity_id: scope.entity_id.clone(),
        config: json_to_map(&instance.config),
        secrets,
    };

    let result = match executor.health_check(plugin, &ctx).await {
        Ok(res) => res,
        Err(err) => HealthCheckResult {
            ok: false,
            message: err,
            details: MapValue::new(),
        },
    };

    let now = now_iso();
    let new_status = if result.ok { "healthy" } else { "error" };
    let last_err = if result.ok {
        None
    } else {
        Some(result.message.clone())
    };

    let conn = db.lock();
    conn.execute(
        "UPDATE plugin_instances SET status = ?1, last_error = ?2, last_health_check_at = ?3, updated_at = ?4 WHERE id = ?5 AND org_id = ?6 AND entity_id = ?7",
        params![new_status, &last_err, &now, &now, &instance.id, &scope.org_id, &scope.entity_id],
    )
    .map_err(|e| format!("Failed updating instance health status: {e}"))?;

    append_audit_event(
        &conn,
        &scope.org_id,
        Some(&scope.entity_id),
        actor,
        "plugin.health_check",
        &instance.id,
        json!({"ok": result.ok, "plugin_id": instance.plugin_id, "message": result.message}),
    )?;

    Ok(result)
}

pub(crate) fn persist_evidence_record(
    conn: &Connection,
    scope: &TenantScope,
    instance_id: &str,
    record: &EvidenceRecord,
) -> Result<String, String> {
    let prev_id: Option<String> = conn
        .query_row(
            "SELECT id FROM evidence
             WHERE org_id = ?1 AND entity_id = ?2 AND evidence_type = ?3 AND resource_id = ?4
             ORDER BY collected_at DESC, created_at DESC LIMIT 1",
            params![
                &scope.org_id,
                &scope.entity_id,
                &record.evidence_type,
                &record.resource_id
            ],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("Failed checking prior evidence: {e}"))?;

    let id = Uuid::new_v4().to_string();
    let raw_json = serde_json::to_string(&record.raw).unwrap_or_else(|_| "{}".to_string());
    let norm_json = serde_json::to_string(&record.normalized).unwrap_or_else(|_| "{}".to_string());
    let collected_at = record.collected_at.to_rfc3339();
    let created_at = now_iso();
    let content_hash = record
        .content_hash
        .clone()
        .unwrap_or_else(|| "missing-hash".to_string());

    conn.execute(
        "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            &id,
            &scope.org_id,
            &scope.entity_id,
            instance_id,
            &record.schema_version,
            &record.source_plugin_id,
            &record.evidence_type,
            &record.resource_id,
            &record.resource_name,
            record.collection_status.as_str(),
            &record.collection_error,
            &raw_json,
            &norm_json,
            &content_hash,
            &prev_id,
            &collected_at,
            &created_at
        ],
    )
    .map_err(|e| format!("Failed persisting immutable evidence: {e}"))?;

    Ok(id)
}

#[allow(clippy::too_many_arguments)]
pub async fn collect_for_instance(
    db: &Database,
    scope: &TenantScope,
    keyring: &KeyRing,
    registry: &PluginRegistry,
    executor: &dyn PluginExecutor,
    extensions: &dyn AppExtensionHooks,
    instance_id: &str,
    actor: &str,
    evaluate_after: bool,
) -> Result<CollectionOutcome, String> {
    let (instance, secrets) = {
        let conn = db.lock();
        let instance = load_plugin_instance_row(&conn, scope, instance_id)?;
        let plugin_enabled: Option<i64> = conn
            .query_row(
                "SELECT enabled FROM installed_plugins WHERE plugin_id = ?1",
                params![&instance.plugin_id],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        if !instance.enabled || plugin_enabled == Some(0) {
            return Err(format!(
                "Plugin instance '{}' or plugin '{}' is disabled",
                instance.display_name, instance.plugin_id
            ));
        }
        ensure_not_revoked(&conn, &instance)?;
        let secrets = decrypt_instance_secrets(&conn, scope, &instance.secret_refs, keyring)?;
        (instance, secrets)
    };

    let plugin = registry
        .platform_plugins
        .get(&instance.plugin_id)
        .ok_or_else(|| {
            format!(
                "Platform plugin '{}' is not currently loaded in registry",
                instance.plugin_id
            )
        })?;

    let known_secret_strings: Vec<String> = secrets.values().cloned().collect();
    let known_secret_refs: Vec<&str> = known_secret_strings.iter().map(String::as_str).collect();

    let ctx = CollectContext {
        instance_id: instance.id.clone(),
        org_id: scope.org_id.clone(),
        entity_id: scope.entity_id.clone(),
        config: json_to_map(&instance.config),
        secrets,
    };

    let batch_res = executor.collect(plugin, &ctx).await;
    let now = now_iso();

    let (status_str, records_stored, errors) = match batch_res {
        Ok(batch) => {
            let conn = db.lock();
            let st = match batch.status {
                crate::contracts::CollectionStatus::Complete => "healthy",
                crate::contracts::CollectionStatus::Partial => "partial",
                crate::contracts::CollectionStatus::Error => "error",
            };
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|e| e.to_string())?;
            let result = (|| -> Result<usize, String> {
                let mut stored = 0usize;
                for rec in batch.records {
                    let normalized =
                        normalize_evidence_record(rec, &instance.plugin_id, &known_secret_refs);
                    persist_evidence_record(&conn, scope, &instance.id, &normalized)?;
                    stored += 1;
                }
                let err_msg = if batch.errors.is_empty() {
                    None
                } else {
                    Some(batch.errors.join("; "))
                };
                conn.execute(
                "UPDATE plugin_instances SET status = ?1, last_error = ?2, last_collected_at = ?3, updated_at = ?4 WHERE id = ?5 AND org_id = ?6 AND entity_id = ?7",
                params![st, &err_msg, &now, &now, &instance.id, &scope.org_id, &scope.entity_id],
            )
            .map_err(|e| format!("Failed updating plugin instance status: {e}"))?;

                Ok(stored)
            })();
            let stored = match result {
                Ok(count) => {
                    conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
                    count
                }
                Err(err) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    return Err(err);
                }
            };
            append_audit_event(
                &conn,
                &scope.org_id,
                Some(&scope.entity_id),
                actor,
                "plugin.collect",
                &instance.id,
                json!({
                    "plugin_id": instance.plugin_id,
                    "status": st,
                    "records_stored": stored,
                    "errors": &batch.errors,
                }),
            )?;
            (st.to_string(), stored, batch.errors)
        }
        Err(err) => {
            let conn = db.lock();
            conn.execute(
                "UPDATE plugin_instances SET status = 'error', last_error = ?1, updated_at = ?2 WHERE id = ?3 AND org_id = ?4 AND entity_id = ?5",
                params![&err, &now, &instance.id, &scope.org_id, &scope.entity_id],
            )
            .map_err(|e| format!("Failed marking plugin error: {e}"))?;
            append_audit_event(
                &conn,
                &scope.org_id,
                Some(&scope.entity_id),
                actor,
                "plugin.collect.error",
                &instance.id,
                json!({"plugin_id": instance.plugin_id, "error": err}),
            )?;
            return Err(err);
        }
    };

    let evaluation = if evaluate_after {
        Some(
            evaluate_controls_for_tenant(
                db, scope, registry, executor, extensions, actor, None, None,
            )
            .await?,
        )
    } else {
        None
    };

    Ok(CollectionOutcome {
        instance_id: instance.id,
        plugin_id: instance.plugin_id,
        status: status_str,
        records_stored,
        errors,
        evaluation,
    })
}

fn load_controls_from_db(
    conn: &Connection,
    framework_filter: Option<&str>,
    control_ids_filter: Option<&[String]>,
) -> Result<Vec<(String, ControlDefinition)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint
             FROM controls ORDER BY framework, control_id",
        )
        .map_err(|e| format!("Failed preparing controls query: {e}"))?;

    let rows = stmt
        .query_map([], |r| {
            let plugin_id: String = r.get(0)?;
            let control_id: String = r.get(1)?;
            let framework: String = r.get(2)?;
            let framework_version: String = r.get(3)?;
            let title: String = r.get(4)?;
            let description: String = r.get(5)?;
            let category: String = r.get(6)?;
            let severity_str: String = r.get(7)?;
            let req_str: String = r.get(8)?;
            let max_age: i64 = r.get(9)?;
            let rule_str: String = r.get(10)?;
            let manual_str: Option<String> = r.get(11)?;
            let cite_str: String = r.get(12)?;
            let remediation: String = r.get(13)?;
            let owner_role_hint: String = r.get(14)?;

            let severity = match severity_str.as_str() {
                "critical" => Severity::Critical,
                "high" => Severity::High,
                "low" => Severity::Low,
                _ => Severity::Medium,
            };
            let requires: Vec<String> = serde_json::from_str(&req_str).unwrap_or_default();
            let rule: RuleSpec = serde_json::from_str(&rule_str).unwrap_or(RuleSpec {
                engine: crate::contracts::RuleEngine::Yaml,
                quantifier: "all".to_string(),
                all_of: vec![],
                any_of: vec![],
                none_of: vec![],
                check_function: None,
                params: MapValue::new(),
            });
            let manual_evidence = manual_str.and_then(|s| serde_json::from_str(&s).ok());
            let citations = serde_json::from_str(&cite_str).unwrap_or_default();

            Ok((
                plugin_id,
                ControlDefinition {
                    schema_version: crate::contracts::V1_SCHEMA_VERSION.to_string(),
                    control_id,
                    framework,
                    framework_version,
                    title,
                    description,
                    category,
                    severity,
                    requires,
                    max_evidence_age_hours: u32::try_from(max_age.max(1)).unwrap_or(168),
                    rule,
                    manual_evidence,
                    citations,
                    remediation,
                    owner_role_hint,
                },
            ))
        })
        .map_err(|e| format!("Failed mapping controls: {e}"))?;

    let mut out = Vec::new();
    for item in rows {
        let (plugin_id, ctrl) = item.map_err(|e| format!("Control row error: {e}"))?;
        if let Some(fw) = framework_filter
            && ctrl.framework != fw
        {
            continue;
        }
        if let Some(ids) = control_ids_filter
            && !ids.iter().any(|c| c == &ctrl.control_id)
        {
            continue;
        }
        out.push((plugin_id, ctrl));
    }
    Ok(out)
}

fn load_latest_evidence_by_type(
    conn: &Connection,
    scope: &TenantScope,
) -> Result<HashMap<String, Vec<EvidenceRow>>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at
             FROM evidence
             WHERE org_id = ?1 AND entity_id = ?2
             ORDER BY collected_at DESC, created_at DESC",
        )
        .map_err(|e| format!("Failed querying latest evidence: {e}"))?;

    let rows = stmt
        .query_map(params![&scope.org_id, &scope.entity_id], |r| {
            let raw_str: String = r.get(11)?;
            let norm_str: String = r.get(12)?;
            Ok(EvidenceRow {
                id: r.get(0)?,
                org_id: r.get(1)?,
                entity_id: r.get(2)?,
                plugin_instance_id: r.get(3)?,
                schema_version: r.get(4)?,
                source_plugin_id: r.get(5)?,
                evidence_type: r.get(6)?,
                resource_id: r.get(7)?,
                resource_name: r.get(8)?,
                collection_status: r.get(9)?,
                collection_error: r.get(10)?,
                raw: serde_json::from_str(&raw_str).unwrap_or_else(|_| json!({})),
                normalized: serde_json::from_str(&norm_str).unwrap_or_else(|_| json!({})),
                content_hash: r.get(13)?,
                supersedes_id: r.get(14)?,
                collected_at: parse_dt(&r.get::<_, String>(15)?),
            })
        })
        .map_err(|e| format!("Failed reading evidence rows: {e}"))?;

    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut by_type: HashMap<String, Vec<EvidenceRow>> = HashMap::new();
    for item in rows {
        let row = item.map_err(|e| format!("Evidence row decode error: {e}"))?;
        if seen.insert((row.evidence_type.clone(), row.resource_id.clone())) {
            by_type
                .entry(row.evidence_type.clone())
                .or_default()
                .push(row);
        }
    }
    Ok(by_type)
}

fn load_manual_evidence(
    conn: &Connection,
    scope: &TenantScope,
) -> Result<Vec<ManualEvidenceRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at, common_control_id
             FROM manual_evidence_uploads
             WHERE org_id = ?1 AND entity_id = ?2
             ORDER BY created_at DESC",
        )
        .map_err(|e| format!("Failed querying manual evidence: {e}"))?;
    let rows = stmt
        .query_map(params![&scope.org_id, &scope.entity_id], |r| {
            Ok(ManualEvidenceRow {
                id: r.get(0)?,
                control_id: r.get(1)?,
                title: r.get(2)?,
                document_ref: r.get(3)?,
                file_type: r.get(4)?,
                summary: r.get(5)?,
                content_hash: r.get(6)?,
                submitted_by: r.get(7)?,
                expires_at: parse_opt_dt(r.get(8)?),
                storage_key: r.get(9)?,
                original_filename: r.get(10)?,
                mime_type: r.get(11)?,
                size_bytes: r.get(12)?,
                created_at: parse_dt(&r.get::<_, String>(13)?),
                common_control_id: r.get(14)?,
            })
        })
        .map_err(|e| format!("Failed mapping manual evidence: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting manual evidence: {e}"))?;
    Ok(rows)
}

fn upsert_finding_and_history(
    conn: &Connection,
    scope: &TenantScope,
    control: &ControlDefinition,
    res: &CheckResult,
    actor: &str,
) -> Result<FindingRow, String> {
    let now = now_iso();
    let evidence_json =
        serde_json::to_string(&res.evidence_ids).unwrap_or_else(|_| "[]".to_string());
    let details_json = serde_json::to_string(&res.details).unwrap_or_else(|_| "{}".to_string());
    let status_str = res.status.as_str().to_string();

    let existing: Option<(String, String, Option<String>, String, String)> = conn
        .query_row(
            "SELECT id, status, owner_user_id, triage_note, first_seen FROM findings
             WHERE org_id = ?1 AND entity_id = ?2 AND framework = ?3 AND control_id = ?4 AND resource_id = ?5",
            params![
                &scope.org_id,
                &scope.entity_id,
                &control.framework,
                &control.control_id,
                &res.resource_id
            ],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| format!("Failed querying existing finding: {e}"))?;

    let (finding_id, previous_status, owner_user_id, triage_note, first_seen) = match existing {
        Some((id, prev_status, owner, note, first)) => {
            conn.execute(
                "UPDATE findings SET
                    framework_version = ?1,
                    control_title = ?2,
                    severity = ?3,
                    status = ?4,
                    reason = ?5,
                    remediation = ?6,
                    evidence_ids = ?7,
                    details = ?8,
                    last_seen = ?9,
                    updated_at = ?9
                 WHERE id = ?10",
                params![
                    &control.framework_version,
                    &control.title,
                    control.severity.as_str(),
                    &status_str,
                    &res.reason,
                    &control.remediation,
                    &evidence_json,
                    &details_json,
                    &now,
                    &id
                ],
            )
            .map_err(|e| format!("Failed updating finding '{id}': {e}"))?;
            (id, Some(prev_status), owner, note, first)
        }
        None => {
            let id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, NULL, '', ?15, ?15, ?15, ?15)",
                params![
                    &id,
                    &scope.org_id,
                    &scope.entity_id,
                    &control.framework,
                    &control.framework_version,
                    &control.control_id,
                    &control.title,
                    control.severity.as_str(),
                    &res.resource_id,
                    &status_str,
                    &res.reason,
                    &control.remediation,
                    &evidence_json,
                    &details_json,
                    &now
                ],
            )
            .map_err(|e| format!("Failed inserting finding: {e}"))?;
            (id, None, None, String::new(), now.clone())
        }
    };

    if previous_status.as_deref() != Some(&status_str) {
        let hist_id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO finding_history (id, org_id, entity_id, finding_id, previous_status, new_status, reason, evidence_ids, actor_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                &hist_id,
                &scope.org_id,
                &scope.entity_id,
                &finding_id,
                &previous_status,
                &status_str,
                &res.reason,
                &evidence_json,
                actor,
                &now
            ],
        )
        .map_err(|e| format!("Failed inserting finding history: {e}"))?;
    }

    let details_val = Value::Object(
        res.details
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    );

    Ok(FindingRow {
        id: finding_id,
        org_id: scope.org_id.clone(),
        entity_id: scope.entity_id.clone(),
        framework: control.framework.clone(),
        framework_version: control.framework_version.clone(),
        control_id: control.control_id.clone(),
        control_title: control.title.clone(),
        severity: control.severity.as_str().to_string(),
        resource_id: res.resource_id.clone(),
        status: status_str,
        reason: res.reason.clone(),
        remediation: control.remediation.clone(),
        evidence_ids: res.evidence_ids.clone(),
        details: details_val,
        owner_user_id,
        triage_note,
        first_seen: parse_dt(&first_seen),
        last_seen: parse_dt(&now),
    })
}

fn upsert_common_control_finding(
    conn: &Connection,
    scope: &TenantScope,
    finding: &CommonControlFinding,
) -> Result<(), String> {
    let now = now_iso();
    let evidence_json =
        serde_json::to_string(&finding.evidence_ids).unwrap_or_else(|_| "[]".to_string());
    let details_value = Value::Object(
        finding
            .details
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    );
    let details_json = serde_json::to_string(&details_value).unwrap_or_else(|_| "{}".to_string());
    conn.execute(
        "INSERT INTO common_control_findings (id, org_id, entity_id, common_control_id, title, resource_id, status, reason, evidence_ids, details, first_seen, last_seen, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?11, ?11)
         ON CONFLICT(org_id, entity_id, common_control_id, resource_id) DO UPDATE SET
           title = excluded.title, status = excluded.status, reason = excluded.reason,
           evidence_ids = excluded.evidence_ids, details = excluded.details,
           last_seen = excluded.last_seen, updated_at = excluded.updated_at",
        params![
            Uuid::new_v4().to_string(),
            &scope.org_id,
            &scope.entity_id,
            &finding.common_control_id,
            &finding.title,
            &finding.resource_id,
            finding.status.as_str(),
            &finding.reason,
            &evidence_json,
            &details_json,
            &now,
        ],
    )
    .map_err(|e| {
        format!(
            "Failed upserting common control finding '{}': {e}",
            finding.common_control_id
        )
    })?;
    Ok(())
}

/// Common-control status for one framework result: exact resource match
/// first, then the organisation-scoped finding (manual uploads), then the
/// weakest finding for that control.
fn common_control_status_for(
    findings: &[CommonControlFinding],
    common_control_id: &str,
    resource_id: &str,
    org_resource_id: &str,
) -> (EvaluationStatus, Vec<String>) {
    let mine: Vec<&CommonControlFinding> = findings
        .iter()
        .filter(|f| f.common_control_id == common_control_id)
        .collect();
    if mine.is_empty() {
        return (EvaluationStatus::Unknown, vec![]);
    }
    for wanted in [resource_id, org_resource_id] {
        if let Some(found) = mine.iter().find(|f| f.resource_id == wanted) {
            return (found.status.clone(), found.evidence_ids.clone());
        }
    }
    let status = worst_status(mine.iter().map(|f| &f.status));
    let evidence_ids = mine
        .iter()
        .flat_map(|f| f.evidence_ids.iter().cloned())
        .collect();
    (status, evidence_ids)
}

/// Delta status for a superset mapping. `direct_row` deltas are the
/// requirement's own direct evaluation; a delta carrying its own rule or
/// manual spec is evaluated separately with the same rule evaluator.
#[allow(clippy::too_many_arguments)]
async fn delta_status_for(
    mapping: &FrameworkMapping,
    control: &ControlDefinition,
    direct: &EvaluationStatus,
    scope: &TenantScope,
    evidence_by_type: &HashMap<String, Vec<EvidenceRow>>,
    manual_uploads: &[ManualEvidenceRow],
    executor: &dyn PluginExecutor,
    now: chrono::DateTime<Utc>,
) -> EvaluationStatus {
    let Some(delta) = &mapping.delta else {
        return direct.clone();
    };
    if delta.test.is_none() && delta.manual_evidence.is_none() {
        return direct.clone();
    }
    let rule = delta.test.clone().unwrap_or(RuleSpec {
        engine: RuleEngine::Manual,
        quantifier: "all".to_string(),
        all_of: vec![],
        any_of: vec![],
        none_of: vec![],
        check_function: None,
        params: MapValue::new(),
    });
    let synthetic = ControlDefinition {
        control_id: control.control_id.clone(),
        rule,
        manual_evidence: delta.manual_evidence.clone(),
        ..control.clone()
    };
    let results = evaluate_control(
        &synthetic,
        scope,
        evidence_by_type,
        manual_uploads,
        None,
        executor,
        now,
    )
    .await;
    worst_status(results.iter().map(|r| &r.status))
}

#[allow(clippy::too_many_arguments)]
pub async fn evaluate_controls_for_tenant(
    db: &Database,
    scope: &TenantScope,
    registry: &PluginRegistry,
    executor: &dyn PluginExecutor,
    extensions: &dyn AppExtensionHooks,
    actor: &str,
    framework_filter: Option<&str>,
    control_ids_filter: Option<&[String]>,
) -> Result<EvaluationSummary, String> {
    // Enterprise per-client frameworks: evaluating a client only
    // creates findings for frameworks assigned to that client, so a
    // client never accumulates another client's findings.
    let assigned_frameworks = {
        let conn = db.lock();
        extensions.entity_framework_filter(&conn, &scope.entity_id)
    };
    let (controls, evidence_by_type, manual_uploads, common_controls) = {
        let conn = db.lock();
        // Reference data first: definitions/mappings synced from the bundle
        // so derivation below always sees the shipped mapping set.
        sync_bundle(&conn)?;
        let common_controls = load_common_controls_from_db(&conn)?;
        // A filter may name framework requirements or common controls (a
        // manual upload against a common control rechecks every mapped
        // requirement), so load broadly and filter with mappings in hand.
        let mut controls = load_controls_from_db(&conn, framework_filter, None)?;
        if let Some(allowed) = &assigned_frameworks {
            controls.retain(|(_, c)| allowed.iter().any(|a| a == &c.framework));
        }
        if let Some(ids) = control_ids_filter {
            let mapped_control_ids: HashSet<String> = common_controls
                .iter()
                .filter(|cc| ids.iter().any(|id| id == &cc.id))
                .flat_map(|cc| cc.mappings.iter().map(|m| m.control_id.clone()))
                .collect();
            controls.retain(|(_, c)| {
                ids.iter().any(|id| id == &c.control_id)
                    || mapped_control_ids.contains(&c.control_id)
            });
        }
        let ev = load_latest_evidence_by_type(&conn, scope)?;
        let man = load_manual_evidence(&conn, scope)?;
        (controls, ev, man, common_controls)
    };

    let now = Utc::now();

    // Mappings per framework requirement, and the common controls this run
    // must evaluate: every control mapped to an evaluated requirement, plus
    // any explicitly named in the filter, plus all of them on a full run.
    let evaluated_keys: HashSet<(String, String)> = controls
        .iter()
        .map(|(_, c)| (c.framework.clone(), c.control_id.clone()))
        .collect();
    let mut mappings_by_control: HashMap<(String, String), Vec<FrameworkMapping>> = HashMap::new();
    let mut controls_to_evaluate: Vec<CommonControl> = Vec::new();
    for cc in &common_controls {
        let mut relevant = framework_filter.is_none() && control_ids_filter.is_none();
        if let Some(ids) = control_ids_filter
            && ids.iter().any(|id| id == &cc.id)
        {
            relevant = true;
        }
        for mapping in &cc.mappings {
            if evaluated_keys.contains(&(mapping.framework.clone(), mapping.control_id.clone())) {
                relevant = true;
                mappings_by_control
                    .entry((mapping.framework.clone(), mapping.control_id.clone()))
                    .or_default()
                    .push(mapping.clone());
            }
        }
        if relevant {
            controls_to_evaluate.push(cc.clone());
        }
    }
    let common_control_findings = evaluate_common_controls(
        &controls_to_evaluate,
        scope,
        &evidence_by_type,
        &manual_uploads,
        executor,
        now,
    )
    .await;
    let common_controls_evaluated = controls_to_evaluate.len();
    let org_resource_id = format!("org:{}", scope.entity_id);

    let mut evaluated_controls = 0usize;
    let mut pass_count = 0usize;
    let mut fail_count = 0usize;
    let mut partial_count = 0usize;
    let mut unknown_count = 0usize;
    let mut total_findings = 0usize;
    let mut derived_findings = 0usize;

    let mut pending_writes: Vec<(ControlDefinition, CheckResult)> = Vec::new();
    for (plugin_id, control) in controls {
        let comp_plugin: Option<&LoadedCompliancePlugin> =
            registry.compliance_plugins.get(&plugin_id);
        let results = evaluate_control(
            &control,
            scope,
            &evidence_by_type,
            &manual_uploads,
            comp_plugin,
            executor,
            now,
        )
        .await;
        evaluated_controls += 1;
        let mappings = mappings_by_control
            .get(&(control.framework.clone(), control.control_id.clone()))
            .cloned()
            .unwrap_or_default();
        for mut res in results {
            if !mappings.is_empty() {
                let direct_status = res.status.clone();
                let mut evaluations = Vec::new();
                let mut derivation_detail = Vec::new();
                for mapping in &mappings {
                    let (cc_status, cc_evidence_ids) = common_control_status_for(
                        &common_control_findings,
                        &mapping.common_control_id,
                        &res.resource_id,
                        &org_resource_id,
                    );
                    let delta_status = if mapping.mapping_type == MappingType::Superset {
                        Some(
                            delta_status_for(
                                mapping,
                                &control,
                                &direct_status,
                                scope,
                                &evidence_by_type,
                                &manual_uploads,
                                executor,
                                now,
                            )
                            .await,
                        )
                    } else {
                        None
                    };
                    if mapping.mapping_type != MappingType::Related {
                        for evidence_id in cc_evidence_ids {
                            if !res.evidence_ids.contains(&evidence_id) {
                                res.evidence_ids.push(evidence_id);
                            }
                        }
                    }
                    derivation_detail.push(json!({
                        "common_control_id": mapping.common_control_id,
                        "mapping_type": mapping.mapping_type.as_str(),
                        "common_control_status": cc_status.as_str(),
                        "delta_status": delta_status.as_ref().map(EvaluationStatus::as_str),
                        "confidence": mapping.confidence,
                    }));
                    evaluations.push(MappingEvaluation {
                        common_control_id: mapping.common_control_id.clone(),
                        mapping_type: mapping.mapping_type,
                        common_control_status: cc_status,
                        delta_status,
                    });
                }
                let derived = derive_row_status(direct_status.clone(), &evaluations);
                res.details
                    .insert("direct_status".to_string(), json!(direct_status.as_str()));
                res.details.insert(
                    "derived_from_common_controls".to_string(),
                    json!(derivation_detail),
                );
                if derived.derived {
                    derived_findings += 1;
                    res.reason = format!(
                        "Derived from common control(s): {}. Direct evaluation: {}",
                        derived.reasons.join("; "),
                        res.reason
                    );
                }
                res.status = derived.status;
            }
            match res.status {
                EvaluationStatus::Pass => pass_count += 1,
                EvaluationStatus::Fail => fail_count += 1,
                EvaluationStatus::Partial => partial_count += 1,
                EvaluationStatus::Unknown => unknown_count += 1,
            }
            total_findings += 1;
            pending_writes.push((control.clone(), res));
        }
    }

    let conn = db.lock();
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<Vec<(ControlDefinition, FindingRow)>, String> {
        for finding in &common_control_findings {
            upsert_common_control_finding(&conn, scope, finding)?;
        }
        let mut recorded = Vec::new();
        for (control, res) in pending_writes {
            let finding = upsert_finding_and_history(&conn, scope, &control, &res, actor)?;
            recorded.push((control, finding));
        }
        record_posture_snapshot_filtered(&conn, scope, now, assigned_frameworks.as_deref())?;
        Ok(recorded)
    })();
    let recorded = match result {
        Ok(rows) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            rows
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(err);
        }
    };
    drop(conn);
    for (control, finding) in recorded {
        extensions.on_finding_recorded(&control, &finding);
    }

    let conn = db.lock();
    append_audit_event(
        &conn,
        &scope.org_id,
        Some(&scope.entity_id),
        actor,
        "findings.evaluate",
        scope.entity_id.as_str(),
        json!({
            "evaluated_controls": evaluated_controls,
            "common_controls_evaluated": common_controls_evaluated,
            "derived_findings": derived_findings,
            "pass": pass_count,
            "fail": fail_count,
            "partial": partial_count,
            "unknown": unknown_count,
        }),
    )?;

    Ok(EvaluationSummary {
        evaluated_controls,
        common_controls_evaluated,
        derived_findings,
        pass_count,
        fail_count,
        partial_count,
        unknown_count,
        total_findings,
    })
}
