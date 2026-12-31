use axum::Json;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::AppState;
use crate::api::auth::{authenticate, require_min_role};
use crate::api::error::ApiError;
use crate::api::pagination::{MAX_EVIDENCE_LIMIT, clean, like_pattern, page_headers, resolve_page};
use crate::core::audit::append_audit_event;
use crate::core::demo::DEMO_UPLOAD_QUOTA_BYTES;
use crate::core::pipeline::evaluate_controls_for_tenant;
use crate::core::security::Role;
use crate::core::storage::sanitize_filename;
use crate::db::{EvidenceRow, ManualEvidenceRow, now_iso, parse_dt, parse_opt_dt};

#[derive(Debug, Deserialize)]
pub struct EvidenceQuery {
    pub evidence_type: Option<String>,
    pub resource_id: Option<String>,
    pub collection_status: Option<String>,
    pub search: Option<String>,
    /// Page size (default 50, max 500). `per_page` is an alias.
    pub limit: Option<i64>,
    pub per_page: Option<i64>,
    /// Rows to skip, so older evidence stays reachable past any page;
    /// or use 1-based `page` with `per_page`/`limit`.
    pub offset: Option<i64>,
    pub page: Option<i64>,
    /// collected_at (default, newest first) | evidence_type | resource_id
    pub sort: Option<String>,
    pub order: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ManualEvidenceQuery {
    pub control_id: Option<String>,
    pub common_control_id: Option<String>,
    pub search: Option<String>,
    pub limit: Option<i64>,
    pub per_page: Option<i64>,
    pub offset: Option<i64>,
    pub page: Option<i64>,
    /// created_at (default, newest first) | title | control_id
    pub sort: Option<String>,
    pub order: Option<String>,
}

fn evidence_order_by(sort: Option<&str>, order: Option<&str>) -> Result<String, ApiError> {
    let sort = sort
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("collected_at");
    let desc = match order.map(str::trim).filter(|v| !v.is_empty()) {
        None => sort == "collected_at",
        Some("desc") => true,
        Some("asc") => false,
        Some(other) => {
            return Err(ApiError::bad_request(format!(
                "order must be 'asc' or 'desc', got '{other}'"
            )));
        }
    };
    let dir = if desc { "DESC" } else { "ASC" };
    let primary = match sort {
        "collected_at" => format!("collected_at {dir}"),
        "evidence_type" => format!("evidence_type {dir}"),
        "resource_id" => format!("resource_id {dir}"),
        other => {
            return Err(ApiError::bad_request(format!(
                "sort must be one of collected_at, evidence_type, resource_id; got '{other}'"
            )));
        }
    };
    Ok(format!("{primary}, collected_at DESC, id DESC"))
}

fn manual_order_by(sort: Option<&str>, order: Option<&str>) -> Result<String, ApiError> {
    let sort = sort
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("created_at");
    let desc = match order.map(str::trim).filter(|v| !v.is_empty()) {
        None => sort == "created_at",
        Some("desc") => true,
        Some("asc") => false,
        Some(other) => {
            return Err(ApiError::bad_request(format!(
                "order must be 'asc' or 'desc', got '{other}'"
            )));
        }
    };
    let dir = if desc { "DESC" } else { "ASC" };
    let primary = match sort {
        "created_at" => format!("created_at {dir}"),
        "title" => format!("title {dir}"),
        "control_id" => format!("control_id {dir}"),
        other => {
            return Err(ApiError::bad_request(format!(
                "sort must be one of created_at, title, control_id; got '{other}'"
            )));
        }
    };
    Ok(format!("{primary}, created_at DESC, id DESC"))
}

#[derive(Debug, Deserialize)]
pub struct CreateManualEvidenceRequest {
    /// Framework requirement id. May be empty when `common_control_id` is
    /// set: one upload against a common control is reused for every mapped
    /// framework requirement.
    #[serde(default)]
    pub control_id: String,
    #[serde(default)]
    pub common_control_id: Option<String>,
    pub title: String,
    pub document_ref: String,
    #[serde(default = "default_file_type")]
    pub file_type: String,
    #[serde(default)]
    pub summary: String,
    pub expires_at: Option<DateTime<Utc>>,
}

fn default_file_type() -> String {
    "pdf".to_string()
}

fn decode_evidence_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<EvidenceRow> {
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
}

pub async fn list_evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<EvidenceQuery>,
) -> Result<(HeaderMap, Json<Vec<EvidenceRow>>), ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let page = resolve_page(q.limit, q.offset, q.page, q.per_page, MAX_EVIDENCE_LIMIT)?;
    let order_by = evidence_order_by(q.sort.as_deref(), q.order.as_deref())?;
    let conn = state.db.lock();

    // Filters run in SQL before LIMIT: previously the newest `limit` rows
    // were fetched first and filtered in memory, so matching older
    // evidence was unreachable.
    let mut where_sql = String::from("org_id = ? AND entity_id = ?");
    let mut args: Vec<rusqlite::types::Value> =
        vec![scope.org_id.clone().into(), scope.entity_id.clone().into()];
    for (column, value) in [
        ("evidence_type", clean(&q.evidence_type)),
        ("resource_id", clean(&q.resource_id)),
        ("collection_status", clean(&q.collection_status)),
    ] {
        if let Some(v) = value {
            where_sql.push_str(&format!(" AND {column} = ?"));
            args.push(v.into());
        }
    }
    if let Some(search) = clean(&q.search) {
        let pattern = like_pattern(&search.to_ascii_lowercase());
        where_sql.push_str(
            " AND (LOWER(evidence_type) LIKE ? ESCAPE '\\' OR LOWER(resource_id) LIKE ? ESCAPE '\\' \
              OR LOWER(resource_name) LIKE ? ESCAPE '\\' OR LOWER(source_plugin_id) LIKE ? ESCAPE '\\')",
        );
        for _ in 0..4 {
            args.push(pattern.clone().into());
        }
    }

    let total: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM evidence WHERE {where_sql}"),
            rusqlite::params_from_iter(args.iter()),
            |r| r.get(0),
        )
        .map_err(|e| ApiError::internal(format!("Failed counting evidence: {e}")))?;

    let mut stmt = conn
        .prepare(&format!(
            "SELECT id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at
             FROM evidence WHERE {where_sql} ORDER BY {order_by} LIMIT ? OFFSET ?"
        ))
        .map_err(|e| ApiError::internal(format!("Failed querying evidence: {e}")))?;
    args.push(page.limit.into());
    args.push(page.offset.into());
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), decode_evidence_row)
        .map_err(|e| ApiError::internal(format!("Failed iterating evidence: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Evidence decode error: {e}")))?;
    Ok((page_headers(total, page), Json(rows)))
}

pub async fn get_evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<EvidenceRow>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let conn = state.db.lock();
    let row = conn
        .query_row(
            "SELECT id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at
             FROM evidence WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
            params![&id, &scope.org_id, &scope.entity_id],
            decode_evidence_row,
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Failed fetching evidence: {e}")))?
        .ok_or_else(|| ApiError::not_found("Evidence record not found"))?;
    Ok(Json(row))
}

fn decode_manual_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ManualEvidenceRow> {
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
}

pub async fn list_manual_evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ManualEvidenceQuery>,
) -> Result<(HeaderMap, Json<Vec<ManualEvidenceRow>>), ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let page = resolve_page(q.limit, q.offset, q.page, q.per_page, MAX_EVIDENCE_LIMIT)?;
    let order_by = manual_order_by(q.sort.as_deref(), q.order.as_deref())?;
    let conn = state.db.lock();

    let mut where_sql = String::from("org_id = ? AND entity_id = ?");
    let mut args: Vec<rusqlite::types::Value> =
        vec![scope.org_id.clone().into(), scope.entity_id.clone().into()];
    for (column, value) in [
        ("control_id", clean(&q.control_id)),
        ("common_control_id", clean(&q.common_control_id)),
    ] {
        if let Some(v) = value {
            where_sql.push_str(&format!(" AND {column} = ?"));
            args.push(v.into());
        }
    }
    if let Some(search) = clean(&q.search) {
        let pattern = like_pattern(&search.to_ascii_lowercase());
        where_sql.push_str(
            " AND (LOWER(title) LIKE ? ESCAPE '\\' OR LOWER(control_id) LIKE ? ESCAPE '\\' \
              OR LOWER(document_ref) LIKE ? ESCAPE '\\' OR LOWER(summary) LIKE ? ESCAPE '\\')",
        );
        for _ in 0..4 {
            args.push(pattern.clone().into());
        }
    }

    let total: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM manual_evidence_uploads WHERE {where_sql}"),
            rusqlite::params_from_iter(args.iter()),
            |r| r.get(0),
        )
        .map_err(|e| ApiError::internal(format!("Failed counting manual evidence: {e}")))?;

    let mut stmt = conn
        .prepare(&format!(
            "SELECT id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at, common_control_id
             FROM manual_evidence_uploads WHERE {where_sql} ORDER BY {order_by} LIMIT ? OFFSET ?"
        ))
        .map_err(|e| ApiError::internal(format!("Failed querying manual evidence: {e}")))?;
    args.push(page.limit.into());
    args.push(page.offset.into());
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), decode_manual_row)
        .map_err(|e| ApiError::internal(format!("Failed iterating manual evidence: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Manual evidence decode error: {e}")))?;
    Ok((page_headers(total, page), Json(rows)))
}

pub async fn create_manual_evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateManualEvidenceRequest>,
) -> Result<(StatusCode, Json<ManualEvidenceRow>), ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    let scope = user.scope();

    let id = Uuid::new_v4().to_string();
    let now = now_iso();
    let exp_iso = req.expires_at.map(|dt| dt.to_rfc3339());
    let mut hasher = Sha256::new();
    hasher.update(
        format!(
            "{}|{}|{}|{}",
            req.control_id, req.title, req.document_ref, req.summary
        )
        .as_bytes(),
    );
    let content_hash = hex::encode(hasher.finalize());

    let cc_clean = req
        .common_control_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    // control_id stays populated for older readers: a common-control upload
    // stores the common control id there as well as in its own column.
    let ctrl_clean = if req.control_id.trim().is_empty() {
        cc_clean.clone().unwrap_or_default()
    } else {
        req.control_id.trim().to_string()
    };
    if ctrl_clean.is_empty() {
        return Err(ApiError::bad_request(
            "Either 'control_id' or 'common_control_id' is required",
        ));
    }
    {
        let conn = state.db.lock();
        conn.execute(
            "INSERT INTO manual_evidence_uploads (id, org_id, entity_id, control_id, common_control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, NULL, NULL, NULL, ?13)",
            params![
                &id,
                &scope.org_id,
                &scope.entity_id,
                &ctrl_clean,
                &cc_clean,
                req.title.trim(),
                req.document_ref.trim(),
                req.file_type.trim(),
                req.summary.trim(),
                &content_hash,
                &user.email,
                &exp_iso,
                &now
            ],
        )
        .map_err(|e| ApiError::internal(format!("Failed saving manual evidence: {e}")))?;

        let _ = append_audit_event(
            &conn,
            &scope.org_id,
            Some(&scope.entity_id),
            &user.email,
            "evidence.manual.create",
            &id,
            json!({"control_id": &ctrl_clean, "common_control_id": &cc_clean, "document_ref": req.document_ref}),
        );
    }

    let reg = state.registry.read().expect("registry poisoned").clone();
    let mut control_ids = vec![ctrl_clean.clone()];
    if let Some(cc) = &cc_clean
        && !control_ids.contains(cc)
    {
        control_ids.push(cc.clone());
    }
    let _ = evaluate_controls_for_tenant(
        &state.db,
        &scope,
        &reg,
        state.executor.as_ref(),
        state.extensions.as_ref(),
        &user.email,
        None,
        Some(&control_ids),
    )
    .await;

    let out = ManualEvidenceRow {
        id,
        control_id: ctrl_clean,
        common_control_id: cc_clean,
        title: req.title.trim().to_string(),
        document_ref: req.document_ref.trim().to_string(),
        file_type: req.file_type.trim().to_string(),
        summary: req.summary.trim().to_string(),
        content_hash,
        submitted_by: user.email,
        expires_at: req.expires_at,
        storage_key: None,
        original_filename: None,
        mime_type: None,
        size_bytes: None,
        created_at: parse_dt(&now),
    };
    Ok((StatusCode::CREATED, Json(out)))
}

pub async fn upload_manual_evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<ManualEvidenceRow>), ApiError> {
    let user = authenticate(&state, &headers)?;
    require_min_role(&user, Role::Editor)?;
    let scope = user.scope();

    let mut control_id = String::new();
    let mut common_control_id = String::new();
    let mut title = String::new();
    let mut summary = String::new();
    let mut expires_at: Option<DateTime<Utc>> = None;
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut original_filename = String::new();
    let mut mime_type = String::from("application/octet-stream");

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::new(e.status(), format!("Invalid multipart payload: {e}")))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            if let Some(fname) = field.file_name() {
                original_filename = sanitize_filename(fname);
            }
            if let Some(ct) = field.content_type() {
                mime_type = ct.to_string();
            }
            let data = field.bytes().await.map_err(|e| {
                ApiError::new(e.status(), format!("Failed reading uploaded file: {e}"))
            })?;
            if data.len() > state.settings.max_upload_bytes {
                return Err(ApiError::payload_too_large(format!(
                    "Uploaded file exceeds maximum allowed size of {} bytes",
                    state.settings.max_upload_bytes
                )));
            }
            file_bytes = Some(data.to_vec());
        } else {
            let txt = field.text().await.map_err(|e| {
                ApiError::new(e.status(), format!("Invalid form field '{name}': {e}"))
            })?;
            match name.as_str() {
                "control_id" => control_id = txt.trim().to_string(),
                "common_control_id" => common_control_id = txt.trim().to_string(),
                "title" => title = txt.trim().to_string(),
                "summary" => summary = txt.trim().to_string(),
                "expires_at" if !txt.trim().is_empty() => {
                    expires_at = DateTime::parse_from_rfc3339(txt.trim())
                        .ok()
                        .map(|d| d.with_timezone(&Utc));
                }
                _ => {}
            }
        }
    }

    let bytes = file_bytes.ok_or_else(|| ApiError::bad_request("Missing uploaded file"))?;
    if control_id.is_empty() {
        control_id = common_control_id.clone();
    }
    if control_id.is_empty() || title.is_empty() {
        return Err(ApiError::bad_request(
            "Fields 'control_id' (or 'common_control_id') and 'title' are required",
        ));
    }
    let common_control_id = (!common_control_id.is_empty()).then_some(common_control_id);
    if original_filename.is_empty() {
        original_filename = "evidence.pdf".to_string();
    }

    let ext = original_filename
        .rsplit('.')
        .next()
        .unwrap_or("bin")
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "pdf" | "md" | "docx" | "txt" | "csv" | "json" | "png" | "jpg" | "jpeg"
    ) {
        return Err(ApiError::bad_request(format!(
            "Unsupported manual evidence file extension '.{ext}'"
        )));
    }

    if state.settings.demo_workspace {
        // The demo shares a disk with the real workspace, so uploads into it are capped in total.
        let used: i64 = {
            let conn = state.db.lock();
            conn.query_row(
                "SELECT COALESCE(SUM(size_bytes), 0) FROM manual_evidence_uploads",
                [],
                |r| r.get(0),
            )
            .map_err(|e| ApiError::internal(format!("Failed checking demo upload usage: {e}")))?
        };
        let used = u64::try_from(used).unwrap_or(0);
        if used + bytes.len() as u64 > DEMO_UPLOAD_QUOTA_BYTES {
            return Err(ApiError::payload_too_large(
                "The demo workspace has reached its upload limit. Reset the demo data to free it up.",
            ));
        }
    }

    let id = Uuid::new_v4().to_string();
    let storage_key = format!(
        "orgs/{}/entities/{}/manual/{}_{}",
        scope.org_id, scope.entity_id, id, original_filename
    );
    let content_hash = state
        .storage
        .put(&storage_key, &bytes)
        .map_err(ApiError::internal)?;
    let size_bytes = i64::try_from(bytes.len()).unwrap_or(0);
    let now = now_iso();
    let exp_iso = expires_at.map(|d| d.to_rfc3339());
    let doc_ref = format!("upload://{original_filename}");

    {
        let conn = state.db.lock();
        conn.execute(
            "INSERT INTO manual_evidence_uploads (id, org_id, entity_id, control_id, common_control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                &id,
                &scope.org_id,
                &scope.entity_id,
                &control_id,
                &common_control_id,
                &title,
                &doc_ref,
                &ext,
                &summary,
                &content_hash,
                &user.email,
                &exp_iso,
                &storage_key,
                &original_filename,
                &mime_type,
                size_bytes,
                &now
            ],
        )
        .map_err(|e| ApiError::internal(format!("Failed storing manual evidence upload: {e}")))?;

        let _ = append_audit_event(
            &conn,
            &scope.org_id,
            Some(&scope.entity_id),
            &user.email,
            "evidence.manual.upload",
            &id,
            json!({"control_id": control_id, "common_control_id": common_control_id, "filename": original_filename, "sha256": content_hash}),
        );
    }

    let reg = state.registry.read().expect("registry poisoned").clone();
    let mut control_ids = vec![control_id.clone()];
    if let Some(cc) = &common_control_id
        && !control_ids.contains(cc)
    {
        control_ids.push(cc.clone());
    }
    let _ = evaluate_controls_for_tenant(
        &state.db,
        &scope,
        &reg,
        state.executor.as_ref(),
        state.extensions.as_ref(),
        &user.email,
        None,
        Some(&control_ids),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(ManualEvidenceRow {
            id,
            control_id,
            common_control_id,
            title,
            document_ref: doc_ref,
            file_type: ext,
            summary,
            content_hash,
            submitted_by: user.email,
            expires_at,
            storage_key: Some(storage_key),
            original_filename: Some(original_filename),
            mime_type: Some(mime_type),
            size_bytes: Some(size_bytes),
            created_at: parse_dt(&now),
        }),
    ))
}

pub async fn download_manual_evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();

    let row = {
        let conn = state.db.lock();
        conn.query_row(
            "SELECT id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at, common_control_id
             FROM manual_evidence_uploads WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
            params![&id, &scope.org_id, &scope.entity_id],
            decode_manual_row,
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Failed reading manual upload: {e}")))?
        .ok_or_else(|| ApiError::not_found("Manual evidence item not found"))?
    };

    let storage_key = row.storage_key.as_deref().ok_or_else(|| {
        ApiError::bad_request("This attestation record has no uploaded file blob")
    })?;
    let bytes = state
        .storage
        .get(storage_key)
        .map_err(|_| ApiError::not_found("Stored evidence blob missing on disk"))?;

    let safe_name = sanitize_filename(row.original_filename.as_deref().unwrap_or("evidence.bin"));
    let content_type = row
        .mime_type
        .unwrap_or_else(|| "application/octet-stream".to_string());

    let mut resp_headers = HeaderMap::new();
    if let Ok(ct) = HeaderValue::from_str(&content_type) {
        resp_headers.insert(header::CONTENT_TYPE, ct);
    }
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{safe_name}\"")) {
        resp_headers.insert(header::CONTENT_DISPOSITION, disp);
    }
    resp_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(chk) = HeaderValue::from_str(&row.content_hash) {
        resp_headers.insert("x-sampati-checksum-sha256", chk);
    }

    Ok((StatusCode::OK, resp_headers, bytes))
}
