// SPDX-License-Identifier: AGPL-3.0-or-later
//! First-evidence setup routes (issue #123): the guided checklist, the
//! bundled local-system collector run, and per-control guidance.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::auth::{authenticate, rate_limit_user, require_min_role};
use crate::api::error::ApiError;
use crate::core::audit::append_audit_event;
use crate::core::first_evidence::{
    LOCAL_COLLECTOR_PLUGIN_ID, build_checklist, collect_local_system, guidance_for_control,
    load_control_definitions, local_collector_root, tenant_evidence_state,
};
use crate::core::pipeline::{evaluate_controls_for_tenant, persist_evidence_record};
use crate::core::security::Role;

#[derive(Debug, Deserialize)]
pub struct ChecklistQuery {
    pub framework: Option<String>,
}

/// GET /v1/setup/first-evidence — setup checklist for the chosen
/// framework: bundled collector, manual uploads, then the specific
/// connector each remaining evidence type needs.
pub async fn first_evidence_checklist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ChecklistQuery>,
) -> Result<Json<Value>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let assigned = state
        .extensions
        .entity_framework_filter(&conn, &user.entity_id);
    let mut controls =
        load_control_definitions(&conn, q.framework.as_deref()).map_err(ApiError::internal)?;
    if let Some(allowed) = &assigned {
        controls.retain(|c| allowed.iter().any(|a| a == &c.framework));
    }
    let (present, manual, local_ran) =
        tenant_evidence_state(&conn, &user.org_id, &user.entity_id).map_err(ApiError::internal)?;
    let checklist = build_checklist(
        q.framework.as_deref(),
        &controls,
        &present,
        &manual,
        local_ran,
    );
    Ok(Json(
        serde_json::to_value(checklist).map_err(|e| ApiError::internal(e.to_string()))?,
    ))
}

/// POST /v1/setup/local-collector/collect — run the bundled
/// local-system reference collector, persist its evidence and
/// re-evaluate. No marketplace install needed for a first real result.
pub async fn collect_local(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    rate_limit_user(&state, &user, "evaluation", 10, 60)?;
    let scope = user.scope();
    let records = collect_local_system(&local_collector_root());
    let mut evidence_ids = Vec::new();
    {
        let conn = state.db.lock();
        for record in &records {
            // plugin_instance_id is nullable; the bundled collector is
            // not a plugin instance, so store it under its own id.
            let id = persist_evidence_record(&conn, &scope, LOCAL_COLLECTOR_PLUGIN_ID, record)
                .map_err(ApiError::internal)?;
            evidence_ids.push(id);
        }
        let _ = append_audit_event(
            &conn,
            &user.org_id,
            Some(&user.entity_id),
            &user.email,
            "local_collector.collect",
            LOCAL_COLLECTOR_PLUGIN_ID,
            json!({ "records": records.len(), "evidence_ids": evidence_ids }),
        );
    }
    let reg = crate::sync_util::read_recovering(&state.registry).clone();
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
        "collector": LOCAL_COLLECTOR_PLUGIN_ID,
        "scope": "single_host",
        "records": records.iter().map(|r| json!({
            "evidence_type": r.evidence_type,
            "resource_id": r.resource_id,
            "normalized": r.normalized,
            "detection_basis": r.raw.get("detection_basis"),
        })).collect::<Vec<_>>(),
        "evidence_ids": evidence_ids,
        "evaluation": {
            "evaluated_controls": summary.evaluated_controls,
            "pass": summary.pass_count,
            "fail": summary.fail_count,
            "partial": summary.partial_count,
            "unknown": summary.unknown_count,
        },
        "note": "Single-host facts only. Undetected fields are omitted and their controls stay unknown (unevaluated), never failing.",
    })))
}

/// GET /v1/controls/{control_id}/evidence-guidance — exactly which
/// evidence type is missing for this control and what provides it.
pub async fn control_evidence_guidance(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(control_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let controls = load_control_definitions(&conn, None).map_err(ApiError::internal)?;
    let control = controls
        .iter()
        .find(|c| c.control_id == control_id)
        .ok_or_else(|| ApiError::not_found(format!("Control '{control_id}' not found")))?;
    let (present, manual, _) =
        tenant_evidence_state(&conn, &user.org_id, &user.entity_id).map_err(ApiError::internal)?;
    let guidance = guidance_for_control(control, &present, &manual);
    Ok(Json(
        serde_json::to_value(guidance).map_err(|e| ApiError::internal(e.to_string()))?,
    ))
}
