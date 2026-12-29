use axum::http::{HeaderMap, Method, StatusCode};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::contracts::ControlDefinition;
use crate::db::FindingRow;

#[derive(Debug, Clone)]
pub struct AuditEventNotification {
    pub id: String,
    pub org_id: String,
    pub entity_id: Option<String>,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub metadata: Value,
    pub at: String,
}

pub trait AuditEventObserver: Send + Sync {
    fn on_audit_event(&self, event: &AuditEventNotification);
}

/// Extension hooks implemented by Enterprise Edition (`sampati-enterprise`, PCL)
/// while Community Edition (`sampati-ce`, AGPL-3.0-or-later) uses `NoopExtensionHooks`.
///
/// Every method MUST keep a safe default implementation so CE upgrades never break
/// downstream Enterprise crates when new hooks are added.
pub trait AppExtensionHooks: Send + Sync {
    fn edition(&self) -> &'static str {
        "community"
    }

    fn capabilities(&self) -> Value {
        json!({})
    }

    fn on_request(
        &self,
        _headers: &HeaderMap,
        _method: &Method,
        _path: &str,
    ) -> Result<(), (StatusCode, String)> {
        Ok(())
    }

    fn on_before_create_org(&self, _conn: &Connection) -> Result<(), (StatusCode, String)> {
        Ok(())
    }

    fn on_before_create_entity(
        &self,
        _conn: &Connection,
        _org_id: &str,
    ) -> Result<(), (StatusCode, String)> {
        Ok(())
    }

    fn on_before_create_user(
        &self,
        _conn: &Connection,
        _org_id: &str,
    ) -> Result<(), (StatusCode, String)> {
        Ok(())
    }

    fn on_before_sync_framework(
        &self,
        _conn: &Connection,
        _framework: &str,
    ) -> Result<(), (StatusCode, String)> {
        Ok(())
    }

    fn on_finding_recorded(&self, _control: &ControlDefinition, _finding: &FindingRow) {}
}

#[derive(Debug, Default)]
pub struct NoopExtensionHooks;

impl AppExtensionHooks for NoopExtensionHooks {}
