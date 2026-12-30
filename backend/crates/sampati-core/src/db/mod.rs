use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod compat;

pub use compat::{Connection, OptionalExtension};

const SCHEMA_SQL: &str = include_str!("schema.sql");
const INTEGRATION_V2_SQL: &str = include_str!("integration_v2.sql");
const SCHEMA_POSTGRES_SQL: &str = include_str!("schema_postgres.sql");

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
        let conn = rusqlite::Connection::open(path)
            .map_err(|e| format!("Failed opening SQLite DB: {e}"))?;
        Self::init_conn(conn)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = rusqlite::Connection::open_in_memory()
            .map_err(|e| format!("Failed opening memory DB: {e}"))?;
        Self::init_conn(conn)
    }

    /// Open the configured backend: PostgreSQL when `database_url` is a
    /// postgres:// URL, otherwise the SQLite file at `database_path`
    /// (`:memory:` supported). This is the entry point servers should use.
    pub fn open_configured(
        database_url: Option<&str>,
        database_path: &Path,
    ) -> Result<Self, String> {
        match database_url {
            Some(url) if url.starts_with("postgres://") || url.starts_with("postgresql://") => {
                Self::open_postgres(url)
            }
            Some(other) => Err(format!(
                "Unsupported DATABASE_URL scheme in '{other}': expected postgres:// or postgresql:// (SQLite uses SAMPATI_DATABASE_PATH)"
            )),
            None if database_path.as_os_str() == ":memory:" => Self::open_in_memory(),
            None => Self::open(database_path),
        }
    }

    /// Connect to PostgreSQL and apply the PostgreSQL schema idempotently.
    /// Retries briefly so container startup can race the database
    /// healthcheck without crash-looping. TLS is used when the URL carries
    /// `sslmode=require` (or stricter).
    pub fn open_postgres(url: &str) -> Result<Self, String> {
        let ssl_mode = url
            .split(['?', '&'])
            .find_map(|kv| kv.strip_prefix("sslmode="))
            .unwrap_or("prefer")
            .to_ascii_lowercase();
        let mut config: postgres::Config = url
            .parse()
            .map_err(|e| format!("Invalid PostgreSQL DATABASE_URL: {e}"))?;
        Self::connect_postgres(&mut config, &ssl_mode)
    }

    /// Connect with discrete settings (the EE deployment contract:
    /// PGHOST/PGPORT/PGDATABASE/PGUSER + password from a secret file, so no
    /// credential ever appears in a URL or environment listing).
    pub fn open_postgres_config(
        host: &str,
        port: u16,
        database: &str,
        user: &str,
        password: &str,
        ssl_mode: &str,
    ) -> Result<Self, String> {
        let mut config = postgres::Config::new();
        config
            .host(host)
            .port(port)
            .dbname(database)
            .user(user)
            .password(password);
        Self::connect_postgres(&mut config, &ssl_mode.to_ascii_lowercase())
    }

    fn connect_postgres(config: &mut postgres::Config, ssl_mode: &str) -> Result<Self, String> {
        // The synchronous postgres client blocks on its own runtime and
        // panics inside async contexts; connect on a plain thread. The
        // client then moves to the compat layer's worker thread.
        let mut config = config.clone();
        let ssl_mode = ssl_mode.to_string();
        std::thread::spawn(move || Self::connect_postgres_blocking(&mut config, &ssl_mode))
            .join()
            .map_err(|_| "PostgreSQL connect thread panicked".to_string())?
    }

    fn connect_postgres_blocking(
        config: &mut postgres::Config,
        ssl_mode: &str,
    ) -> Result<Self, String> {
        let mut last_err = String::new();
        let mut client = None;
        for attempt in 0..30 {
            let result = match ssl_mode {
                "disable" | "prefer" | "allow" => config.connect(postgres::NoTls),
                "require" | "verify-ca" | "verify-full" => {
                    let mut roots = rustls::RootCertStore::empty();
                    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
                    let mut tls_config = rustls::ClientConfig::builder()
                        .with_root_certificates(roots)
                        .with_no_client_auth();
                    postgres_rustls::set_postgresql_alpn(&mut tls_config);
                    let connector = postgres_rustls::MakeTlsConnector::new(
                        postgres_rustls::tokio_rustls::TlsConnector::from(std::sync::Arc::new(
                            tls_config,
                        )),
                    );
                    config.connect(connector)
                }
                other => {
                    return Err(format!(
                        "Unsupported PostgreSQL sslmode '{other}': expected disable, prefer, require, verify-ca or verify-full"
                    ));
                }
            };
            match result {
                Ok(c) => {
                    client = Some(c);
                    break;
                }
                Err(e) => {
                    last_err = e.to_string();
                    if attempt < 29 {
                        std::thread::sleep(std::time::Duration::from_secs(1));
                    }
                }
            }
        }
        let mut client = client
            .ok_or_else(|| format!("Failed connecting to PostgreSQL after retries: {last_err}"))?;
        client
            .batch_execute(SCHEMA_POSTGRES_SQL)
            .map_err(|e| format!("Failed initializing PostgreSQL schema: {e}"))?;
        Ok(Self {
            conn: Arc::new(Mutex::new(Connection::from_postgres(client))),
        })
    }

    pub fn is_postgres(&self) -> bool {
        self.lock().is_postgres()
    }

    fn init_conn(conn: rusqlite::Connection) -> Result<Self, String> {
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
            conn: Arc::new(Mutex::new(Connection::from_sqlite(conn))),
        })
    }

    pub const CURRENT_SCHEMA_VERSION: i64 = 2;

    fn run_migrations(conn: &rusqlite::Connection, current: i64) -> Result<(), String> {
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
        Ok(())
    }

    fn migrate_installed_plugins_columns(conn: &rusqlite::Connection) -> Result<(), String> {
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
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let db = Database::init_conn(conn).unwrap();
        let ver: i64 = db
            .lock()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, Database::CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn test_migration_refuses_future_schema_downgrade() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        let err = Database::init_conn(conn).err().unwrap_or_default();
        assert!(
            err.contains("newer than supported") && err.contains("99"),
            "unexpected error: {err}"
        );
    }
}
