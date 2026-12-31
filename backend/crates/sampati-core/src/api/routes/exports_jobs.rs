use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::auth::{authenticate, rate_limit_user, require_min_role};
use crate::api::error::ApiError;
use crate::core::security::Role;
use sha2::{Digest, Sha256};

use crate::core::audit::append_audit_event;
use crate::core::exporters::{
    ExportPreview, export_expires_at, export_is_expired, generate_export_pooled, preview_export,
    purge_expired_exports,
};
use crate::core::storage::sanitize_filename;
use crate::db::{AuditEventRow, JobRunRow, parse_dt};
use crate::worker::list_job_runs;

#[derive(Debug, Serialize)]
pub struct ExportSummaryOut {
    pub id: String,
    pub scope: Value,
    pub format: String,
    pub status: String,
    pub created_by: String,
    pub checksum: String,
    pub row_count: i64,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[allow(clippy::too_many_arguments)]
fn summary_out(
    id: String,
    scope: Value,
    format: String,
    status: String,
    created_by: String,
    checksum: String,
    row_count: i64,
    created_at: DateTime<Utc>,
) -> ExportSummaryOut {
    ExportSummaryOut {
        expires_at: export_expires_at(created_at),
        id,
        scope,
        format,
        status,
        created_by,
        checksum,
        row_count,
        created_at,
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateExportRequest {
    #[serde(default = "default_csv")]
    pub format: String,
    pub framework: Option<String>,
    pub status: Option<String>,
}

fn default_csv() -> String {
    "csv".to_string()
}

#[derive(Debug, Deserialize)]
pub struct JobsQuery {
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub action: Option<String>,
    pub limit: Option<i64>,
}

pub async fn list_exports(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<ExportSummaryOut>>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let conn = state.db.lock();
    purge_expired_exports(&conn, &scope, Utc::now()).map_err(ApiError::internal)?;

    let mut stmt = conn
        .prepare(
            "SELECT id, scope, format, status, created_by, checksum, row_count, created_at
             FROM exports WHERE org_id = ?1 AND entity_id = ?2 ORDER BY created_at DESC LIMIT 100",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying exports: {e}")))?;

    let rows = stmt
        .query_map(params![&scope.org_id, &scope.entity_id], |r| {
            let scope_str: String = r.get(1)?;
            Ok(summary_out(
                r.get(0)?,
                serde_json::from_str(&scope_str).unwrap_or_else(|_| json!({})),
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                parse_dt(&r.get::<_, String>(7)?),
            ))
        })
        .map_err(|e| ApiError::internal(format!("Failed mapping exports: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed collecting exports: {e}")))?;

    Ok(Json(rows))
}

pub async fn create_export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateExportRequest>,
) -> Result<(StatusCode, Json<ExportSummaryOut>), ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    rate_limit_user(&state, &user, "export-create", 20, 300)?;
    let scope = user.scope();
    // Rendering (PDF especially) is long CPU work: run it on a
    // blocking thread, off the async request path, and without
    // holding a database connection while it renders (issue #130).
    let db = state.db.clone();
    let actor = user.email.clone();
    let row = tokio::task::spawn_blocking(move || {
        generate_export_pooled(
            &db,
            &scope,
            &actor,
            &req.format,
            req.framework.as_deref(),
            req.status.as_deref(),
        )
    })
    .await
    .map_err(|e| ApiError::internal(format!("Export task failed: {e}")))?
    .map_err(ApiError::bad_request)?;

    Ok((
        StatusCode::CREATED,
        Json(summary_out(
            row.id,
            row.scope,
            row.format,
            row.status,
            row.created_by,
            row.checksum,
            row.row_count,
            row.created_at,
        )),
    ))
}

#[derive(Debug, Deserialize)]
pub struct PreviewExportRequest {
    pub framework: Option<String>,
    pub status: Option<String>,
}

/// What an export with this scope would contain, without generating one:
/// row counts by status, how much is still unknown, and sample rows.
pub async fn preview_export_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PreviewExportRequest>,
) -> Result<Json<ExportPreview>, ApiError> {
    let user = authenticate(&state, &headers)?;
    rate_limit_user(&state, &user, "export-preview", 60, 60)?;
    let scope = user.scope();
    let conn = state.db.lock();
    let preview = preview_export(
        &conn,
        &scope,
        &user.email,
        req.framework.as_deref(),
        req.status.as_deref(),
    )
    .map_err(ApiError::bad_request)?;
    Ok(Json(preview))
}

/// Delete one stored export now instead of waiting for it to expire.
pub async fn delete_export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    rate_limit_user(&state, &user, "export-delete", 60, 60)?;
    let scope = user.scope();
    let conn = state.db.lock();
    let removed = conn
        .execute(
            "DELETE FROM exports WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
            params![&id, &scope.org_id, &scope.entity_id],
        )
        .map_err(|e| ApiError::internal(format!("Failed deleting export: {e}")))?;
    if removed == 0 {
        return Err(ApiError::not_found("Export not found"));
    }
    append_audit_event(
        &conn,
        &scope.org_id,
        Some(&scope.entity_id),
        &user.email,
        "export.delete",
        &id,
        json!({}),
    )
    .map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn download_export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let user = authenticate(&state, &headers)?;
    rate_limit_user(&state, &user, "export-download", 60, 60)?;
    let scope = user.scope();
    let conn = state.db.lock();

    let row: Option<(String, String, String, String, String)> = conn
        .query_row(
            "SELECT format, scope, checksum, content, created_at FROM exports WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
            params![&id, &scope.org_id, &scope.entity_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Failed loading export: {e}")))?;

    let (format, scope_str, checksum, content, created_at) =
        row.ok_or_else(|| ApiError::not_found("Export not found"))?;

    if export_is_expired(parse_dt(&created_at), Utc::now()) {
        purge_expired_exports(&conn, &scope, Utc::now()).map_err(ApiError::internal)?;
        return Err(ApiError::new(
            StatusCode::GONE,
            "This export has expired and was deleted. Generate a fresh export.",
        ));
    }

    let (content_type, body_bytes): (&'static str, Vec<u8>) = match format.as_str() {
        "pdf" => {
            let decoded = BASE64_STANDARD
                .decode(&content)
                .map_err(|e| ApiError::internal(format!("Failed decoding PDF export: {e}")))?;
            ("application/pdf", decoded)
        }
        "csv" => ("text/csv; charset=utf-8", content.into_bytes()),
        _ => ("application/json; charset=utf-8", content.into_bytes()),
    };

    // Verify the stored content still matches its checksum before
    // handing it out. A corrupted or tampered export must never
    // download as if it were the report that was generated.
    let mut hasher = Sha256::new();
    hasher.update(&body_bytes);
    if hex::encode(hasher.finalize()) != checksum {
        return Err(ApiError::internal(
            "Stored export content does not match its SHA-256 checksum, so it was not downloaded. Generate a fresh export.",
        ));
    }
    append_audit_event(
        &conn,
        &scope.org_id,
        Some(&scope.entity_id),
        &user.email,
        "export.download",
        &id,
        json!({"format": format, "checksum": checksum}),
    )
    .map_err(ApiError::internal)?;

    let scope_val: Value = serde_json::from_str(&scope_str).unwrap_or_else(|_| json!({}));
    let date_part = parse_dt(&created_at).format("%Y-%m-%d").to_string();
    let prefix = if state.settings.demo_workspace {
        "sampati-DEMO"
    } else {
        "sampati"
    };
    let raw_filename = match scope_val
        .get("framework")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(fw) => format!("{prefix}-{fw}-{date_part}.{format}"),
        None => format!("{prefix}-findings-{id}.{format}"),
    };
    let filename = sanitize_filename(&raw_filename);

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        resp_headers.insert(header::CONTENT_DISPOSITION, disp);
    }
    resp_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(chk) = HeaderValue::from_str(&checksum) {
        resp_headers.insert("x-sampati-checksum-sha256", chk);
    }

    Ok((StatusCode::OK, resp_headers, body_bytes))
}

pub async fn list_jobs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<JobsQuery>,
) -> Result<Json<Vec<JobRunRow>>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let conn = state.db.lock();
    let rows = list_job_runs(&conn, &scope, q.limit.unwrap_or(50)).map_err(ApiError::internal)?;
    Ok(Json(rows))
}

pub async fn list_audit_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AuditQuery>,
) -> Result<Json<Vec<AuditEventRow>>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let conn = state.db.lock();

    let mut stmt = conn
        .prepare(
            "SELECT id, org_id, entity_id, actor, action, target, metadata_json, at
             FROM audit_events
             WHERE org_id = ?1 AND (entity_id = ?2 OR entity_id IS NULL)
             ORDER BY at DESC LIMIT ?3",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying audit events: {e}")))?;

    let rows = stmt
        .query_map(params![&user.org_id, &user.entity_id, limit], |r| {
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
        .map_err(|e| ApiError::internal(format!("Failed iterating audit events: {e}")))?;

    let mut out = Vec::new();
    for item in rows {
        let ev = item.map_err(|e| ApiError::internal(format!("Audit event decode error: {e}")))?;
        if let Some(ref act) = q.action
            && !act.trim().is_empty()
            && &ev.action != act
        {
            continue;
        }
        out.push(ev);
    }
    Ok(Json(out))
}
