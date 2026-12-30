use crate::db::compat::{OptionalExtension, params};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use chrono::{Duration, NaiveDate, Utc};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use uuid::Uuid;

use crate::api::AppState;
use crate::api::auth::{authenticate, require_min_role};
use crate::api::error::ApiError;
use crate::core::audit::append_audit_event;
use crate::core::posture::{compute_frameworks_summary, load_posture_history, posture_score};
use crate::core::security::Role;
use crate::db::{TenantScope, now_iso};

const SCOPES: [&str; 4] = [
    "controls:read",
    "findings:read",
    "evidence:read",
    "posture:read",
];

#[derive(Serialize)]
pub struct KeyMetadata {
    id: String,
    name: String,
    scopes: Vec<String>,
    expires_at: Option<String>,
    revoked_at: Option<String>,
    created_at: String,
}

#[derive(Deserialize)]
pub struct NewKey {
    name: String,
    scopes: Vec<String>,
    expires_at: Option<String>,
}

#[derive(Serialize)]
pub struct CreatedKey {
    #[serde(flatten)]
    metadata: KeyMetadata,
    key: String,
}

fn machine_key(
    state: &AppState,
    headers: &HeaderMap,
    required: &str,
) -> Result<TenantScope, ApiError> {
    let supplied = headers
        .get("x-sampati-api-key")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::unauthorized("API key required"))?;
    let mut parts = supplied.splitn(4, '_');
    if parts.next() != Some("sampati") || parts.next() != Some("k1") {
        return Err(ApiError::unauthorized("Invalid API key"));
    }
    let id = parts.next().unwrap_or_default();
    let secret = parts.next().unwrap_or_default();
    if parts.next().is_some() || Uuid::parse_str(id).is_err() || secret.len() != 43 {
        return Err(ApiError::unauthorized("Invalid API key"));
    }
    let conn = state.db.lock();
    let row: Option<(String, String, Vec<u8>, String)> = conn.query_row(
        "SELECT org_id, entity_id, secret_digest, scopes_json FROM api_keys WHERE id = ?1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > ?2)",
        params![id, now_iso()],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).optional().map_err(|e| ApiError::internal(format!("API key lookup failed: {e}")))?;
    let (org_id, entity_id, digest, scopes_json) =
        row.ok_or_else(|| ApiError::unauthorized("Invalid API key"))?;
    let mut mac = Hmac::<Sha256>::new_from_slice(state.settings.api_key_digest_secret.as_bytes())
        .map_err(|_| ApiError::internal("API key verifier unavailable"))?;
    mac.update(secret.as_bytes());
    mac.verify_slice(&digest)
        .map_err(|_| ApiError::unauthorized("Invalid API key"))?;
    let scopes: Vec<String> = serde_json::from_str(&scopes_json)
        .map_err(|_| ApiError::forbidden("API key scopes invalid"))?;
    if !scopes.iter().any(|s| s == required) {
        return Err(ApiError::forbidden("API key lacks required scope"));
    }
    let scope = TenantScope { org_id, entity_id };
    append_audit_event(
        &conn,
        &scope.org_id,
        Some(&scope.entity_id),
        &format!("api-key:{id}"),
        "api_key.use",
        required,
        json!({}),
    )
    .map_err(ApiError::internal)?;
    Ok(scope)
}

pub async fn create_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<NewKey>,
) -> Result<(StatusCode, Json<CreatedKey>), ApiError> {
    let admin = authenticate(&state, &headers)?;
    require_min_role(&admin, Role::Admin)?;
    let name = req.name.trim();
    if name.is_empty()
        || name.len() > 100
        || req.scopes.is_empty()
        || req.scopes.iter().any(|s| !SCOPES.contains(&s.as_str()))
    {
        return Err(ApiError::bad_request("Invalid name or scope"));
    }
    let mut scopes = req.scopes;
    scopes.sort();
    scopes.dedup();
    let expires_at = if let Some(ref expiry) = req.expires_at {
        let date = chrono::DateTime::parse_from_rfc3339(expiry)
            .map_err(|_| ApiError::bad_request("expires_at must be RFC3339"))?;
        if date.with_timezone(&Utc) <= Utc::now() {
            return Err(ApiError::bad_request("expires_at must be in the future"));
        }
        Some(date.with_timezone(&Utc).to_rfc3339())
    } else {
        None
    };
    let id = Uuid::new_v4().to_string();
    let mut random = [0u8; 32];
    rand::rng().fill_bytes(&mut random);
    use base64::Engine as _;
    let secret = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random);
    let key = format!("sampati_k1_{id}_{secret}");
    let mut mac = Hmac::<Sha256>::new_from_slice(state.settings.api_key_digest_secret.as_bytes())
        .map_err(|_| ApiError::internal("API key verifier unavailable"))?;
    mac.update(secret.as_bytes());
    let digest = mac.finalize().into_bytes();
    let now = now_iso();
    let metadata = KeyMetadata {
        id: id.clone(),
        name: name.to_string(),
        scopes,
        expires_at,
        revoked_at: None,
        created_at: now.clone(),
    };
    let conn = state.db.lock();
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let result = (|| -> Result<(), String> {
        conn.execute("INSERT INTO api_keys (id, org_id, entity_id, name, secret_digest, scopes_json, expires_at, created_at, created_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![&id, &admin.org_id, &admin.entity_id, name, &digest[..],
                serde_json::to_string(&metadata.scopes).map_err(|e| e.to_string())?, &metadata.expires_at, &now, &admin.id])
            .map_err(|e| e.to_string())?;
        append_audit_event(
            &conn,
            &admin.org_id,
            Some(&admin.entity_id),
            &admin.email,
            "api_key.create",
            &id,
            json!({"name": name, "scopes": &metadata.scopes}),
        )?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(ApiError::internal(err));
    }
    conn.execute_batch("COMMIT")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok((StatusCode::CREATED, Json(CreatedKey { metadata, key })))
}

pub async fn list_keys(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<KeyMetadata>>, ApiError> {
    let admin = authenticate(&state, &headers)?;
    require_min_role(&admin, Role::Admin)?;
    let conn = state.db.lock();
    let mut stmt = conn.prepare("SELECT id, name, scopes_json, expires_at, revoked_at, created_at FROM api_keys WHERE org_id = ?1 AND entity_id = ?2 ORDER BY created_at DESC, id DESC")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rows = stmt
        .query_map(params![admin.org_id, admin.entity_id], |r| {
            let raw: String = r.get(2)?;
            Ok(KeyMetadata {
                id: r.get(0)?,
                name: r.get(1)?,
                scopes: serde_json::from_str(&raw).unwrap_or_default(),
                expires_at: r.get(3)?,
                revoked_at: r.get(4)?,
                created_at: r.get(5)?,
            })
        })
        .map_err(|e| ApiError::internal(e.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rows))
}

pub async fn revoke_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let admin = authenticate(&state, &headers)?;
    require_min_role(&admin, Role::Admin)?;
    let conn = state.db.lock();
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let result = (|| -> Result<usize, String> {
        let changed = conn.execute("UPDATE api_keys SET revoked_at = ?1 WHERE id = ?2 AND org_id = ?3 AND entity_id = ?4 AND revoked_at IS NULL",
            params![now_iso(), &id, &admin.org_id, &admin.entity_id]).map_err(|e| e.to_string())?;
        if changed > 0 {
            append_audit_event(
                &conn,
                &admin.org_id,
                Some(&admin.entity_id),
                &admin.email,
                "api_key.revoke",
                &id,
                json!({}),
            )?;
        }
        Ok(changed)
    })();
    match result {
        Ok(0) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(ApiError::not_found("Active API key not found"))
        }
        Ok(_) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| ApiError::internal(e.to_string()))?;
            Ok(StatusCode::NO_CONTENT)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(ApiError::internal(e))
        }
    }
}

#[derive(Deserialize)]
pub struct PageQuery {
    limit: Option<i64>,
    offset: Option<i64>,
    framework: Option<String>,
    status: Option<String>,
    evidence_type: Option<String>,
    resource_id: Option<String>,
    control_id: Option<String>,
}

fn page(q: &PageQuery) -> Result<(i64, i64), ApiError> {
    let limit = q.limit.unwrap_or(50);
    let offset = q.offset.unwrap_or(0);
    if !(1..=100).contains(&limit) || !(0..=100_000).contains(&offset) {
        return Err(ApiError::bad_request(
            "limit must be 1..100 and offset 0..100000",
        ));
    }
    Ok((limit, offset))
}

pub async fn controls(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PageQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    machine_key(&state, &headers, "controls:read")?;
    let (limit, offset) = page(&q)?;
    let conn = state.db.lock();
    let mut stmt = conn.prepare("SELECT id, control_id, framework, framework_version, title, description, category, severity, requires, citations, remediation FROM controls WHERE (?1 IS NULL OR framework = ?1) ORDER BY framework, framework_version, control_id, id LIMIT ?2 OFFSET ?3")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rows = stmt
        .query_map(params![q.framework, limit, offset], |r| {
            let requires: String = r.get(8)?;
            let citations: String = r.get(9)?;
            Ok(
                json!({"id": r.get::<_, String>(0)?, "control_id": r.get::<_, String>(1)?,
            "framework": r.get::<_, String>(2)?, "framework_version": r.get::<_, String>(3)?,
            "title": r.get::<_, String>(4)?, "description": r.get::<_, String>(5)?,
            "category": r.get::<_, String>(6)?, "severity": r.get::<_, String>(7)?,
            "requires": serde_json::from_str::<Value>(&requires).unwrap_or(Value::Null),
            "citations": serde_json::from_str::<Value>(&citations).unwrap_or(Value::Null),
            "remediation": r.get::<_, String>(10)?}),
            )
        })
        .map_err(|e| ApiError::internal(e.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rows))
}

pub async fn control(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    machine_key(&state, &headers, "controls:read")?;
    let conn = state.db.lock();
    let row = conn.query_row("SELECT id, control_id, framework, framework_version, title, description, category, severity, requires, citations, remediation FROM controls WHERE id = ?1",
        params![id], |r| { let requires: String = r.get(8)?; let citations: String = r.get(9)?;
            Ok(json!({"id": r.get::<_, String>(0)?, "control_id": r.get::<_, String>(1)?, "framework": r.get::<_, String>(2)?,
                "framework_version": r.get::<_, String>(3)?, "title": r.get::<_, String>(4)?, "description": r.get::<_, String>(5)?,
                "category": r.get::<_, String>(6)?, "severity": r.get::<_, String>(7)?,
                "requires": serde_json::from_str::<Value>(&requires).unwrap_or(Value::Null),
                "citations": serde_json::from_str::<Value>(&citations).unwrap_or(Value::Null), "remediation": r.get::<_, String>(10)?}))
        }).optional().map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("Control not found"))?;
    Ok(Json(row))
}

pub async fn findings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PageQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let scope = machine_key(&state, &headers, "findings:read")?;
    let (limit, offset) = page(&q)?;
    let conn = state.db.lock();
    let mut stmt = conn.prepare("SELECT id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, first_seen, last_seen FROM findings WHERE org_id = ?1 AND entity_id = ?2 AND (?3 IS NULL OR framework = ?3) AND (?4 IS NULL OR status = ?4) ORDER BY last_seen DESC, id DESC LIMIT ?5 OFFSET ?6")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rows = stmt.query_map(params![scope.org_id, scope.entity_id, q.framework, q.status, limit, offset], |r| {
        Ok(json!({"id": r.get::<_, String>(0)?, "framework": r.get::<_, String>(1)?, "framework_version": r.get::<_, String>(2)?,
            "control_id": r.get::<_, String>(3)?, "control_title": r.get::<_, String>(4)?, "severity": r.get::<_, String>(5)?,
            "resource_id": r.get::<_, String>(6)?, "status": r.get::<_, String>(7)?, "reason": r.get::<_, String>(8)?,
            "remediation": r.get::<_, String>(9)?, "first_seen": r.get::<_, String>(10)?, "last_seen": r.get::<_, String>(11)?}))
    }).map_err(|e| ApiError::internal(e.to_string()))?
      .collect::<Result<Vec<_>, _>>().map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rows))
}

pub async fn finding(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let scope = machine_key(&state, &headers, "findings:read")?;
    let conn = state.db.lock();
    let row = conn.query_row("SELECT id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, first_seen, last_seen FROM findings WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
        params![id, scope.org_id, scope.entity_id], |r| Ok(json!({"id": r.get::<_, String>(0)?, "framework": r.get::<_, String>(1)?,
            "framework_version": r.get::<_, String>(2)?, "control_id": r.get::<_, String>(3)?, "control_title": r.get::<_, String>(4)?,
            "severity": r.get::<_, String>(5)?, "resource_id": r.get::<_, String>(6)?, "status": r.get::<_, String>(7)?,
            "reason": r.get::<_, String>(8)?, "remediation": r.get::<_, String>(9)?,
            "first_seen": r.get::<_, String>(10)?, "last_seen": r.get::<_, String>(11)?})))
        .optional().map_err(|e| ApiError::internal(e.to_string()))?.ok_or_else(|| ApiError::not_found("Finding not found"))?;
    Ok(Json(row))
}

pub async fn evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PageQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let scope = machine_key(&state, &headers, "evidence:read")?;
    let (limit, offset) = page(&q)?;
    let conn = state.db.lock();
    let mut stmt = conn.prepare("SELECT id, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, content_hash, supersedes_id, collected_at FROM evidence WHERE org_id = ?1 AND entity_id = ?2 AND (?3 IS NULL OR evidence_type = ?3) AND (?4 IS NULL OR resource_id = ?4) ORDER BY collected_at DESC, id DESC LIMIT ?5 OFFSET ?6")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rows = stmt.query_map(params![scope.org_id, scope.entity_id, q.evidence_type, q.resource_id, limit, offset], |r| {
        Ok(json!({"id": r.get::<_, String>(0)?, "source_plugin_id": r.get::<_, String>(1)?, "evidence_type": r.get::<_, String>(2)?,
            "resource_id": r.get::<_, String>(3)?, "resource_name": r.get::<_, String>(4)?, "collection_status": r.get::<_, String>(5)?,
            "content_hash": r.get::<_, String>(6)?, "supersedes_id": r.get::<_, Option<String>>(7)?, "collected_at": r.get::<_, String>(8)?}))
    }).map_err(|e| ApiError::internal(e.to_string()))?
      .collect::<Result<Vec<_>, _>>().map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rows))
}

pub async fn evidence_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let scope = machine_key(&state, &headers, "evidence:read")?;
    let conn = state.db.lock();
    let row = conn.query_row("SELECT id, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, content_hash, supersedes_id, collected_at FROM evidence WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
        params![id, scope.org_id, scope.entity_id], |r| Ok(json!({"id": r.get::<_, String>(0)?, "source_plugin_id": r.get::<_, String>(1)?,
            "evidence_type": r.get::<_, String>(2)?, "resource_id": r.get::<_, String>(3)?, "resource_name": r.get::<_, String>(4)?,
            "collection_status": r.get::<_, String>(5)?, "content_hash": r.get::<_, String>(6)?,
            "supersedes_id": r.get::<_, Option<String>>(7)?, "collected_at": r.get::<_, String>(8)?})))
        .optional().map_err(|e| ApiError::internal(e.to_string()))?.ok_or_else(|| ApiError::not_found("Evidence not found"))?;
    Ok(Json(row))
}

pub async fn manual_evidence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PageQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let scope = machine_key(&state, &headers, "evidence:read")?;
    let (limit, offset) = page(&q)?;
    let conn = state.db.lock();
    let mut stmt = conn.prepare("SELECT id, control_id, title, file_type, summary, content_hash, expires_at, created_at FROM manual_evidence_uploads WHERE org_id = ?1 AND entity_id = ?2 AND (?3 IS NULL OR control_id = ?3) ORDER BY created_at DESC, id DESC LIMIT ?4 OFFSET ?5")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rows = stmt.query_map(params![scope.org_id, scope.entity_id, q.control_id, limit, offset], |r| {
        Ok(json!({"id": r.get::<_, String>(0)?, "control_id": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?,
            "file_type": r.get::<_, String>(3)?, "summary": r.get::<_, String>(4)?, "content_hash": r.get::<_, String>(5)?,
            "expires_at": r.get::<_, Option<String>>(6)?, "created_at": r.get::<_, String>(7)?}))
    }).map_err(|e| ApiError::internal(e.to_string()))?
      .collect::<Result<Vec<_>, _>>().map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rows))
}

pub async fn manual_evidence_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let scope = machine_key(&state, &headers, "evidence:read")?;
    let conn = state.db.lock();
    let row = conn.query_row("SELECT id, control_id, title, file_type, summary, content_hash, expires_at, created_at FROM manual_evidence_uploads WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
        params![id, scope.org_id, scope.entity_id], |r| Ok(json!({"id": r.get::<_, String>(0)?, "control_id": r.get::<_, String>(1)?,
            "title": r.get::<_, String>(2)?, "file_type": r.get::<_, String>(3)?, "summary": r.get::<_, String>(4)?,
            "content_hash": r.get::<_, String>(5)?, "expires_at": r.get::<_, Option<String>>(6)?, "created_at": r.get::<_, String>(7)?})))
        .optional().map_err(|e| ApiError::internal(e.to_string()))?.ok_or_else(|| ApiError::not_found("Manual evidence not found"))?;
    Ok(Json(row))
}

pub async fn posture(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let scope = machine_key(&state, &headers, "posture:read")?;
    let conn = state.db.lock();
    let (frameworks, total, passing) =
        compute_frameworks_summary(&conn, &scope.org_id, &scope.entity_id)
            .map_err(ApiError::internal)?;
    Ok(Json(
        json!({"overall_posture_score": posture_score(passing, total), "total_controls": total,
        "pass_count": passing, "frameworks": frameworks}),
    ))
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    from: Option<String>,
    to: Option<String>,
    framework: Option<String>,
}

pub async fn posture_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<Value>, ApiError> {
    let scope = machine_key(&state, &headers, "posture:read")?;
    let to = match q.to {
        Some(v) => NaiveDate::parse_from_str(&v, "%Y-%m-%d")
            .map_err(|_| ApiError::bad_request("Invalid to date"))?,
        None => Utc::now().date_naive(),
    };
    let from = match q.from {
        Some(v) => NaiveDate::parse_from_str(&v, "%Y-%m-%d")
            .map_err(|_| ApiError::bad_request("Invalid from date"))?,
        None => to - Duration::days(29),
    };
    if from > to || (to - from).num_days() > 365 {
        return Err(ApiError::bad_request("Date range must be 1..366 days"));
    }
    let conn = state.db.lock();
    let result = load_posture_history(&conn, &scope, from, to, q.framework.as_deref())
        .map_err(ApiError::internal)?;
    Ok(Json(json!(result)))
}
