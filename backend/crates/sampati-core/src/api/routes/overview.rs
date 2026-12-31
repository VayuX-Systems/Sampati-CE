use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use chrono::{Duration, NaiveDate, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::auth::authenticate;
use crate::api::error::ApiError;
use crate::api::pagination::{MAX_LIMIT, clean, like_pattern, page_headers, resolve_page};
use crate::api::routes::common_controls::{CommonControlOverview, overview_summary};
use crate::core::first_evidence::{
    ControlEvidenceGuidance, guidance_map, load_control_definitions, tenant_evidence_state,
};
use crate::core::posture::{
    FrameworkSummary, PostureHistory, compute_frameworks_summary_filtered, load_posture_history,
    posture_score,
};
use crate::db::{AuditEventRow, ControlRow, parse_dt};

#[derive(Debug, Clone, Serialize)]
pub struct ControlOut {
    #[serde(flatten)]
    pub control: ControlRow,
    /// Which evidence is missing for this control and what provides it
    /// (issue #123). Unevaluated controls are unknown, never failing.
    pub evidence_guidance: Option<ControlEvidenceGuidance>,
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
    /// Headline posture over common controls, kept separate from the
    /// per-framework posture above.
    pub common_control_posture: CommonControlOverview,
    pub recent_audit_events: Vec<AuditEventRow>,
}

#[derive(Debug, Deserialize)]
pub struct ControlsQuery {
    pub framework: Option<String>,
    pub severity: Option<String>,
    pub category: Option<String>,
    /// Evidence requirement (one entry of a control's `requires` list).
    /// An empty value selects controls declaring no requirement.
    pub requirement: Option<String>,
    /// Search control id, title, description, category, framework and
    /// evidence requirement across the whole catalogue.
    pub search: Option<String>,
    pub limit: Option<i64>,
    pub per_page: Option<i64>,
    pub offset: Option<i64>,
    pub page: Option<i64>,
    /// framework (default) | control_id | title | severity | category
    pub sort: Option<String>,
    pub order: Option<String>,
}

fn controls_order_by(sort: Option<&str>, order: Option<&str>) -> Result<String, ApiError> {
    let sort = sort
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("framework");
    let desc = match order.map(str::trim).filter(|v| !v.is_empty()) {
        None | Some("asc") => false,
        Some("desc") => true,
        Some(other) => {
            return Err(ApiError::bad_request(format!(
                "order must be 'asc' or 'desc', got '{other}'"
            )));
        }
    };
    let dir = if desc { "DESC" } else { "ASC" };
    let primary = match sort {
        "framework" => format!("framework {dir}, control_id {dir}"),
        "control_id" => format!("control_id {dir}"),
        "title" => format!("title {dir}"),
        "severity" => format!(
            "CASE severity WHEN 'critical' THEN 1 WHEN 'high' THEN 2 WHEN 'medium' THEN 3 ELSE 4 END {dir}"
        ),
        "category" => format!("category {dir}"),
        other => {
            return Err(ApiError::bad_request(format!(
                "sort must be one of framework, control_id, title, severity, category; got '{other}'"
            )));
        }
    };
    Ok(format!("{primary}, framework ASC, control_id ASC, id ASC"))
}

/// SQL filter shared by the controls list and its summary so the page,
/// the total and the summary always describe the same dataset.
fn controls_filter(
    q: &ControlsQuery,
    assigned: Option<&[String]>,
) -> (String, Vec<rusqlite::types::Value>) {
    let mut where_sql = String::from("1 = 1");
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    for (column, value) in [
        ("framework", clean(&q.framework)),
        ("severity", clean(&q.severity)),
        ("category", clean(&q.category)),
    ] {
        if let Some(v) = value {
            where_sql.push_str(&format!(" AND {column} = ?"));
            args.push(v.into());
        }
    }
    if let Some(allowed) = assigned {
        if allowed.is_empty() {
            where_sql.push_str(" AND 1 = 0");
        } else {
            let marks = vec!["?"; allowed.len()].join(", ");
            where_sql.push_str(&format!(" AND framework IN ({marks})"));
            args.extend(allowed.iter().cloned().map(rusqlite::types::Value::from));
        }
    }
    if let Some(requirement) = q.requirement.as_deref().map(str::trim) {
        if requirement.is_empty() {
            where_sql.push_str(
                " AND NOT EXISTS (SELECT 1 FROM json_each(controls.requires) \
                  WHERE TRIM(json_each.value) <> '')",
            );
        } else {
            where_sql.push_str(
                " AND EXISTS (SELECT 1 FROM json_each(controls.requires) \
                  WHERE TRIM(json_each.value) = ?)",
            );
            args.push(requirement.to_string().into());
        }
    }
    if let Some(search) = clean(&q.search) {
        // Every term must match somewhere, mirroring the old client search.
        for term in search.split_whitespace() {
            let normalized = term.replace(['_', '-'], " ").to_ascii_lowercase();
            let pattern = like_pattern(&normalized);
            where_sql.push_str(
                " AND (LOWER(REPLACE(REPLACE(control_id, '_', ' '), '-', ' ')) LIKE ? ESCAPE '\\' \
                  OR LOWER(REPLACE(REPLACE(title, '_', ' '), '-', ' ')) LIKE ? ESCAPE '\\' \
                  OR LOWER(REPLACE(REPLACE(description, '_', ' '), '-', ' ')) LIKE ? ESCAPE '\\' \
                  OR LOWER(REPLACE(REPLACE(category, '_', ' '), '-', ' ')) LIKE ? ESCAPE '\\' \
                  OR LOWER(REPLACE(REPLACE(framework, '_', ' '), '-', ' ')) LIKE ? ESCAPE '\\' \
                  OR LOWER(REPLACE(REPLACE(requires, '_', ' '), '-', ' ')) LIKE ? ESCAPE '\\' \
                  OR LOWER(REPLACE(REPLACE(citations, '_', ' '), '-', ' ')) LIKE ? ESCAPE '\\')",
            );
            for _ in 0..7 {
                args.push(pattern.clone().into());
            }
        }
    }
    (where_sql, args)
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

    let common_control_posture =
        overview_summary(&conn, &user.scope(), assigned.as_deref()).map_err(ApiError::internal)?;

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
        common_control_posture,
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
) -> Result<(HeaderMap, Json<Vec<ControlOut>>), ApiError> {
    let user = authenticate(&state, &headers)?;
    let page = resolve_page(q.limit, q.offset, q.page, q.per_page, MAX_LIMIT)?;
    let order_by = controls_order_by(q.sort.as_deref(), q.order.as_deref())?;
    let conn = state.db.lock();
    let assigned = state
        .extensions
        .entity_framework_filter(&conn, &user.entity_id);
    let (where_sql, mut args) = controls_filter(&q, assigned.as_deref());

    let total: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM controls WHERE {where_sql}"),
            rusqlite::params_from_iter(args.iter()),
            |r| r.get(0),
        )
        .map_err(|e| ApiError::internal(format!("Failed counting controls: {e}")))?;

    let mut stmt = conn
        .prepare(&format!(
            "SELECT id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint
             FROM controls WHERE {where_sql} ORDER BY {order_by} LIMIT ? OFFSET ?"
        ))
        .map_err(|e| ApiError::internal(format!("Failed preparing controls query: {e}")))?;
    args.push(page.limit.into());
    args.push(page.offset.into());
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), decode_control_row)
        .map_err(|e| ApiError::internal(format!("Failed querying controls: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Control decode error: {e}")))?;
    // Evidence guidance (#123) is attached to the returned page only;
    // the payload stays one page even though guidance is derived from
    // the tenant's evidence state.
    let definitions = load_control_definitions(&conn, None).unwrap_or_default();
    let (present, manual, _) =
        tenant_evidence_state(&conn, &user.org_id, &user.entity_id).unwrap_or_default();
    let guidance = guidance_map(&definitions, &present, &manual);
    let rows = rows
        .into_iter()
        .map(|c| ControlOut {
            evidence_guidance: guidance.get(&c.control_id).cloned(),
            control: c,
        })
        .collect();
    Ok((page_headers(total, page), Json(rows)))
}

#[derive(Debug, Serialize)]
pub struct FrameworkCountOut {
    pub framework: String,
    pub count: usize,
}

#[derive(Debug, Serialize)]
pub struct RequirementCoverageOut {
    pub requirement: String,
    pub control_count: usize,
    pub frameworks: Vec<FrameworkCountOut>,
}

#[derive(Debug, Serialize)]
pub struct ControlsSummaryOut {
    /// Controls matching the filters.
    pub total: usize,
    pub frameworks: Vec<FrameworkCountOut>,
    /// Evidence-requirement groups among the matching controls, largest
    /// cross-framework groups first. A control with several requirements
    /// appears in each of its groups.
    pub requirements: Vec<RequirementCoverageOut>,
    /// Requirement coverage over every visible control (filters ignored),
    /// so a control still shows the other frameworks sharing its evidence
    /// while a framework filter is on.
    pub requirement_coverage: Vec<RequirementCoverageOut>,
    pub distinct_frameworks: usize,
    pub distinct_requirements: usize,
    /// Requirements at least two frameworks map to (over all visible controls).
    pub shared_requirements: usize,
    /// Matching controls sitting under a shared requirement, counted once.
    pub controls_on_shared_requirements: usize,
}

fn requirement_coverage(rows: &[(String, String, Vec<String>)]) -> Vec<RequirementCoverageOut> {
    // requirement -> framework -> set of control ids
    let mut by_req: BTreeMap<String, BTreeMap<String, std::collections::BTreeSet<String>>> =
        BTreeMap::new();
    for (id, framework, requires) in rows {
        let mut reqs: Vec<String> = requires
            .iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();
        reqs.sort();
        reqs.dedup();
        if reqs.is_empty() {
            reqs.push(String::new());
        }
        for req in reqs {
            by_req
                .entry(req)
                .or_default()
                .entry(framework.clone())
                .or_default()
                .insert(id.clone());
        }
    }
    let mut out: Vec<RequirementCoverageOut> = by_req
        .into_iter()
        .map(|(requirement, frameworks)| {
            let mut counts: Vec<FrameworkCountOut> = frameworks
                .into_iter()
                .map(|(framework, ids)| FrameworkCountOut {
                    framework,
                    count: ids.len(),
                })
                .collect();
            counts.sort_by(|a, b| b.count.cmp(&a.count).then(a.framework.cmp(&b.framework)));
            RequirementCoverageOut {
                control_count: counts.iter().map(|c| c.count).sum(),
                requirement,
                frameworks: counts,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        (a.requirement.is_empty())
            .cmp(&b.requirement.is_empty())
            .then(b.frameworks.len().cmp(&a.frameworks.len()))
            .then(b.control_count.cmp(&a.control_count))
            .then(a.requirement.cmp(&b.requirement))
    });
    out
}

fn load_control_index(
    conn: &rusqlite::Connection,
    where_sql: &str,
    args: &[rusqlite::types::Value],
) -> Result<Vec<(String, String, Vec<String>)>, ApiError> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT id, framework, requires FROM controls WHERE {where_sql}"
        ))
        .map_err(|e| ApiError::internal(format!("Failed preparing controls summary: {e}")))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), |r| {
            let requires: String = r.get(2)?;
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                serde_json::from_str::<Vec<String>>(&requires).unwrap_or_default(),
            ))
        })
        .map_err(|e| ApiError::internal(format!("Failed querying controls summary: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Controls summary decode error: {e}")))?;
    Ok(rows)
}

/// Aggregates for the controls page, computed server-side over the whole
/// catalogue so the page itself only ever loads one page of controls.
pub async fn controls_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ControlsQuery>,
) -> Result<Json<ControlsSummaryOut>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let assigned = state
        .extensions
        .entity_framework_filter(&conn, &user.entity_id);
    let (where_sql, args) = controls_filter(&q, assigned.as_deref());
    let matching = load_control_index(&conn, &where_sql, &args)?;
    let universe_query = ControlsQuery {
        framework: None,
        severity: None,
        category: None,
        requirement: None,
        search: None,
        limit: None,
        per_page: None,
        offset: None,
        page: None,
        sort: None,
        order: None,
    };
    let (universe_where, universe_args) = controls_filter(&universe_query, assigned.as_deref());
    let universe = load_control_index(&conn, &universe_where, &universe_args)?;

    let requirements = requirement_coverage(&matching);
    let requirement_coverage_all = requirement_coverage(&universe);
    let shared: std::collections::BTreeSet<&str> = requirement_coverage_all
        .iter()
        .filter(|g| !g.requirement.is_empty() && g.frameworks.len() > 1)
        .map(|g| g.requirement.as_str())
        .collect();
    let controls_on_shared = matching
        .iter()
        .filter(|(_, _, requires)| requires.iter().any(|r| shared.contains(r.trim())))
        .count();
    let mut framework_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, framework, _) in &matching {
        *framework_counts.entry(framework.clone()).or_insert(0) += 1;
    }
    let frameworks: Vec<FrameworkCountOut> = framework_counts
        .into_iter()
        .map(|(framework, count)| FrameworkCountOut { framework, count })
        .collect();
    Ok(Json(ControlsSummaryOut {
        total: matching.len(),
        distinct_frameworks: frameworks.len(),
        distinct_requirements: requirements
            .iter()
            .filter(|g| !g.requirement.is_empty())
            .count(),
        shared_requirements: requirements
            .iter()
            .filter(|g| shared.contains(g.requirement.as_str()))
            .count(),
        controls_on_shared_requirements: controls_on_shared,
        frameworks,
        requirements,
        requirement_coverage: requirement_coverage_all,
    }))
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
