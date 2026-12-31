use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SCHEMA_SQL: &str = include_str!("schema.sql");
const INTEGRATION_V2_SQL: &str = include_str!("integration_v2.sql");

#[derive(Debug, Clone)]
pub struct TenantScope {
    pub org_id: String,
    pub entity_id: String,
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating DB directory: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("Failed opening SQLite DB: {e}"))?;
        Self::init_conn(conn)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn =
            Connection::open_in_memory().map_err(|e| format!("Failed opening memory DB: {e}"))?;
        Self::init_conn(conn)
    }

    fn init_conn(conn: Connection) -> Result<Self, String> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| format!("Failed configuring SQLite pragmas: {e}"))?;
        let current: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| format!("Failed reading SQLite user_version: {e}"))?;
        if current > Self::CURRENT_SCHEMA_VERSION {
            return Err(format!(
                "Database schema version {current} is newer than supported version {}; refusing to downgrade.",
                Self::CURRENT_SCHEMA_VERSION
            ));
        }

        conn.execute_batch(SCHEMA_SQL)
            .map_err(|e| format!("Failed initializing SQLite schema: {e}"))?;
        Self::run_migrations(&conn, current)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub const CURRENT_SCHEMA_VERSION: i64 = 7;

    fn run_migrations(conn: &Connection, current: i64) -> Result<(), String> {
        if current < 1 {
            conn.execute_batch("BEGIN IMMEDIATE;")
                .map_err(|e| format!("Failed starting migration transaction: {e}"))?;
            let res = Self::migrate_installed_plugins_columns(conn).and_then(|()| {
                conn.execute_batch("PRAGMA user_version = 1;")
                    .map_err(|e| format!("Failed updating SQLite user_version to 1: {e}"))
            });
            match res {
                Ok(()) => {
                    conn.execute_batch("COMMIT;")
                        .map_err(|e| format!("Failed committing migration transaction: {e}"))?;
                }
                Err(err) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                    return Err(err);
                }
            }
        }
        if current < 2 {
            conn.execute_batch("BEGIN IMMEDIATE;")
                .map_err(|e| format!("Failed starting integration migration: {e}"))?;
            let result = conn
                .execute_batch(INTEGRATION_V2_SQL)
                .and_then(|_| conn.execute_batch("PRAGMA user_version = 2;"));
            if let Err(err) = result {
                let _ = conn.execute_batch("ROLLBACK;");
                return Err(format!("Failed migrating integration tables: {err}"));
            }
            conn.execute_batch("COMMIT;")
                .map_err(|e| format!("Failed committing integration migration: {e}"))?;
        }
        if current < 3 {
            conn.execute_batch("BEGIN IMMEDIATE;")
                .map_err(|e| format!("Failed starting common-control migration: {e}"))?;
            let result = Self::migrate_manual_evidence_common_control(conn).and_then(|()| {
                conn.execute_batch("PRAGMA user_version = 3;")
                    .map_err(|e| format!("Failed updating SQLite user_version to 3: {e}"))
            });
            match result {
                Ok(()) => {
                    conn.execute_batch("COMMIT;")
                        .map_err(|e| format!("Failed committing migration transaction: {e}"))?;
                }
                Err(err) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                    return Err(err);
                }
            }
        }
        if current < 4 {
            // Auto-mapping tables (review queue + plugin provenance) ship in
            // schema.sql as CREATE TABLE IF NOT EXISTS, which already ran
            // above; this step only records the version.
            conn.execute_batch("PRAGMA user_version = 4;")
                .map_err(|e| format!("Failed updating SQLite user_version to 4: {e}"))?;
        }
        if current < 5 {
            // Citation-architecture tables (framework metadata + clauses)
            // ship in schema.sql as CREATE TABLE IF NOT EXISTS, which
            // already ran above; this step only records the version.
            conn.execute_batch("PRAGMA user_version = 5;")
                .map_err(|e| format!("Failed updating SQLite user_version to 5: {e}"))?;
        }
        if current < 6 {
            // users.token_version: session generation bumped on password
            // reset/change so every older session is revoked at once.
            Self::migrate_users_token_version(conn)?;
            conn.execute_batch("PRAGMA user_version = 6;")
                .map_err(|e| format!("Failed updating SQLite user_version to 6: {e}"))?;
        }
        if current < 7 {
            // revoked_plugin_versions ships in schema.sql as CREATE TABLE IF
            // NOT EXISTS, which already ran above; record the version only.
            conn.execute_batch("PRAGMA user_version = 7;")
                .map_err(|e| format!("Failed updating SQLite user_version to 7: {e}"))?;
        }
        Ok(())
    }

    fn migrate_users_token_version(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(users)")
            .map_err(|e| format!("Failed inspecting users columns: {e}"))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing users columns: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        if !existing.contains("token_version") {
            conn.execute(
                "ALTER TABLE users ADD COLUMN token_version INTEGER NOT NULL DEFAULT 0",
                [],
            )
            .map_err(|e| format!("Failed adding token_version to users: {e}"))?;
        }
        Ok(())
    }

    /// Manual evidence may be uploaded once against a common control instead
    /// of (or as well as) a single framework requirement.
    fn migrate_manual_evidence_common_control(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(manual_evidence_uploads)")
            .map_err(|e| format!("Failed inspecting manual_evidence_uploads columns: {e}"))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing manual_evidence_uploads columns: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        if !existing.contains("common_control_id") {
            conn.execute(
                "ALTER TABLE manual_evidence_uploads ADD COLUMN common_control_id TEXT",
                [],
            )
            .map_err(|e| {
                format!("Failed adding common_control_id to manual_evidence_uploads: {e}")
            })?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS ix_manual_evidence_tenant_common
             ON manual_evidence_uploads(org_id, entity_id, common_control_id);",
        )
        .map_err(|e| format!("Failed indexing manual evidence common control: {e}"))?;
        Ok(())
    }

    fn migrate_installed_plugins_columns(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(installed_plugins)")
            .map_err(|e| format!("Failed inspecting installed_plugins columns: {e}"))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing installed_plugins columns: {e}"))?
            .filter_map(Result::ok)
            .collect();
        for col in [
            "repository_url",
            "commit_sha",
            "artifact_sha256",
            "manifest_sha256",
            "verified_by",
            "verified_at",
        ] {
            if !existing.contains(col) {
                conn.execute(
                    &format!("ALTER TABLE installed_plugins ADD COLUMN {col} TEXT"),
                    [],
                )
                .map_err(|e| format!("Failed adding column '{col}' to installed_plugins: {e}"))?;
            }
        }
        Ok(())
    }

    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().expect("database mutex poisoned")
    }

    pub fn ping(&self) -> Result<(), String> {
        let conn = self.lock();
        conn.query_row("SELECT 1", [], |_row| Ok(()))
            .map_err(|e| format!("Database readiness check failed: {e}"))
    }
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

pub fn parse_dt(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

pub fn parse_opt_dt(s: Option<String>) -> Option<DateTime<Utc>> {
    s.and_then(|v| DateTime::parse_from_rfc3339(&v).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRow {
    pub id: String,
    pub org_id: String,
    pub default_entity_id: String,
    pub email: String,
    pub full_name: String,
    pub password_hash: String,
    pub role: String,
    pub is_active: bool,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginInstanceRow {
    pub id: String,
    pub org_id: String,
    pub entity_id: String,
    pub plugin_id: String,
    pub plugin_version: String,
    pub display_name: String,
    pub config: Value,
    pub secret_refs: std::collections::HashMap<String, String>,
    pub schedule_cron: Option<String>,
    pub status: String,
    pub last_error: Option<String>,
    pub last_health_check_at: Option<DateTime<Utc>>,
    pub last_collected_at: Option<DateTime<Utc>>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlRow {
    pub id: String,
    pub plugin_id: String,
    pub control_id: String,
    pub framework: String,
    pub framework_version: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub severity: String,
    pub requires: Vec<String>,
    pub max_evidence_age_hours: u32,
    pub rule: Value,
    pub manual_evidence: Option<Value>,
    pub citations: Vec<Value>,
    pub remediation: String,
    pub owner_role_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceRow {
    pub id: String,
    pub org_id: String,
    pub entity_id: String,
    pub plugin_instance_id: Option<String>,
    pub schema_version: String,
    pub source_plugin_id: String,
    pub evidence_type: String,
    pub resource_id: String,
    pub resource_name: String,
    pub collection_status: String,
    pub collection_error: Option<String>,
    pub raw: Value,
    pub normalized: Value,
    pub content_hash: String,
    pub supersedes_id: Option<String>,
    pub collected_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualEvidenceRow {
    pub id: String,
    pub control_id: String,
    /// Set when the upload was made against a common control; the same
    /// evidence is then reused for every mapped framework requirement.
    #[serde(default)]
    pub common_control_id: Option<String>,
    pub title: String,
    pub document_ref: String,
    pub file_type: String,
    pub summary: String,
    pub content_hash: String,
    pub submitted_by: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub storage_key: Option<String>,
    pub original_filename: Option<String>,
    pub mime_type: Option<String>,
    pub size_bytes: Option<i64>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FindingRow {
    pub id: String,
    pub org_id: String,
    pub entity_id: String,
    pub framework: String,
    pub framework_version: String,
    pub control_id: String,
    pub control_title: String,
    pub severity: String,
    pub resource_id: String,
    pub status: String,
    pub reason: String,
    pub remediation: String,
    pub evidence_ids: Vec<String>,
    pub details: Value,
    pub owner_user_id: Option<String>,
    pub triage_note: String,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FindingHistoryRow {
    pub id: String,
    pub previous_status: Option<String>,
    pub new_status: String,
    pub reason: String,
    pub evidence_ids: Vec<String>,
    pub actor_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEventRow {
    pub id: String,
    pub org_id: String,
    pub entity_id: Option<String>,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub metadata_json: Value,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportRow {
    pub id: String,
    pub scope: Value,
    pub format: String,
    pub status: String,
    pub created_by: String,
    pub checksum: String,
    pub row_count: i64,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRunRow {
    pub id: String,
    pub job_type: String,
    pub target_id: Option<String>,
    pub idempotency_key: String,
    pub status: String,
    pub attempts: i64,
    pub result_summary: Value,
    pub error_message: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_migration_upgrades_v0_to_v1() {
        let conn = Connection::open_in_memory().unwrap();
        let db = Database::init_conn(conn).unwrap();
        let ver: i64 = db
            .lock()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, Database::CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn test_migration_refuses_future_schema_downgrade() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        let err = Database::init_conn(conn).err().unwrap_or_default();
        assert!(
            err.contains("newer than supported") && err.contains("99"),
            "unexpected error: {err}"
        );
    }
}
