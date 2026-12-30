use crate::db::compat::{OptionalExtension, params};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::auth::{authenticate, require_min_role};
use crate::api::error::ApiError;
use crate::core::audit::append_audit_event;
use crate::core::exporters::query_findings;
use crate::core::pipeline::evaluate_controls_for_tenant;
use crate::core::security::Role;
use crate::db::{EvidenceRow, FindingHistoryRow, FindingRow, TenantScope, now_iso, parse_dt};

#[derive(Debug, Deserialize)]
pub struct FindingsQuery {
    pub status: Option<String>,
    pub severity: Option<String>,
    pub framework: Option<String>,
    pub owner_user_id: Option<String>,
    pub search: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateFindingRequest {
    pub owner_user_id: Option<Option<String>>,
    pub triage_note: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FindingDetailOut {
    #[serde(flatten)]
    pub finding: FindingRow,
    pub history: Vec<FindingHistoryRow>,
    pub evidence: Vec<EvidenceRow>,
    pub citations: Vec<Value>,
}

fn load_finding_detail(
    conn: &crate::db::compat::Connection,
    scope: &TenantScope,
    finding_id: &str,
) -> Result<FindingDetailOut, ApiError> {
    let finding = conn
        .query_row(
            "SELECT id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen
             FROM findings WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
            params![finding_id, &scope.org_id, &scope.entity_id],
            |r| {
                let ev_str: String = r.get(12)?;
                let det_str: String = r.get(13)?;
                Ok(FindingRow {
                    id: r.get(0)?,
                    org_id: r.get(1)?,
                    entity_id: r.get(2)?,
                    framework: r.get(3)?,
                    framework_version: r.get(4)?,
                    control_id: r.get(5)?,
                    control_title: r.get(6)?,
                    severity: r.get(7)?,
                    resource_id: r.get(8)?,
                    status: r.get(9)?,
                    reason: r.get(10)?,
                    remediation: r.get(11)?,
                    evidence_ids: serde_json::from_str(&ev_str).unwrap_or_default(),
                    details: serde_json::from_str(&det_str).unwrap_or_else(|_| json!({})),
                    owner_user_id: r.get(14)?,
                    triage_note: r.get(15)?,
                    first_seen: parse_dt(&r.get::<_, String>(16)?),
                    last_seen: parse_dt(&r.get::<_, String>(17)?),
                })
            },
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Failed querying finding: {e}")))?
        .ok_or_else(|| ApiError::not_found("Finding not found"))?;

    let mut h_stmt = conn
        .prepare(
            "SELECT id, previous_status, new_status, reason, evidence_ids, actor_id, created_at
             FROM finding_history WHERE finding_id = ?1 AND org_id = ?2 AND entity_id = ?3 ORDER BY created_at DESC",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying finding history: {e}")))?;
    let history = h_stmt
        .query_map(params![finding_id, &scope.org_id, &scope.entity_id], |r| {
            let ev_str: String = r.get(4)?;
            Ok(FindingHistoryRow {
                id: r.get(0)?,
                previous_status: r.get(1)?,
                new_status: r.get(2)?,
                reason: r.get(3)?,
                evidence_ids: serde_json::from_str(&ev_str).unwrap_or_default(),
                actor_id: r.get(5)?,
                created_at: parse_dt(&r.get::<_, String>(6)?),
            })
        })
        .map_err(|e| ApiError::internal(format!("Failed mapping finding history: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed collecting finding history: {e}")))?;
    drop(h_stmt);

    let mut evidence = Vec::new();
    for ev_id in &finding.evidence_ids {
        if ev_id.starts_with("manual:") {
            continue;
        }
        if let Ok(Some(row)) = conn
            .query_row(
                "SELECT id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at
                 FROM evidence WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
                params![ev_id, &scope.org_id, &scope.entity_id],
                |r| {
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
                },
            )
            .optional()
        {
            evidence.push(row);
        }
    }

    let citations_raw: Option<String> = conn
        .query_row(
            "SELECT citations FROM controls WHERE framework = ?1 AND control_id = ?2 LIMIT 1",
            params![&finding.framework, &finding.control_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let citations: Vec<Value> = citations_raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    Ok(FindingDetailOut {
        finding,
        history,
        evidence,
        citations,
    })
}

pub async fn list_findings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FindingsQuery>,
) -> Result<Json<Vec<FindingRow>>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let conn = state.db.lock();
    let rows = query_findings(
        &conn,
        &scope,
        q.status.as_deref(),
        q.severity.as_deref(),
        q.framework.as_deref(),
        q.owner_user_id.as_deref(),
        q.search.as_deref(),
    )
    .map_err(ApiError::internal)?;
    // Enterprise per-client frameworks: findings outside the active
    // client's assigned frameworks are not shown for that client.
    let assigned = state
        .extensions
        .entity_framework_filter(&conn, &scope.entity_id);
    let rows = match assigned {
        Some(allowed) => rows
            .into_iter()
            .filter(|f| allowed.iter().any(|a| a == &f.framework))
            .collect(),
        None => rows,
    };
    Ok(Json(rows))
}

pub async fn evaluate_all(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    let scope = user.scope();
    let reg = state.registry.read().expect("registry poisoned").clone();

    let summary = evaluate_controls_for_tenant(
        &state.db,
        &scope,
        &reg,
        state.executor.as_ref(),
        state.extensions.as_ref(),
        &user.email,
        None,
        None,
    )
    .await
    .map_err(ApiError::internal)?;

    Ok(Json(json!({
        "evaluated_controls": summary.evaluated_controls,
        "counts": {
            "pass": summary.pass_count,
            "fail": summary.fail_count,
            "partial": summary.partial_count,
            "unknown": summary.unknown_count,
            "total": summary.total_findings,
        }
    })))
}

pub async fn get_finding(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<FindingDetailOut>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let conn = state.db.lock();
    Ok(Json(load_finding_detail(&conn, &scope, &id)?))
}

pub async fn update_finding(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateFindingRequest>,
) -> Result<Json<FindingRow>, ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    let scope = user.scope();

    let conn = state.db.lock();
    let existing = load_finding_detail(&conn, &scope, &id)?.finding;

    let next_owner = match req.owner_user_id {
        Some(Some(ref oid)) => {
            let valid: Option<String> = conn
                .query_row(
                    "SELECT id FROM users WHERE id = ?1 AND org_id = ?2",
                    params![oid, &scope.org_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| ApiError::internal(format!("Failed validating owner user: {e}")))?;
            if valid.is_none() {
                return Err(ApiError::bad_request(
                    "Specified owner_user_id does not belong to organization",
                ));
            }
            Some(oid.clone())
        }
        Some(None) => None,
        None => existing.owner_user_id,
    };

    let next_note = req.triage_note.unwrap_or(existing.triage_note);
    let now = now_iso();

    conn.execute(
        "UPDATE findings SET owner_user_id = ?1, triage_note = ?2, updated_at = ?3 WHERE id = ?4 AND org_id = ?5 AND entity_id = ?6",
        params![&next_owner, &next_note, &now, &id, &scope.org_id, &scope.entity_id],
    )
    .map_err(|e| ApiError::internal(format!("Failed updating finding: {e}")))?;

    let _ = append_audit_event(
        &conn,
        &scope.org_id,
        Some(&scope.entity_id),
        &user.email,
        "finding.update",
        &id,
        json!({"owner_user_id": next_owner}),
    );

    Ok(Json(load_finding_detail(&conn, &scope, &id)?.finding))
}

pub async fn recheck_finding(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<FindingDetailOut>, ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    let scope = user.scope();

    let (framework, control_id) = {
        let conn = state.db.lock();
        let detail = load_finding_detail(&conn, &scope, &id)?;
        (detail.finding.framework, detail.finding.control_id)
    };

    let reg = state.registry.read().expect("registry poisoned").clone();
    let control_ids = vec![control_id];
    evaluate_controls_for_tenant(
        &state.db,
        &scope,
        &reg,
        state.executor.as_ref(),
        state.extensions.as_ref(),
        &user.email,
        Some(&framework),
        Some(&control_ids),
    )
    .await
    .map_err(ApiError::internal)?;

    let conn = state.db.lock();
    Ok(Json(load_finding_detail(&conn, &scope, &id)?))
}
