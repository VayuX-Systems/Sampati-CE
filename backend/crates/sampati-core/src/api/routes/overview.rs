use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::auth::authenticate;
use crate::api::error::ApiError;
use crate::db::{AuditEventRow, ControlRow, parse_dt};

#[derive(Debug, Clone, Serialize)]
pub struct FrameworkSummary {
    pub framework: String,
    pub framework_version: String,
    pub control_count: usize,
    pub pass_count: usize,
    pub fail_count: usize,
    pub partial_count: usize,
    pub unknown_count: usize,
    pub posture_score: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OverviewOut {
    pub organization_name: String,
    pub entity_name: String,
    pub edition: String,
    pub overall_posture_score: f64,
    pub total_controls: usize,
    pub total_findings: usize,
    pub status_counts: BTreeMap<String, usize>,
    pub severity_counts: BTreeMap<String, usize>,
    pub plugin_counts: BTreeMap<String, usize>,
    pub frameworks: Vec<FrameworkSummary>,
    pub recent_audit_events: Vec<AuditEventRow>,
}

#[derive(Debug, Deserialize)]
pub struct ControlsQuery {
    pub framework: Option<String>,
}

fn merge_control_status(current: Option<&str>, next: &str) -> &'static str {
    let cur = match current {
        Some(s) => s,
        None => {
            return match next {
                "fail" => "fail",
                "partial" => "partial",
                "pass" => "pass",
                _ => "unknown",
            };
        }
    };
    if cur == "fail" || next == "fail" {
        "fail"
    } else if cur == "partial" || next == "partial" {
        "partial"
    } else if cur == "unknown" || next == "unknown" {
        "unknown"
    } else {
        "pass"
    }
}

#[derive(Default)]
struct FrameworkTallies {
    total: usize,
    pass: usize,
    fail: usize,
    partial: usize,
    unknown: usize,
}

fn compute_frameworks_summary(
    conn: &rusqlite::Connection,
    org_id: &str,
    entity_id: &str,
) -> Result<(Vec<FrameworkSummary>, usize, usize), ApiError> {
    let mut ctrl_stmt = conn
        .prepare("SELECT framework, framework_version, control_id FROM controls ORDER BY framework, control_id")
        .map_err(|e| ApiError::internal(format!("Failed querying framework controls: {e}")))?;

    let ctrl_rows: Vec<(String, String, String)> = ctrl_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| ApiError::internal(format!("Failed mapping framework controls: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed collecting framework controls: {e}")))?;
    drop(ctrl_stmt);

    let mut finding_stmt = conn
        .prepare("SELECT framework, control_id, status FROM findings WHERE org_id = ?1 AND entity_id = ?2")
        .map_err(|e| ApiError::internal(format!("Failed querying framework findings: {e}")))?;
    let f_rows: Vec<(String, String, String)> = finding_stmt
        .query_map(params![org_id, entity_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(|e| ApiError::internal(format!("Failed mapping framework findings: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed collecting framework findings: {e}")))?;

    let mut control_status: HashMap<(String, String), &'static str> = HashMap::new();
    for (fw, cid, st) in f_rows {
        let prev = control_status.get(&(fw.clone(), cid.clone())).copied();
        control_status.insert((fw, cid), merge_control_status(prev, &st));
    }

    let mut by_fw: BTreeMap<(String, String), FrameworkTallies> = BTreeMap::new();
    for (fw, fw_ver, cid) in ctrl_rows {
        let st = control_status
            .get(&(fw.clone(), cid))
            .copied()
            .unwrap_or("unknown");
        let entry = by_fw.entry((fw, fw_ver)).or_default();
        entry.total += 1;
        match st {
            "pass" => entry.pass += 1,
            "fail" => entry.fail += 1,
            "partial" => entry.partial += 1,
            _ => entry.unknown += 1,
        }
    }

    let mut total_controls = 0usize;
    let mut total_pass_controls = 0usize;
    let mut out = Vec::new();
    for ((fw, fw_ver), t) in by_fw {
        total_controls += t.total;
        total_pass_controls += t.pass;
        let score = if t.total > 0 {
            ((t.pass as f64) * 100.0 / (t.total as f64) * 10.0).round() / 10.0
        } else {
            0.0
        };
        out.push(FrameworkSummary {
            framework: fw,
            framework_version: fw_ver,
            control_count: t.total,
            pass_count: t.pass,
            fail_count: t.fail,
            partial_count: t.partial,
            unknown_count: t.unknown,
            posture_score: score,
        });
    }
    Ok((out, total_controls, total_pass_controls))
}

pub async fn overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<OverviewOut>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let conn = state.db.lock();

    let org_name: String = conn
        .query_row(
            "SELECT name FROM organizations WHERE id = ?1",
            params![&user.org_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| state.settings.default_org_name.clone());
    let entity_name: String = conn
        .query_row(
            "SELECT name FROM entities WHERE id = ?1",
            params![&user.entity_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| state.settings.default_entity_name.clone());

    let (frameworks, total_controls, total_pass_controls) =
        compute_frameworks_summary(&conn, &user.org_id, &user.entity_id)?;

    let mut status_counts = BTreeMap::from([
        ("pass".to_string(), 0usize),
        ("fail".to_string(), 0usize),
        ("partial".to_string(), 0usize),
        ("unknown".to_string(), 0usize),
    ]);
    let mut severity_counts = BTreeMap::from([
        ("critical".to_string(), 0usize),
        ("high".to_string(), 0usize),
        ("medium".to_string(), 0usize),
        ("low".to_string(), 0usize),
    ]);

    let mut f_stmt = conn
        .prepare("SELECT status, severity FROM findings WHERE org_id = ?1 AND entity_id = ?2")
        .map_err(|e| ApiError::internal(format!("Failed reading overview findings: {e}")))?;
    let f_rows: Vec<(String, String)> = f_stmt
        .query_map(params![&user.org_id, &user.entity_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|e| ApiError::internal(format!("Failed mapping overview findings: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed collecting overview findings: {e}")))?;
    drop(f_stmt);

    let total_findings = f_rows.len();
    for (st, sev) in f_rows {
        *status_counts.entry(st).or_insert(0) += 1;
        *severity_counts.entry(sev).or_insert(0) += 1;
    }

    let overall_posture_score = if total_controls > 0 {
        ((total_pass_controls as f64) * 100.0 / (total_controls as f64) * 10.0).round() / 10.0
    } else {
        0.0
    };

    let mut plugin_counts = BTreeMap::from([
        ("total".to_string(), 0usize),
        ("healthy".to_string(), 0usize),
        ("partial".to_string(), 0usize),
        ("error".to_string(), 0usize),
        ("configured".to_string(), 0usize),
    ]);
    let mut p_stmt = conn
        .prepare("SELECT status FROM plugin_instances WHERE org_id = ?1 AND entity_id = ?2")
        .map_err(|e| ApiError::internal(format!("Failed querying plugin counts: {e}")))?;
    let p_rows: Vec<String> = p_stmt
        .query_map(params![&user.org_id, &user.entity_id], |r| r.get(0))
        .map_err(|e| ApiError::internal(format!("Failed mapping plugin counts: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed collecting plugin counts: {e}")))?;
    drop(p_stmt);

    *plugin_counts.get_mut("total").unwrap() = p_rows.len();
    for st in p_rows {
        *plugin_counts.entry(st).or_insert(0) += 1;
    }

    let mut a_stmt = conn
        .prepare(
            "SELECT id, org_id, entity_id, actor, action, target, metadata_json, at
             FROM audit_events WHERE org_id = ?1 ORDER BY at DESC LIMIT 12",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying audit events: {e}")))?;
    let recent_audit_events = a_stmt
        .query_map(params![&user.org_id], |r| {
            let meta_str: String = r.get(6)?;
            Ok(AuditEventRow {
                id: r.get(0)?,
                org_id: r.get(1)?,
                entity_id: r.get(2)?,
                actor: r.get(3)?,
                action: r.get(4)?,
                target: r.get(5)?,
                metadata_json: serde_json::from_str::<Value>(&meta_str)
                    .unwrap_or_else(|_| json!({})),
                at: parse_dt(&r.get::<_, String>(7)?),
            })
        })
        .map_err(|e| ApiError::internal(format!("Failed iterating audit events: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed collecting audit events: {e}")))?;

    Ok(Json(OverviewOut {
        organization_name: org_name,
        entity_name,
        edition: "community".to_string(),
        overall_posture_score,
        total_controls,
        total_findings,
        status_counts,
        severity_counts,
        plugin_counts,
        frameworks,
        recent_audit_events,
    }))
}

pub async fn list_frameworks(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<FrameworkSummary>>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let (frameworks, _, _) = compute_frameworks_summary(&conn, &user.org_id, &user.entity_id)?;
    Ok(Json(frameworks))
}

fn decode_control_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ControlRow> {
    let req_str: String = r.get(9)?;
    let rule_str: String = r.get(11)?;
    let manual_str: Option<String> = r.get(12)?;
    let cite_str: String = r.get(13)?;
    Ok(ControlRow {
        id: r.get(0)?,
        plugin_id: r.get(1)?,
        control_id: r.get(2)?,
        framework: r.get(3)?,
        framework_version: r.get(4)?,
        title: r.get(5)?,
        description: r.get(6)?,
        category: r.get(7)?,
        severity: r.get(8)?,
        requires: serde_json::from_str(&req_str).unwrap_or_default(),
        max_evidence_age_hours: u32::try_from(r.get::<_, i64>(10)?.max(1)).unwrap_or(168),
        rule: serde_json::from_str(&rule_str).unwrap_or_else(|_| json!({})),
        manual_evidence: manual_str.and_then(|s| serde_json::from_str(&s).ok()),
        citations: serde_json::from_str(&cite_str).unwrap_or_default(),
        remediation: r.get(14)?,
        owner_role_hint: r.get(15)?,
    })
}

pub async fn list_controls(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ControlsQuery>,
) -> Result<Json<Vec<ControlRow>>, ApiError> {
    let _user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let mut stmt = conn
        .prepare(
            "SELECT id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint
             FROM controls ORDER BY framework, control_id",
        )
        .map_err(|e| ApiError::internal(format!("Failed preparing controls query: {e}")))?;

    let rows = stmt
        .query_map([], decode_control_row)
        .map_err(|e| ApiError::internal(format!("Failed querying controls: {e}")))?;

    let mut out = Vec::new();
    for item in rows {
        let c = item.map_err(|e| ApiError::internal(format!("Control decode error: {e}")))?;
        if let Some(ref fw) = q.framework
            && !fw.trim().is_empty()
            && &c.framework != fw
        {
            continue;
        }
        out.push(c);
    }
    Ok(Json(out))
}

pub async fn get_control(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(control_id): Path<String>,
) -> Result<Json<ControlRow>, ApiError> {
    let _user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let row = conn
        .query_row(
            "SELECT id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint
             FROM controls WHERE control_id = ?1 LIMIT 1",
            params![&control_id],
            decode_control_row,
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Failed reading control: {e}")))?
        .ok_or_else(|| ApiError::not_found(format!("Control '{control_id}' not found")))?;
    Ok(Json(row))
}
