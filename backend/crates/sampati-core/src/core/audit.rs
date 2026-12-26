use rusqlite::{Connection, params};
use serde_json::Value;
use uuid::Uuid;

use crate::contracts::redact_secrets_value;
use crate::db::now_iso;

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
    Ok(id)
}
