use crate::db::compat::{OptionalExtension, params};
use axum::Json;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::AppState;
use crate::api::auth::{authenticate, require_min_role};
use crate::api::error::ApiError;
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
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct ManualEvidenceQuery {
    pub control_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateManualEvidenceRequest {
    pub control_id: String,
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

fn decode_evidence_row(r: &crate::db::compat::Row<'_>) -> crate::db::compat::Result<EvidenceRow> {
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
) -> Result<Json<Vec<EvidenceRow>>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let limit = q.limit.unwrap_or(200).clamp(1, 500);

    let conn = state.db.lock();
    let mut stmt = conn
        .prepare(
            "SELECT id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at
             FROM evidence WHERE org_id = ?1 AND entity_id = ?2
             ORDER BY collected_at DESC LIMIT ?3",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying evidence: {e}")))?;
    let rows = stmt
        .query_map(
            params![&scope.org_id, &scope.entity_id, limit],
            decode_evidence_row,
        )
        .map_err(|e| ApiError::internal(format!("Failed iterating evidence: {e}")))?;

    let mut out = Vec::new();
    for item in rows {
        let ev = item.map_err(|e| ApiError::internal(format!("Evidence decode error: {e}")))?;
        if let Some(ref et) = q.evidence_type
            && !et.trim().is_empty()
            && &ev.evidence_type != et
        {
            continue;
        }
        if let Some(ref rid) = q.resource_id
            && !rid.trim().is_empty()
            && &ev.resource_id != rid
        {
            continue;
        }
        out.push(ev);
    }
    Ok(Json(out))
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

fn decode_manual_row(
    r: &crate::db::compat::Row<'_>,
) -> crate::db::compat::Result<ManualEvidenceRow> {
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
    })
}

pub async fn list_manual_evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ManualEvidenceQuery>,
) -> Result<Json<Vec<ManualEvidenceRow>>, ApiError> {
    let user = authenticate(&state, &headers)?;
    let scope = user.scope();
    let conn = state.db.lock();
    let mut stmt = conn
        .prepare(
            "SELECT id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at
             FROM manual_evidence_uploads WHERE org_id = ?1 AND entity_id = ?2
             ORDER BY created_at DESC",
        )
        .map_err(|e| ApiError::internal(format!("Failed querying manual evidence: {e}")))?;

    let rows = stmt
        .query_map(params![&scope.org_id, &scope.entity_id], decode_manual_row)
        .map_err(|e| ApiError::internal(format!("Failed iterating manual evidence: {e}")))?;

    let mut out = Vec::new();
    for item in rows {
        let row =
            item.map_err(|e| ApiError::internal(format!("Manual evidence decode error: {e}")))?;
        if let Some(ref cid) = q.control_id
            && !cid.trim().is_empty()
            && &row.control_id != cid
        {
            continue;
        }
        out.push(row);
    }
    Ok(Json(out))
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

    let ctrl_clean = req.control_id.trim().to_string();
    {
        let conn = state.db.lock();
        conn.execute(
            "INSERT INTO manual_evidence_uploads (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, NULL, NULL, NULL, ?12)",
            params![
                &id,
                &scope.org_id,
                &scope.entity_id,
                &ctrl_clean,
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
            json!({"control_id": &ctrl_clean, "document_ref": req.document_ref}),
        );
    }

    let reg = state.registry.read().expect("registry poisoned").clone();
    let control_ids = vec![ctrl_clean.clone()];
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
    if control_id.is_empty() || title.is_empty() {
        return Err(ApiError::bad_request(
            "Fields 'control_id' and 'title' are required",
        ));
    }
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
            "INSERT INTO manual_evidence_uploads (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                &id,
                &scope.org_id,
                &scope.entity_id,
                &control_id,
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
            json!({"control_id": control_id, "filename": original_filename, "sha256": content_hash}),
        );
    }

    let reg = state.registry.read().expect("registry poisoned").clone();
    let control_ids = vec![control_id.clone()];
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
            "SELECT id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at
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
