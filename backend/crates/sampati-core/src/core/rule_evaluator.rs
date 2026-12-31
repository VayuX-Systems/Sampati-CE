use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use serde_json::{Value, json};

use crate::contracts::{
    CheckContext, CheckResult, CollectionStatus, ControlDefinition, EvaluationStatus,
    EvidenceRecord, MapValue, RuleClause, RuleEngine, RuleSpec,
};
use crate::core::plugin_loader::{LoadedCompliancePlugin, PluginExecutor};
use crate::db::{EvidenceRow, ManualEvidenceRow, TenantScope};

pub fn evidence_row_to_record(row: &EvidenceRow) -> EvidenceRecord {
    let raw: MapValue = row
        .raw
        .as_object()
        .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let normalized: MapValue = row
        .normalized
        .as_object()
        .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();

    EvidenceRecord {
        schema_version: row.schema_version.clone(),
        evidence_type: row.evidence_type.clone(),
        resource_id: row.resource_id.clone(),
        resource_name: row.resource_name.clone(),
        source_plugin_id: row.source_plugin_id.clone(),
        collection_status: CollectionStatus::from_str_lossy(&row.collection_status),
        collected_at: row.collected_at,
        raw,
        normalized,
        collection_error: row.collection_error.clone(),
        content_hash: Some(row.content_hash.clone()),
    }
}

fn extract_field<'a>(row: &'a EvidenceRow, field: &str) -> Option<Value> {
    match field {
        "resource_id" => return Some(Value::String(row.resource_id.clone())),
        "resource_name" => return Some(Value::String(row.resource_name.clone())),
        "evidence_type" => return Some(Value::String(row.evidence_type.clone())),
        "collection_status" => return Some(Value::String(row.collection_status.clone())),
        _ => {}
    }

    let stripped = field
        .strip_prefix("normalized.")
        .map(|s| ("normalized", s))
        .or_else(|| field.strip_prefix("raw.").map(|s| ("raw", s)));

    let lookup_path = |root: &'a Value, path: &str| -> Option<Value> {
        let mut curr = root;
        for part in path.split('.') {
            curr = curr.get(part)?;
        }
        Some(curr.clone())
    };

    match stripped {
        Some(("normalized", path)) => lookup_path(&row.normalized, path),
        Some(("raw", path)) => lookup_path(&row.raw, path),
        _ => lookup_path(&row.normalized, field).or_else(|| lookup_path(&row.raw, field)),
    }
}

fn to_f64(val: &Value) -> Option<f64> {
    match val {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn values_equal(left: &Value, right: &Value) -> bool {
    if left == right {
        return true;
    }
    if let (Some(a), Some(b)) = (to_f64(left), to_f64(right)) {
        return (a - b).abs() < 1e-9;
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClauseOutcome {
    Pass,
    Fail,
    /// The evidence does not contain the field, so this clause cannot
    /// be evaluated. Unevaluated is `unknown`, never `fail` (#123).
    Missing,
}

pub fn eval_clause(row: &EvidenceRow, clause: &RuleClause) -> (bool, String) {
    let (outcome, msg) = eval_clause_detailed(row, clause);
    (outcome == ClauseOutcome::Pass, msg)
}

fn eval_clause_detailed(row: &EvidenceRow, clause: &RuleClause) -> (ClauseOutcome, String) {
    let field_val = extract_field(row, &clause.field);
    let op = clause.op.as_str();

    let passed = match op {
        "exists" => field_val.as_ref().is_some_and(|v| !v.is_null()),
        "not_exists" => field_val.as_ref().is_none_or(Value::is_null),
        _ => {
            let Some(actual) = field_val.as_ref() else {
                return (
                    ClauseOutcome::Missing,
                    format!(
                        "field '{}' missing (op='{}'): not evaluated",
                        clause.field, op
                    ),
                );
            };
            let target = clause.value.as_ref().unwrap_or(&Value::Null);
            match op {
                "eq" => values_equal(actual, target),
                "neq" => !values_equal(actual, target),
                "gt" => match (to_f64(actual), to_f64(target)) {
                    (Some(a), Some(b)) => a > b,
                    _ => false,
                },
                "gte" => match (to_f64(actual), to_f64(target)) {
                    (Some(a), Some(b)) => a >= b,
                    _ => false,
                },
                "lt" => match (to_f64(actual), to_f64(target)) {
                    (Some(a), Some(b)) => a < b,
                    _ => false,
                },
                "lte" => match (to_f64(actual), to_f64(target)) {
                    (Some(a), Some(b)) => a <= b,
                    _ => false,
                },
                "in" => target
                    .as_array()
                    .is_some_and(|arr| arr.iter().any(|item| values_equal(actual, item))),
                "not_in" => target
                    .as_array()
                    .is_some_and(|arr| arr.iter().all(|item| !values_equal(actual, item))),
                "contains" => match (actual, target) {
                    (Value::String(s), Value::String(sub)) => s.contains(sub.as_str()),
                    (Value::Array(arr), item) => arr.iter().any(|x| values_equal(x, item)),
                    _ => false,
                },
                "not_contains" => match (actual, target) {
                    (Value::String(s), Value::String(sub)) => !s.contains(sub.as_str()),
                    (Value::Array(arr), item) => arr.iter().all(|x| !values_equal(x, item)),
                    _ => false,
                },
                "regex" => match (actual.as_str(), target.as_str()) {
                    (Some(s), Some(pat)) => Regex::new(pat).is_ok_and(|re| re.is_match(s)),
                    _ => false,
                },
                _ => false,
            }
        }
    };

    let outcome = if passed {
        ClauseOutcome::Pass
    } else {
        ClauseOutcome::Fail
    };
    let msg = format!(
        "{} {} {:?} => {} ({})",
        clause.field,
        op,
        clause.value.as_ref().unwrap_or(&Value::Null),
        if passed { "ok" } else { "failed" },
        field_val
            .map(|v| v.to_string())
            .unwrap_or_else(|| "missing".to_string())
    );
    (outcome, msg)
}

fn evaluate_rule_on_row(
    row: &EvidenceRow,
    rule: &RuleSpec,
) -> (EvaluationStatus, String, MapValue) {
    // A clause whose field is absent from the evidence is unevaluated:
    // the control is `unknown` for it, never `fail`. Only a present
    // field with a wrong value fails a control (#123).
    let mut all_msgs = Vec::new();
    let mut all_state = ClauseOutcome::Pass;
    for clause in &rule.all_of {
        let (outcome, msg) = eval_clause_detailed(row, clause);
        match outcome {
            ClauseOutcome::Fail => all_state = ClauseOutcome::Fail,
            ClauseOutcome::Missing if all_state == ClauseOutcome::Pass => {
                all_state = ClauseOutcome::Missing;
            }
            _ => {}
        }
        all_msgs.push(msg);
    }

    let mut any_msgs = Vec::new();
    let mut any_state = ClauseOutcome::Pass;
    if !rule.any_of.is_empty() {
        any_state = ClauseOutcome::Fail;
        for clause in &rule.any_of {
            let (outcome, msg) = eval_clause_detailed(row, clause);
            match outcome {
                ClauseOutcome::Pass => any_state = ClauseOutcome::Pass,
                ClauseOutcome::Missing if any_state == ClauseOutcome::Fail => {
                    any_state = ClauseOutcome::Missing;
                }
                _ => {}
            }
            any_msgs.push(msg);
        }
    }

    let mut none_msgs = Vec::new();
    let mut none_state = ClauseOutcome::Pass;
    for clause in &rule.none_of {
        let (outcome, msg) = eval_clause_detailed(row, clause);
        match outcome {
            // Forbidden condition present.
            ClauseOutcome::Pass => none_state = ClauseOutcome::Fail,
            ClauseOutcome::Missing if none_state == ClauseOutcome::Pass => {
                none_state = ClauseOutcome::Missing;
            }
            _ => {}
        }
        none_msgs.push(msg);
    }

    let states = [all_state, any_state, none_state];
    let status = if states.contains(&ClauseOutcome::Fail) {
        EvaluationStatus::Fail
    } else if states.contains(&ClauseOutcome::Missing) {
        EvaluationStatus::Unknown
    } else {
        EvaluationStatus::Pass
    };

    let mut combined = Vec::new();
    combined.extend(all_msgs.clone());
    combined.extend(any_msgs.clone());
    combined.extend(none_msgs.clone());

    let reason = match status {
        EvaluationStatus::Pass => format!(
            "All rule clauses satisfied ({})",
            if combined.is_empty() {
                "no failing clauses".to_string()
            } else {
                combined.join("; ")
            }
        ),
        EvaluationStatus::Unknown => format!(
            "Not evaluated: evidence does not contain every required field yet ({})",
            combined.join("; ")
        ),
        _ => format!("Rule evaluation failed: {}", combined.join("; ")),
    };

    let mut details = MapValue::new();
    details.insert("all_of".to_string(), json!(all_msgs));
    details.insert("any_of".to_string(), json!(any_msgs));
    details.insert("none_of".to_string(), json!(none_msgs));
    details.insert("evidence_type".to_string(), json!(row.evidence_type));
    (status, reason, details)
}

fn check_evidence_fresh_and_complete(
    rows: &[&EvidenceRow],
    max_age_hours: u32,
    now: DateTime<Utc>,
) -> Option<String> {
    if rows.is_empty() {
        return Some("No evidence available for required evidence type".to_string());
    }
    let max_age = Duration::hours(i64::from(max_age_hours));
    for row in rows {
        if row.collection_status != "complete" {
            let err_suffix = row
                .collection_error
                .as_deref()
                .map(|e| format!(": {e}"))
                .unwrap_or_default();
            return Some(format!(
                "Evidence '{}' for '{}' has collection_status='{}'{}",
                row.id, row.resource_id, row.collection_status, err_suffix
            ));
        }
        let age = now.signed_duration_since(row.collected_at);
        if age > max_age {
            return Some(format!(
                "Evidence '{}' for '{}' is stale ({}h old; max allowed {}h)",
                row.id,
                row.resource_id,
                age.num_hours(),
                max_age_hours
            ));
        }
    }
    None
}

pub fn evaluate_manual_control(
    control: &ControlDefinition,
    scope: &TenantScope,
    uploads: &[&ManualEvidenceRow],
    now: DateTime<Utc>,
) -> Vec<CheckResult> {
    let resource_id = format!("org:{}", scope.entity_id);
    if uploads.is_empty() {
        return vec![CheckResult {
            control_id: control.control_id.clone(),
            resource_id,
            status: EvaluationStatus::Unknown,
            reason: "No manual evidence has been uploaded for this control".to_string(),
            evidence_ids: vec![],
            details: MapValue::from([("mode".to_string(), json!("manual"))]),
        }];
    }

    let mut sorted = uploads.to_vec();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.created_at));
    let latest = sorted[0];

    if let Some(exp) = latest.expires_at
        && exp <= now
    {
        return vec![CheckResult {
            control_id: control.control_id.clone(),
            resource_id,
            status: EvaluationStatus::Unknown,
            reason: format!(
                "Manual evidence '{}' expired at {} and requires renewal",
                latest.title,
                exp.to_rfc3339()
            ),
            evidence_ids: vec![format!("manual:{}", latest.id)],
            details: MapValue::from([
                ("mode".to_string(), json!("manual")),
                ("expired_at".to_string(), json!(exp.to_rfc3339())),
            ]),
        }];
    }

    vec![CheckResult {
        control_id: control.control_id.clone(),
        resource_id,
        status: EvaluationStatus::Pass,
        reason: format!(
            "Valid manual evidence '{}' (ref: {}) submitted by {}",
            latest.title, latest.document_ref, latest.submitted_by
        ),
        evidence_ids: vec![format!("manual:{}", latest.id)],
        details: MapValue::from([
            ("mode".to_string(), json!("manual")),
            ("document_ref".to_string(), json!(latest.document_ref)),
            ("content_hash".to_string(), json!(latest.content_hash)),
        ]),
    }]
}

pub async fn evaluate_control(
    control: &ControlDefinition,
    scope: &TenantScope,
    evidence_by_type: &HashMap<String, Vec<EvidenceRow>>,
    manual_uploads: &[ManualEvidenceRow],
    compliance_plugin: Option<&LoadedCompliancePlugin>,
    executor: &dyn PluginExecutor,
    now: DateTime<Utc>,
) -> Vec<CheckResult> {
    if control.rule.engine == RuleEngine::Manual {
        let matching: Vec<&ManualEvidenceRow> = manual_uploads
            .iter()
            .filter(|m| m.control_id == control.control_id)
            .collect();
        return evaluate_manual_control(control, scope, &matching, now);
    }

    let missing_types: Vec<&String> = control
        .requires
        .iter()
        .filter(|t| evidence_by_type.get(*t).is_none_or(|rows| rows.is_empty()))
        .collect();

    if !missing_types.is_empty() {
        let joined = missing_types
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return vec![CheckResult {
            control_id: control.control_id.clone(),
            resource_id: format!("org:{}", scope.entity_id),
            status: EvaluationStatus::Unknown,
            reason: format!("Missing required evidence type(s): {joined}"),
            evidence_ids: vec![],
            details: MapValue::from([("missing_evidence_types".to_string(), json!(missing_types))]),
        }];
    }

    if control.rule.engine == RuleEngine::Subprocess {
        let Some(plugin) = compliance_plugin else {
            return vec![CheckResult {
                control_id: control.control_id.clone(),
                resource_id: format!("org:{}", scope.entity_id),
                status: EvaluationStatus::Unknown,
                reason: format!(
                    "Compliance plugin providing control '{}' is not loaded",
                    control.control_id
                ),
                evidence_ids: vec![],
                details: MapValue::new(),
            }];
        };

        let mut scoped_records: HashMap<String, Vec<EvidenceRecord>> = HashMap::new();
        let mut stale_or_incomplete_reasons: HashMap<String, String> = HashMap::new();
        let mut all_row_refs = Vec::new();

        for req_type in &control.requires {
            if let Some(rows) = evidence_by_type.get(req_type) {
                let recs: Vec<EvidenceRecord> = rows.iter().map(evidence_row_to_record).collect();
                for r in rows {
                    all_row_refs.push(r);
                    if let Some(bad) =
                        check_evidence_fresh_and_complete(&[r], control.max_evidence_age_hours, now)
                    {
                        stale_or_incomplete_reasons.insert(r.resource_id.clone(), bad);
                    }
                }
                scoped_records.insert(req_type.clone(), recs);
            }
        }

        let ctx = CheckContext {
            control: control.clone(),
            evidence_by_type: scoped_records,
            params: control.rule.params.clone(),
        };

        match executor.evaluate_check(plugin, &ctx).await {
            Ok(mut results) => {
                if results.is_empty() {
                    return vec![CheckResult {
                        control_id: control.control_id.clone(),
                        resource_id: format!("org:{}", scope.entity_id),
                        status: EvaluationStatus::Unknown,
                        reason: "Subprocess check returned zero CheckResult entries".to_string(),
                        evidence_ids: vec![],
                        details: MapValue::new(),
                    }];
                }
                for res in &mut results {
                    res.control_id = control.control_id.clone();
                    if let Some(bad_reason) = stale_or_incomplete_reasons.get(&res.resource_id) {
                        res.status = EvaluationStatus::Unknown;
                        res.reason = bad_reason.clone();
                    }
                }
                return results;
            }
            Err(err) => {
                return vec![CheckResult {
                    control_id: control.control_id.clone(),
                    resource_id: format!("org:{}", scope.entity_id),
                    status: EvaluationStatus::Unknown,
                    reason: format!("Subprocess check error (never defaulting to pass): {err}"),
                    evidence_ids: vec![],
                    details: MapValue::new(),
                }];
            }
        }
    }

    // RuleEngine::Yaml deterministic evaluation
    let primary_type = match control.requires.first() {
        Some(t) => t,
        None => {
            return vec![CheckResult {
                control_id: control.control_id.clone(),
                resource_id: format!("org:{}", scope.entity_id),
                status: EvaluationStatus::Unknown,
                reason: "YAML control does not specify any required evidence_type".to_string(),
                evidence_ids: vec![],
                details: MapValue::new(),
            }];
        }
    };

    let primary_rows = evidence_by_type
        .get(primary_type)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    // Map secondary required evidence types by resource_id if multiple evidence types required
    let mut secondary_by_res: BTreeMap<String, Vec<&EvidenceRow>> = BTreeMap::new();
    for req_type in control.requires.iter().skip(1) {
        if let Some(rows) = evidence_by_type.get(req_type) {
            for r in rows {
                secondary_by_res
                    .entry(r.resource_id.clone())
                    .or_default()
                    .push(r);
            }
        }
    }

    let mut out = Vec::with_capacity(primary_rows.len());
    let mut seen_resources = HashSet::new();
    for row in primary_rows {
        if !seen_resources.insert(row.resource_id.clone()) {
            continue;
        }
        let mut contributing = vec![row];
        if let Some(extra) = secondary_by_res.get(&row.resource_id) {
            contributing.extend(extra.iter().copied());
        }
        let evidence_ids: Vec<String> = contributing.iter().map(|r| r.id.clone()).collect();

        if let Some(bad_reason) =
            check_evidence_fresh_and_complete(&contributing, control.max_evidence_age_hours, now)
        {
            out.push(CheckResult {
                control_id: control.control_id.clone(),
                resource_id: row.resource_id.clone(),
                status: EvaluationStatus::Unknown,
                reason: bad_reason,
                evidence_ids,
                details: MapValue::from([
                    ("evidence_type".to_string(), json!(row.evidence_type)),
                    (
                        "collection_status".to_string(),
                        json!(row.collection_status),
                    ),
                ]),
            });
            continue;
        }

        let (status, reason, details) = evaluate_rule_on_row(row, &control.rule);
        out.push(CheckResult {
            control_id: control.control_id.clone(),
            resource_id: row.resource_id.clone(),
            status,
            reason,
            evidence_ids,
            details,
        });
    }

    out
}
