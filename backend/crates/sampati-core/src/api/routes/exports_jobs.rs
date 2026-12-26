use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::auth::authenticate;
use crate::api::error::ApiError;
use crate::core::exporters::generate_export;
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

    let mut stmt = conn
        .prepare(
            "SELECT id, scope, format, status, created_by, checksum, row_count, created_at
             FROM exports WHERE org_id = ?1 AND entity_id = ?2 ORDER BY created_at DESC LIMIT 100",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying exports: {e}")))?;

    let rows = stmt
        .query_map(params![&scope.org_id, &scope.entity_id], |r| {
            let scope_str: String = r.get(1)?;
            Ok(ExportSummaryOut {
                id: r.get(0)?,
                scope: serde_json::from_str(&scope_str).unwrap_or_else(|_| json!({})),
                format: r.get(2)?,
                status: r.get(3)?,
                created_by: r.get(4)?,
                checksum: r.get(5)?,
                row_count: r.get(6)?,
                created_at: parse_dt(&r.get::<_, String>(7)?),
            })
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
    let scope = user.scope();
    let conn = state.db.lock();
    let row = generate_export(
        &conn,
        &scope,
        &user.email,
        &req.format,
        req.framework.as_deref(),
        req.status.as_deref(),
    )
    .map_err(ApiError::bad_request)?;

    Ok((
        StatusCode::CREATED,
        Json(ExportSummaryOut {
            id: row.id,
            scope: row.scope,
            format: row.format,
            status: row.status,
            created_by: row.created_by,
            checksum: row.checksum,
            row_count: row.row_count,
            created_at: row.created_at,
        }),
    ))
}

pub async fn download_export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let conn = state.db.lock();

    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT format, checksum, content FROM exports WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
            params![&id, &scope.org_id, &scope.entity_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Failed loading export: {e}")))?;

    let (format, checksum, content) = row.ok_or_else(|| ApiError::not_found("Export not found"))?;

    let content_type = if format == "csv" {
        "text/csv; charset=utf-8"
    } else {
        "application/json; charset=utf-8"
    };
    let filename = format!("sampati-findings-{id}.{format}");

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

    Ok((StatusCode::OK, resp_headers, content))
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
             FROM audit_events WHERE org_id = ?1 ORDER BY at DESC LIMIT ?2",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying audit events: {e}")))?;

    let rows = stmt
        .query_map(params![&user.org_id, limit], |r| {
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
