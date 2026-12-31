use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use serde::Deserialize;

use crate::ai::assistant::{
    AiStatusResponse, ExplainFindingResponse, SuggestMappingsResponse, explain_finding,
    get_ai_status, save_ai_config, suggest_mappings,
};
use crate::ai::pii_redactor::{RedactionResult, redact_indian_pii};
use crate::api::AppState;
use crate::api::auth::{authenticate, rate_limit_user, require_min_role};
use crate::api::error::ApiError;
use crate::core::security::Role;

#[derive(Debug, Deserialize)]
pub struct UpdateAiConfigRequest {
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    pub api_key: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct RedactPreviewRequest {
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct SuggestMappingsRequest {
    pub policy_text: String,
    pub framework: Option<String>,
    pub limit: Option<usize>,
}

pub async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AiStatusResponse>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let res = get_ai_status(&conn, &user.org_id, &state.settings, &state.keyring)
        .map_err(ApiError::internal)?;
    Ok(Json(res))
}

pub async fn update_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<UpdateAiConfigRequest>,
) -> Result<Json<AiStatusResponse>, ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Admin)?;
    let scope = user.scope();

    let conn = state.db.lock();
    save_ai_config(
        &conn,
        &scope,
        &state.keyring,
        &user.email,
        &req.provider,
        &req.model,
        &req.base_url,
        req.api_key.as_deref(),
        req.enabled,
    )
    .map_err(ApiError::bad_request)?;

    let res = get_ai_status(&conn, &user.org_id, &state.settings, &state.keyring)
        .map_err(ApiError::internal)?;
    Ok(Json(res))
}

pub async fn redact_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RedactPreviewRequest>,
) -> Result<Json<RedactionResult>, ApiError> {
    let user = authenticate(&state, &headers)?;
    rate_limit_user(&state, &user, "assistant", 60, 60)?;
    Ok(Json(redact_indian_pii(&req.text)))
}

pub async fn explain_finding_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<ExplainFindingResponse>, ApiError> {
    let user = authenticate(&state, &headers)?;
    rate_limit_user(&state, &user, "assistant", 30, 60)?;
    let scope = user.scope();
    let res = explain_finding(&state.db, &scope, &state.settings, &state.keyring, &id)
        .await
        .map_err(ApiError::not_found)?;
    Ok(Json(res))
}

pub async fn suggest_mappings_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SuggestMappingsRequest>,
) -> Result<Json<SuggestMappingsResponse>, ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    rate_limit_user(&state, &user, "assistant", 30, 60)?;
    if req.policy_text.trim().is_empty() {
        return Err(ApiError::bad_request("policy_text must not be empty"));
    }
    let res = suggest_mappings(
        &state.db,
        &user.org_id,
        &state.settings,
        &state.keyring,
        &req.policy_text,
        req.framework.as_deref(),
        req.limit.unwrap_or(5),
    )
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(res))
}
