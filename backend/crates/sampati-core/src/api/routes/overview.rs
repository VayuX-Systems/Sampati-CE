use std::collections::BTreeMap;

use crate::db::compat::{OptionalExtension, params};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use chrono::{Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::auth::authenticate;
use crate::api::error::ApiError;
use crate::core::posture::{
    FrameworkSummary, PostureHistory, compute_frameworks_summary_filtered, load_posture_history,
    posture_score,
};
use crate::db::{AuditEventRow, ControlRow, parse_dt};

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

    let assigned = state
        .extensions
        .entity_framework_filter(&conn, &user.entity_id);
    let (frameworks, total_controls, total_pass_controls) = compute_frameworks_summary_filtered(
        &conn,
        &user.org_id,
        &user.entity_id,
        assigned.as_deref(),
    )
    .map_err(ApiError::internal)?;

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
        .prepare(
            "SELECT status, severity, framework FROM findings WHERE org_id = ?1 AND entity_id = ?2",
        )
        .map_err(|e| ApiError::internal(format!("Failed reading overview findings: {e}")))?;
    let f_rows: Vec<(String, String, String)> = f_stmt
        .query_map(params![&user.org_id, &user.entity_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(|e| ApiError::internal(format!("Failed mapping overview findings: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed collecting overview findings: {e}")))?;
    drop(f_stmt);

    let f_rows: Vec<(String, String)> = f_rows
        .into_iter()
        .filter(|(_, _, fw)| {
            assigned
                .as_ref()
                .is_none_or(|allowed| allowed.iter().any(|a| a == fw))
        })
        .map(|(st, sev, _)| (st, sev))
        .collect();
    let total_findings = f_rows.len();
    for (st, sev) in f_rows {
        *status_counts.entry(st).or_insert(0) += 1;
        *severity_counts.entry(sev).or_insert(0) += 1;
    }

    let overall_posture_score = posture_score(total_pass_controls, total_controls);

    let mut plugin_counts = BTreeMap::from([
        ("total".to_string(), 0usize),
        ("healthy".to_string(), 0usize),
        ("partial".to_string(), 0usize),
        ("error".to_string(), 0usize),
        ("configured".to_string(), 0usize),
        ("installed".to_string(), 0usize),
        ("installed_platform".to_string(), 0usize),
        ("installed_compliance".to_string(), 0usize),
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

    // Installed (but not yet connected) plugins count towards first-run setup:
    // installing from the Marketplace must complete the walkthrough step even
    // before a plugin instance is configured.
    let mut i_stmt = conn
        .prepare("SELECT plugin_type, COUNT(*) FROM installed_plugins WHERE enabled = 1 GROUP BY plugin_type")
        .map_err(|e| ApiError::internal(format!("Failed querying installed plugin counts: {e}")))?;
    let i_rows: Vec<(String, i64)> = i_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| ApiError::internal(format!("Failed mapping installed plugin counts: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            ApiError::internal(format!("Failed collecting installed plugin counts: {e}"))
        })?;
    drop(i_stmt);
    for (plugin_type, count) in i_rows {
        *plugin_counts.get_mut("installed").unwrap() += count as usize;
        let key = match plugin_type.as_str() {
            "platform" => "installed_platform",
            "compliance" => "installed_compliance",
            _ => continue,
        };
        *plugin_counts.get_mut(key).unwrap() += count as usize;
    }

    *plugin_counts.get_mut("total").unwrap() = p_rows.len();
    for st in p_rows {
        *plugin_counts.entry(st).or_insert(0) += 1;
    }

    let mut a_stmt = conn
        .prepare(
            "SELECT id, org_id, entity_id, actor, action, target, metadata_json, at
             FROM audit_events
             WHERE org_id = ?1 AND (entity_id = ?2 OR entity_id IS NULL)
             ORDER BY at DESC LIMIT 12",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying audit events: {e}")))?;
    let recent_audit_events = a_stmt
        .query_map(params![&user.org_id, &user.entity_id], |r| {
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
        edition: state.extensions.edition().to_string(),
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
    let assigned = state
        .extensions
        .entity_framework_filter(&conn, &user.entity_id);
    let (frameworks, _, _) = compute_frameworks_summary_filtered(
        &conn,
        &user.org_id,
        &user.entity_id,
        assigned.as_deref(),
    )
    .map_err(ApiError::internal)?;
    Ok(Json(frameworks))
}

/// Default window when the caller gives no dates.
const DEFAULT_HISTORY_DAYS: i64 = 30;
/// Widest window served in one request.
const MAX_HISTORY_DAYS: i64 = 366;

#[derive(Debug, Deserialize)]
pub struct PostureHistoryQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub framework: Option<String>,
}

fn parse_history_date(label: &str, raw: Option<&str>) -> Result<Option<NaiveDate>, ApiError> {
    match raw.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => NaiveDate::parse_from_str(v, "%Y-%m-%d")
            .map(Some)
            .map_err(|_| ApiError::bad_request(format!("'{label}' must be a date as YYYY-MM-DD"))),
    }
}

pub async fn posture_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PostureHistoryQuery>,
) -> Result<Json<PostureHistory>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let to = parse_history_date("to", q.to.as_deref())?.unwrap_or_else(|| Utc::now().date_naive());
    let from = parse_history_date("from", q.from.as_deref())?
        .unwrap_or_else(|| to - Duration::days(DEFAULT_HISTORY_DAYS - 1));
    if from > to {
        return Err(ApiError::bad_request("'from' must not be after 'to'"));
    }
    if (to - from).num_days() >= MAX_HISTORY_DAYS {
        return Err(ApiError::bad_request(format!(
            "Date range must not exceed {MAX_HISTORY_DAYS} days"
        )));
    }
    let conn = state.db.lock();
    let history = load_posture_history(&conn, &user.scope(), from, to, q.framework.as_deref())
        .map_err(ApiError::internal)?;
    Ok(Json(history))
}

fn decode_control_row(r: &crate::db::compat::Row<'_>) -> crate::db::compat::Result<ControlRow> {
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
    let user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let assigned = state
        .extensions
        .entity_framework_filter(&conn, &user.entity_id);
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
        if let Some(allowed) = &assigned
            && !allowed.iter().any(|a| a == &c.framework)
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
    let user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let assigned = state
        .extensions
        .entity_framework_filter(&conn, &user.entity_id);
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
    if let Some(allowed) = &assigned
        && !allowed.iter().any(|a| a == &row.framework)
    {
        return Err(ApiError::not_found(format!(
            "Control '{control_id}' not found"
        )));
    }
    Ok(Json(row))
}
