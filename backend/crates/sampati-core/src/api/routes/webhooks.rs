use crate::db::compat::{OptionalExtension, params};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::api::AppState;
use crate::api::auth::{authenticate, require_min_role};
use crate::api::error::ApiError;
use crate::core::audit::append_audit_event;
use crate::core::crypto::store_encrypted_secret;
use crate::core::security::Role;
use crate::core::webhooks::validate_destination;
use crate::db::now_iso;

const EVENTS: [&str; 3] = ["finding.created", "evidence.collected", "posture.changed"];

#[derive(Deserialize)]
pub struct NewSubscription {
    destination_url: String,
    events: Vec<String>,
}

#[derive(Serialize)]
pub struct Subscription {
    id: String,
    destination_url: String,
    events: Vec<String>,
    enabled: bool,
    created_at: String,
}

#[derive(Serialize)]
pub struct CreatedSubscription {
    #[serde(flatten)]
    subscription: Subscription,
    signing_secret: String,
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<NewSubscription>,
) -> Result<(StatusCode, Json<CreatedSubscription>), ApiError> {
    let admin = authenticate(&state, &headers)?;
    require_min_role(&admin, Role::Admin)?;
    let mut events = req.events;
    events.sort();
    events.dedup();
    if events.is_empty() || events.iter().any(|e| !EVENTS.contains(&e.as_str())) {
        return Err(ApiError::bad_request("Invalid webhook event selection"));
    }
    let url = validate_destination(&req.destination_url)
        .await
        .map_err(ApiError::bad_request)?;
    use base64::Engine as _;
    use rand::RngCore;
    let mut secret = [0u8; 32];
    rand::rng().fill_bytes(&mut secret);
    let signing_secret = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret);
    let scope = admin.scope();
    let conn = state.db.lock();
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let id = Uuid::new_v4().to_string();
    let now = now_iso();
    let result = (|| -> Result<(), String> {
        let (secret_id, _) =
            store_encrypted_secret(&conn, &scope, &state.keyring, &signing_secret)?;
        conn.execute("INSERT INTO webhook_subscriptions (id, org_id, entity_id, destination_url, secret_id, events_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![&id, &scope.org_id, &scope.entity_id, url.as_str(), secret_id,
                serde_json::to_string(&events).map_err(|e| e.to_string())?, &now])
            .map_err(|e| e.to_string())?;
        append_audit_event(
            &conn,
            &scope.org_id,
            Some(&scope.entity_id),
            &admin.email,
            "webhook.create",
            &id,
            json!({"events": &events}),
        )?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(ApiError::internal(err));
    }
    conn.execute_batch("COMMIT")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedSubscription {
            subscription: Subscription {
                id,
                destination_url: url.to_string(),
                events,
                enabled: true,
                created_at: now,
            },
            signing_secret,
        }),
    ))
}

pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<Subscription>>, ApiError> {
    let admin = authenticate(&state, &headers)?;
    require_min_role(&admin, Role::Admin)?;
    let conn = state.db.lock();
    let mut stmt = conn.prepare("SELECT id, destination_url, events_json, enabled, created_at FROM webhook_subscriptions WHERE org_id = ?1 AND entity_id = ?2 ORDER BY created_at DESC, id DESC")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rows = stmt
        .query_map(params![admin.org_id, admin.entity_id], |r| {
            let raw: String = r.get(2)?;
            Ok(Subscription {
                id: r.get(0)?,
                destination_url: r.get(1)?,
                events: serde_json::from_str(&raw).unwrap_or_default(),
                enabled: r.get::<_, i64>(3)? != 0,
                created_at: r.get(4)?,
            })
        })
        .map_err(|e| ApiError::internal(e.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rows))
}

pub async fn disable(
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
        let changed = conn.execute("UPDATE webhook_subscriptions SET enabled = 0 WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3 AND enabled = 1",
            params![&id, &admin.org_id, &admin.entity_id]).map_err(|e| e.to_string())?;
        if changed > 0 {
            conn.execute("UPDATE webhook_attempts SET outcome = 'disabled' WHERE delivery_id IN (SELECT id FROM webhook_deliveries WHERE subscription_id = ?1) AND outcome = 'started'",
                params![&id]).map_err(|e| e.to_string())?;
            conn.execute("UPDATE webhook_deliveries SET status = 'disabled', lease_token = NULL, lease_until = NULL, finished_at = ?1 WHERE subscription_id = ?2 AND status IN ('pending', 'leased')",
                params![now_iso(), &id]).map_err(|e| e.to_string())?;
            append_audit_event(
                &conn,
                &admin.org_id,
                Some(&admin.entity_id),
                &admin.email,
                "webhook.disable",
                &id,
                json!({}),
            )?;
        }
        Ok(changed)
    })();
    match result {
        Ok(0) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(ApiError::not_found("Enabled webhook not found"))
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

#[derive(Serialize)]
pub struct Delivery {
    id: String,
    event_id: String,
    event_type: String,
    status: String,
    attempts: i64,
    next_attempt_at: String,
    finished_at: Option<String>,
}

pub async fn deliveries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Vec<Delivery>>, ApiError> {
    let admin = authenticate(&state, &headers)?;
    require_min_role(&admin, Role::Admin)?;
    let conn = state.db.lock();
    let exists: bool = conn
        .query_row(
            "SELECT 1 FROM webhook_subscriptions WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
            params![&id, &admin.org_id, &admin.entity_id],
            |_| Ok(true),
        )
        .optional()
        .map_err(|e| ApiError::internal(e.to_string()))?
        .unwrap_or(false);
    if !exists {
        return Err(ApiError::not_found("Webhook not found"));
    }
    let mut stmt = conn.prepare("SELECT d.id, d.event_id, e.event_type, d.status, d.attempts, d.next_attempt_at, d.finished_at FROM webhook_deliveries d JOIN webhook_events e ON e.id = d.event_id WHERE d.subscription_id = ?1 ORDER BY e.created_at DESC, d.id DESC LIMIT 100")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rows = stmt
        .query_map(params![id], |r| {
            Ok(Delivery {
                id: r.get(0)?,
                event_id: r.get(1)?,
                event_type: r.get(2)?,
                status: r.get(3)?,
                attempts: r.get(4)?,
                next_attempt_at: r.get(5)?,
                finished_at: r.get(6)?,
            })
        })
        .map_err(|e| ApiError::internal(e.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rows))
}

#[derive(Serialize)]
pub struct Attempt {
    number: i64,
    attempted_at: String,
    http_status: Option<i64>,
    outcome: String,
}

pub async fn attempts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Vec<Attempt>>, ApiError> {
    let admin = authenticate(&state, &headers)?;
    require_min_role(&admin, Role::Admin)?;
    let conn = state.db.lock();
    let mut stmt = conn.prepare("SELECT a.attempt_number, a.attempted_at, a.http_status, a.outcome FROM webhook_attempts a JOIN webhook_deliveries d ON d.id = a.delivery_id JOIN webhook_subscriptions s ON s.id = d.subscription_id WHERE d.id = ?1 AND s.org_id = ?2 AND s.entity_id = ?3 ORDER BY a.attempt_number DESC")
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rows = stmt
        .query_map(params![id, admin.org_id, admin.entity_id], |r| {
            Ok(Attempt {
                number: r.get(0)?,
                attempted_at: r.get(1)?,
                http_status: r.get(2)?,
                outcome: r.get(3)?,
            })
        })
        .map_err(|e| ApiError::internal(e.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(rows))
}
