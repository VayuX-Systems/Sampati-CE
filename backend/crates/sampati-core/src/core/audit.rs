use std::sync::{Arc, RwLock};

use crate::db::compat::{Connection, params};
use serde_json::Value;
use uuid::Uuid;

use crate::contracts::redact_secrets_value;
use crate::core::extensions::{AuditEventNotification, AuditEventObserver};
use crate::db::now_iso;

static AUDIT_OBSERVER: RwLock<Option<Arc<dyn AuditEventObserver>>> = RwLock::new(None);

pub fn register_audit_observer(observer: Option<Arc<dyn AuditEventObserver>>) {
    if let Ok(mut guard) = AUDIT_OBSERVER.write() {
        *guard = observer;
    }
}

pub fn append_audit_event(
    conn: &Connection,
    org_id: &str,
    entity_id: Option<&str>,
    actor: &str,
    action: &str,
    target: &str,
    metadata: Value,
) -> Result<String, String> {
    let id = Uuid::new_v4().to_string();
    let redacted = redact_secrets_value(&metadata, &[]);
    let meta_str = serde_json::to_string(&redacted)
        .map_err(|e| format!("Failed serializing metadata: {e}"))?;
    let at = now_iso();
    conn.execute(
        "INSERT INTO audit_events (id, org_id, entity_id, actor, action, target, metadata_json, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            &id, org_id, entity_id, actor, action, target, &meta_str, &at
        ],
    )
    .map_err(|e| format!("Failed inserting audit event: {e}"))?;

    if let Ok(guard) = AUDIT_OBSERVER.read()
        && let Some(ref obs) = *guard
    {
        obs.on_audit_event(&AuditEventNotification {
            id: id.clone(),
            org_id: org_id.to_string(),
            entity_id: entity_id.map(ToString::to_string),
            actor: actor.to_string(),
            action: action.to_string(),
            target: target.to_string(),
            metadata: redacted,
            at,
        });
    }

    Ok(id)
}
