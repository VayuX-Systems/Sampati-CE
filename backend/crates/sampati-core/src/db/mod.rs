use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::sync_util::lock_recovering;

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

/// Number of SQLite connections kept in the pool. In WAL mode SQLite
/// allows many concurrent readers alongside a single writer, so a pool
/// of connections removes the old single-connection bottleneck: a long
/// export, pack reconcile or evaluation holds one connection while
/// dashboard reads proceed on the others. Writers still serialise
/// inside SQLite itself; `busy_timeout` makes them queue briefly
/// instead of failing.
pub const DB_POOL_SIZE: usize = 8;

/// How long a writer waits for SQLite's single-writer lock before
/// giving up. Long enough to ride out a pack reconcile transaction,
/// short enough to surface a genuinely stuck writer.
const BUSY_TIMEOUT_MS: u32 = 30_000;

struct ConnectionPool {
    idle: Mutex<Vec<Connection>>,
    available: Condvar,
}

/// A SQLite connection checked out of the pool. Dereferences to
/// `rusqlite::Connection`, so call sites keep using it exactly like
/// the old `MutexGuard<Connection>`. On drop the connection returns
/// to the pool; if it is still inside a transaction (for example the
/// holding thread panicked mid-write) the transaction is rolled back
/// first so the next checkout starts clean.
pub struct PooledConnection {
    conn: Option<Connection>,
    pool: Arc<ConnectionPool>,
}

impl Deref for PooledConnection {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn.as_ref().expect("pooled connection present")
    }
}

impl DerefMut for PooledConnection {
    fn deref_mut(&mut self) -> &mut Connection {
        self.conn.as_mut().expect("pooled connection present")
    }
}

impl Drop for PooledConnection {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            if !conn.is_autocommit() {
                let _ = conn.execute_batch("ROLLBACK;");
            }
            let mut idle = lock_recovering(&self.pool.idle);
            idle.push(conn);
            drop(idle);
            self.pool.available.notify_one();
        }
    }
}

#[derive(Clone)]
pub struct Database {
    pool: Arc<ConnectionPool>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating DB directory: {e}"))?;
        }
        let first = Connection::open(path).map_err(|e| format!("Failed opening SQLite DB: {e}"))?;
        let first = Self::init_conn(first)?;
        let mut conns = vec![first];
        for _ in 1..DB_POOL_SIZE {
            let conn = Connection::open(path)
                .map_err(|e| format!("Failed opening pooled SQLite DB: {e}"))?;
            Self::configure_conn(&conn)?;
            conns.push(conn);
        }
        Ok(Self::from_connections(conns))
    }

    pub fn open_in_memory() -> Result<Self, String> {
        // A shared-cache in-memory database so every pooled connection
        // sees the same data. The name is unique per instance; the
        // database lives as long as the pool holds a connection.
        static NEXT_MEMORY_DB: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_MEMORY_DB.fetch_add(1, Ordering::Relaxed);
        let uri = format!(
            "file:sampati-memory-{}-{id}?mode=memory&cache=shared",
            std::process::id()
        );
        let open_one = || {
            Connection::open_with_flags(
                &uri,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                    | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
                    | rusqlite::OpenFlags::SQLITE_OPEN_URI,
            )
            .map_err(|e| format!("Failed opening memory DB: {e}"))
        };
        let first = Self::init_conn(open_one()?)?;
        let mut conns = vec![first];
        for _ in 1..DB_POOL_SIZE {
            let conn = open_one()?;
            Self::configure_conn(&conn)?;
            conns.push(conn);
        }
        Ok(Self::from_connections(conns))
    }

    fn from_connections(conns: Vec<Connection>) -> Self {
        Self {
            pool: Arc::new(ConnectionPool {
                idle: Mutex::new(conns),
                available: Condvar::new(),
            }),
        }
    }

    /// Per-connection pragmas. `foreign_keys` and `busy_timeout` are
    /// connection-local in SQLite, so every pooled connection needs
    /// them, not just the first.
    fn configure_conn(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(&format!(
            "PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = {BUSY_TIMEOUT_MS};"
        ))
        .map_err(|e| format!("Failed configuring SQLite pragmas: {e}"))
    }

    fn init_conn(conn: Connection) -> Result<Connection, String> {
        // WAL is what makes concurrent readers possible while a write
        // is in progress; it persists in the database file.
        conn.execute_batch("PRAGMA journal_mode = WAL;")
            .map_err(|e| format!("Failed configuring SQLite pragmas: {e}"))?;
        Self::configure_conn(&conn)?;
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
        Ok(conn)
    }

    pub const CURRENT_SCHEMA_VERSION: i64 = 9;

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
        if current < 7 {
            // manual_evidence_uploads.attestation: the uploader's statement
            // that the document is what it claims to be. Legacy rows keep
            // '' and therefore no longer pass a control on upload alone.
            Self::migrate_manual_evidence_attestation(conn)?;
            conn.execute_batch("PRAGMA user_version = 7;")
                .map_err(|e| format!("Failed updating SQLite user_version to 7: {e}"))?;
        }
        if current < 8 {
            // entities.focus_framework: the framework chosen during setup
            // whose posture headlines the dashboard (issue #128). NULL
            // means no focus chosen; headline falls back to all frameworks.
            Self::migrate_entities_focus_framework(conn)?;
            conn.execute_batch("PRAGMA user_version = 8;")
                .map_err(|e| format!("Failed updating SQLite user_version to 8: {e}"))?;
        }
        if current < 9 {
            // user_sessions ships in schema.sql as CREATE TABLE IF NOT
            // EXISTS, which already ran above; record the version only.
            conn.execute_batch("PRAGMA user_version = 9;")
                .map_err(|e| format!("Failed updating SQLite user_version to 9: {e}"))?;
        }
        Ok(())
    }

    fn migrate_entities_focus_framework(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(entities)")
            .map_err(|e| format!("Failed inspecting entities columns: {e}"))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing entities columns: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        if !existing.contains("focus_framework") {
            conn.execute("ALTER TABLE entities ADD COLUMN focus_framework TEXT", [])
                .map_err(|e| format!("Failed adding entities.focus_framework: {e}"))?;
        }
        Ok(())
    }

    fn migrate_manual_evidence_attestation(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(manual_evidence_uploads)")
            .map_err(|e| format!("Failed inspecting manual_evidence_uploads columns: {e}"))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing manual_evidence_uploads columns: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        if !existing.contains("attestation") {
            conn.execute(
                "ALTER TABLE manual_evidence_uploads ADD COLUMN attestation TEXT NOT NULL DEFAULT ''",
                [],
            )
            .map_err(|e| format!("Failed adding attestation to manual_evidence_uploads: {e}"))?;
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

    /// Check a connection out of the pool, waiting only if every
    /// pooled connection is currently in use. The returned guard
    /// dereferences to `Connection` and returns the connection to
    /// the pool on drop. A poisoned pool lock is recovered rather
    /// than crashing the process.
    pub fn lock(&self) -> PooledConnection {
        let mut idle = lock_recovering(&self.pool.idle);
        loop {
            if let Some(conn) = idle.pop() {
                return PooledConnection {
                    conn: Some(conn),
                    pool: Arc::clone(&self.pool),
                };
            }
            idle = match self.pool.available.wait(idle) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }

    /// Number of connections in the pool (for diagnostics/tests).
    pub fn pool_size(&self) -> usize {
        DB_POOL_SIZE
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
    /// Uploader's attestation statement. Empty on rows created before
    /// attestation was required; such rows never pass a control.
    #[serde(default)]
    pub attestation: String,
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
        let db = Database::from_connections(vec![Database::init_conn(conn).unwrap()]);
        let ver: i64 = db
            .lock()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, Database::CURRENT_SCHEMA_VERSION);
    }

    fn temp_db_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sampati-db-pool-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("test.db")
    }

    #[test]
    fn concurrent_reads_proceed_during_long_write() {
        // Issue #130: a long write (export/reconcile/evaluation) must
        // not stall unrelated dashboard reads. WAL + pool means the
        // read below completes on another connection while the write
        // transaction is still open.
        let path = temp_db_path("concurrent-read");
        let db = Database::open(&path).unwrap();
        {
            let conn = db.lock();
            conn.execute_batch(
                "CREATE TABLE pool_probe (id INTEGER PRIMARY KEY, v TEXT);
                 INSERT INTO pool_probe (v) VALUES ('a'), ('b'), ('c');",
            )
            .unwrap();
            let mode: String = conn
                .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                .unwrap();
            assert_eq!(mode.to_ascii_lowercase(), "wal");
        }
        let writer_db = db.clone();
        let writer = std::thread::spawn(move || {
            let conn = writer_db.lock();
            conn.execute_batch("BEGIN IMMEDIATE; UPDATE pool_probe SET v = v || '-x';")
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(900));
            conn.execute_batch("COMMIT;").unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(150));
        let start = std::time::Instant::now();
        let count: i64 = db
            .lock()
            .query_row("SELECT COUNT(*) FROM pool_probe", [], |r| r.get(0))
            .unwrap();
        let elapsed = start.elapsed();
        assert_eq!(count, 3);
        assert!(
            elapsed < std::time::Duration::from_millis(450),
            "read waited on the long write: {elapsed:?}"
        );
        writer.join().unwrap();
        let integrity: String = db
            .lock()
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn panic_while_holding_connection_recovers_and_rolls_back() {
        // Issue #130: a poisoned lock / panicking holder must not take
        // the process down or leave a half-open transaction behind.
        let db = Database::open_in_memory().unwrap();
        db.lock()
            .execute_batch("CREATE TABLE pool_probe (id INTEGER PRIMARY KEY, v TEXT);")
            .unwrap();
        let panic_db = db.clone();
        let handle = std::thread::spawn(move || {
            let conn = panic_db.lock();
            conn.execute_batch("BEGIN IMMEDIATE; INSERT INTO pool_probe (v) VALUES ('lost');")
                .unwrap();
            panic!("simulated crash mid-transaction");
        });
        assert!(handle.join().is_err());
        // Database still usable, uncommitted row rolled back.
        let count: i64 = db
            .lock()
            .query_row("SELECT COUNT(*) FROM pool_probe", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        db.lock()
            .execute("INSERT INTO pool_probe (v) VALUES ('kept')", [])
            .unwrap();
        db.ping().unwrap();
    }

    #[test]
    fn poisoned_pool_lock_is_recovered() {
        let db = Database::open_in_memory().unwrap();
        let pool = Arc::clone(&db.pool);
        let handle = std::thread::spawn(move || {
            let _guard = pool.idle.lock().unwrap();
            panic!("poison the pool lock");
        });
        assert!(handle.join().is_err());
        assert!(db.pool.idle.is_poisoned());
        // Checkout still works instead of crashing the process.
        let value: i64 = db.lock().query_row("SELECT 42", [], |r| r.get(0)).unwrap();
        assert_eq!(value, 42);
    }

    #[test]
    fn concurrent_writers_and_readers_keep_integrity() {
        let path = temp_db_path("concurrent-mixed");
        let db = Database::open(&path).unwrap();
        db.lock()
            .execute_batch("CREATE TABLE pool_probe (id INTEGER PRIMARY KEY, v TEXT);")
            .unwrap();
        let mut handles = Vec::new();
        for writer in 0..4 {
            let writer_db = db.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..50 {
                    writer_db
                        .lock()
                        .execute(
                            "INSERT INTO pool_probe (v) VALUES (?1)",
                            [format!("w{writer}-{i}")],
                        )
                        .unwrap();
                }
            }));
        }
        for _ in 0..4 {
            let reader_db = db.clone();
            handles.push(std::thread::spawn(move || {
                for _ in 0..50 {
                    let _: i64 = reader_db
                        .lock()
                        .query_row("SELECT COUNT(*) FROM pool_probe", [], |r| r.get(0))
                        .unwrap();
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        let conn = db.lock();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM pool_probe", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 200);
        let integrity: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        drop(conn);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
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
