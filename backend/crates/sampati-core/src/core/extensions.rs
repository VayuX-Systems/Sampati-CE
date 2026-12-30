use crate::db::compat::Connection;
use axum::http::{HeaderMap, Method, StatusCode};
use serde_json::{Value, json};

use crate::contracts::ControlDefinition;
use crate::core::security::Role;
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

    /// Enterprise multi-client: resolve which client (entity) this
    /// request is acting on, and the caller's effective role for that
    /// client. Community has a single entity and always returns
    /// `None`, so the caller's default entity and role stand.
    /// Enterprise reads the active-client selection (cookie/header),
    /// validates the entity belongs to the caller's firm and that the
    /// caller may access it, and returns it; every entity-scoped
    /// query (findings, evidence, connectors, exports, posture) then
    /// follows the selected client with no per-route changes.
    /// Returning `None` must always be safe (stale/foreign selection
    /// falls back to the default entity, never errors or leaks).
    #[allow(clippy::too_many_arguments)]
    fn resolve_active_entity(
        &self,
        _conn: &Connection,
        _headers: &HeaderMap,
        _user_id: &str,
        _org_id: &str,
        _default_entity_id: &str,
        _role: Role,
    ) -> Option<(String, Role)> {
        None
    }

    /// Enterprise per-client frameworks: when a client has frameworks
    /// assigned, only those frameworks' controls/findings/posture are
    /// that client's. `None` means no assignment filter (Community,
    /// or a client with nothing assigned yet).
    fn entity_framework_filter(&self, _conn: &Connection, _entity_id: &str) -> Option<Vec<String>> {
        None
    }
}

#[derive(Debug, Default)]
pub struct NoopExtensionHooks;

impl AppExtensionHooks for NoopExtensionHooks {}
