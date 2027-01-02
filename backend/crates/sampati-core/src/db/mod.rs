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

/// Audit rows are append-only. The single exception is a lawful
/// erasure redaction: actor/metadata personal data is scrubbed and
/// its salt destroyed while every chain field stays identical, so
/// verification still passes and the redaction itself is visible.
/// Keep in sync with the trigger in schema.sql.
pub const AUDIT_NO_UPDATE_TRIGGER_SQL: &str = "
CREATE TRIGGER IF NOT EXISTS trg_audit_events_no_update
BEFORE UPDATE ON audit_events
WHEN NOT (
    NEW.id = OLD.id AND NEW.org_id = OLD.org_id
    AND NEW.entity_id IS OLD.entity_id
    AND NEW.action = OLD.action AND NEW.target = OLD.target
    AND NEW.at = OLD.at
    AND NEW.prev_hash IS OLD.prev_hash
    AND NEW.entry_hash IS OLD.entry_hash
    AND NEW.actor_commitment IS OLD.actor_commitment
    AND NEW.metadata_commitment IS OLD.metadata_commitment
    AND (
        (NEW.actor LIKE 'erased:%' AND NEW.actor_salt IS NULL
            AND (NEW.metadata_salt IS OLD.metadata_salt OR NEW.metadata_salt IS NULL))
        OR (NEW.actor = OLD.actor AND NEW.actor_salt IS OLD.actor_salt
            AND NEW.metadata_salt IS NULL AND OLD.metadata_salt IS NOT NULL)
    )
)
BEGIN
    SELECT RAISE(ABORT, 'audit_events table is immutable and append-only');
END;";
const INTEGRATION_V2_SQL: &str = include_str!("integration_v2.sql");
const SCALE_V13_SQL: &str = include_str!("scale_v13.sql");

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

/// What happened to the database schema when this process opened it.
/// Surfaced on `/healthz` and `/readyz` so an upgrade is visible
/// instead of silent (issue #151).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationStatus {
    pub from_version: i64,
    pub to_version: i64,
    pub migrated: bool,
    /// File name (not full path) of the automatic pre-migration
    /// backup, when one was taken.
    pub pre_migration_backup: Option<String>,
}

#[derive(Clone)]
pub struct Database {
    pool: Arc<ConnectionPool>,
    migration: Arc<MigrationStatus>,
}

/// Genesis link for the first audit event of an organisation.
pub const AUDIT_GENESIS_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

/// Salted commitment to a piece of audit content. The salt is stored
/// beside the row while the content is retained; lawful erasure
/// deletes the salt and scrubs the content, after which the
/// commitment proves a row existed in the chain without revealing
/// (or allowing dictionary attacks against) what it said.
pub fn audit_commitment(salt: &str, content: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update([0u8]);
    hasher.update(content.as_bytes());
    hex::encode(hasher.finalize())
}

/// Hash-chain link for one audit event. Covers the previous link and
/// every immutable field plus the actor/metadata commitments, so
/// editing, deleting or reordering history breaks verification.
#[allow(clippy::too_many_arguments)]
pub fn audit_entry_hash(
    prev_hash: &str,
    id: &str,
    org_id: &str,
    entity_id: Option<&str>,
    action: &str,
    target: &str,
    at: &str,
    actor_commitment: &str,
    metadata_commitment: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in [
        prev_hash,
        id,
        org_id,
        entity_id.unwrap_or(""),
        action,
        target,
        at,
        actor_commitment,
        metadata_commitment,
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0u8]);
    }
    hex::encode(hasher.finalize())
}

/// Structured migration failure preserving stage, original SQLite error,
/// and rollback outcome so startup errors can report the exact cause and
/// backup path without swallowing rollback failures (issue #212).
#[derive(Debug, Clone)]
struct MigrationError {
    stage: String,
    cause: String,
    rolled_back: bool,
    rollback_error: Option<String>,
}

impl MigrationError {
    fn format_for_startup(
        &self,
        db_path: Option<&Path>,
        from_version: i64,
        to_version: i64,
        backup_path: Option<&Path>,
    ) -> String {
        let target = db_path
            .map(|p| format!("'{}'", p.display()))
            .unwrap_or_else(|| "in-memory database".to_string());
        let rollback_note = match &self.rollback_error {
            Some(rb) => format!("Transaction rollback also failed ({rb})."),
            None if self.rolled_back => "Transaction rolled back cleanly.".to_string(),
            None => "No transaction was active.".to_string(),
        };
        match backup_path {
            Some(bp) => format!(
                "Database upgrade failed for {target} (schema v{from_version} -> v{to_version}) during {}: {}. {rollback_note} Pre-migration backup is preserved at '{}'.",
                self.stage,
                self.cause,
                bp.display()
            ),
            None => format!(
                "Database initialization failed for {target} (schema v{from_version} -> v{to_version}) during {}: {}. {rollback_note}",
                self.stage, self.cause
            ),
        }
    }
}

/// Cross-process and cross-thread OS advisory file lock guarding the
/// pre-migration backup + schema upgrade window (issue #212).
///
/// Uses `std::fs::File::try_lock()` (`flock` on Unix, `LockFileEx` on Windows).
/// The lockfile is never unlinked so concurrent openers always lock the same
/// inode (avoiding unlink races), and the OS kernel releases the lock
/// automatically if the owning process crashes — eliminating stale-lock
/// stealing races completely.
struct MigrationLockGuard {
    file: std::fs::File,
}

impl MigrationLockGuard {
    fn acquire(db_path: &Path) -> Result<Self, String> {
        Self::acquire_with_timeout(
            db_path,
            std::time::Duration::from_millis(u64::from(BUSY_TIMEOUT_MS)),
        )
    }

    fn acquire_with_timeout(db_path: &Path, timeout: std::time::Duration) -> Result<Self, String> {
        let stem = db_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "sampati".to_string());
        let dir = db_path.parent().unwrap_or_else(|| Path::new("."));
        let lock_path = dir.join(format!("{stem}.migration.lock"));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| {
                format!(
                    "Failed opening migration lock '{}': {e}",
                    lock_path.display()
                )
            })?;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { file }),
                Err(std::fs::TryLockError::WouldBlock) => {
                    if std::time::Instant::now() >= deadline {
                        return Err(format!(
                            "Timed out waiting for migration lock '{}' while upgrading '{}'. Another Sampati process may still be migrating this database.",
                            lock_path.display(),
                            db_path.display()
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(std::fs::TryLockError::Error(e)) => {
                    return Err(format!(
                        "Failed acquiring migration lock '{}': {e}",
                        lock_path.display()
                    ));
                }
            }
        }
    }
}

impl Drop for MigrationLockGuard {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating DB directory: {e}"))?;
        }
        // Issue #151 / #212: an upgrade must never migrate an existing
        // installation without a verified backup, must not accumulate
        // duplicate identical backups on crash loops or concurrent starts,
        // and a downgrade must refuse visibly with the data untouched.
        let mut backup_path_full: Option<std::path::PathBuf> = None;
        let mut backup_file: Option<String> = None;
        let mut from_version = 0i64;
        let mut had_data = false;
        let mut migration_lock: Option<MigrationLockGuard> = None;

        if path.is_file() && std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 0 {
            let (ver, has_tables) = Self::peek_schema_state(path)?;
            from_version = ver;
            had_data = has_tables;
            if from_version > Self::CURRENT_SCHEMA_VERSION {
                return Err(format!(
                    "Database schema version {from_version} is newer than this build supports ({}); refusing to downgrade. Your data was not touched. Run the newer Sampati version, or restore a backup taken before that upgrade.",
                    Self::CURRENT_SCHEMA_VERSION
                ));
            }
            if had_data && from_version < Self::CURRENT_SCHEMA_VERSION {
                // Serialize concurrent startups across threads/processes so
                // version re-check, backup deduplication, and migration run
                // without racing to create duplicate permanent backups.
                migration_lock = Some(MigrationLockGuard::acquire(path)?);
                let (rechecked_ver, rechecked_tables) = Self::peek_schema_state(path)?;
                from_version = rechecked_ver;
                had_data = rechecked_tables;
                if from_version > Self::CURRENT_SCHEMA_VERSION {
                    return Err(format!(
                        "Database schema version {from_version} is newer than this build supports ({}); refusing to downgrade. Your data was not touched. Run the newer Sampati version, or restore a backup taken before that upgrade.",
                        Self::CURRENT_SCHEMA_VERSION
                    ));
                }
                if had_data && from_version < Self::CURRENT_SCHEMA_VERSION {
                    let bp = Self::ensure_pre_migration_backup(path, from_version)?;
                    backup_file = bp.file_name().map(|n| n.to_string_lossy().to_string());
                    backup_path_full = Some(bp);
                }
            }
        }
        let first = Connection::open(path).map_err(|e| format!("Failed opening SQLite DB: {e}"))?;
        let first = Self::init_conn_inner(first).map_err(|e| {
            e.format_for_startup(
                Some(path),
                from_version,
                Self::CURRENT_SCHEMA_VERSION,
                backup_path_full.as_deref(),
            )
        })?;
        // Migration (if any) succeeded; release the exclusive migration lock
        // before opening the remaining pooled connections.
        drop(migration_lock);

        let mut conns = vec![first];
        for _ in 1..DB_POOL_SIZE {
            let conn = Connection::open(path)
                .map_err(|e| format!("Failed opening pooled SQLite DB: {e}"))?;
            Self::configure_conn(&conn)?;
            conns.push(conn);
        }
        let migrated = had_data && from_version < Self::CURRENT_SCHEMA_VERSION;
        let db = Self::from_connections(
            conns,
            MigrationStatus {
                from_version: if had_data {
                    from_version
                } else {
                    Self::CURRENT_SCHEMA_VERSION
                },
                to_version: Self::CURRENT_SCHEMA_VERSION,
                migrated,
                pre_migration_backup: backup_file.clone(),
            },
        );
        if migrated {
            eprintln!(
                "Sampati: database schema upgraded v{from_version} -> v{} successfully",
                Self::CURRENT_SCHEMA_VERSION
            );
            let conn = db.lock();
            if let Err(e) = conn.execute(
                "INSERT INTO migration_history (id, from_version, to_version, backup_file, applied_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    from_version,
                    Self::CURRENT_SCHEMA_VERSION,
                    backup_file,
                    now_iso()
                ],
            ) {
                // Loud, not silent: the upgrade itself succeeded and
                // health still reports it for this process.
                eprintln!("Sampati: WARNING failed recording migration history: {e}");
            }
        }
        Ok(db)
    }

    fn peek_schema_state(path: &Path) -> Result<(i64, bool), String> {
        let peek = Connection::open(path).map_err(|e| format!("Failed opening SQLite DB: {e}"))?;
        let _ = peek.execute_batch(&format!("PRAGMA busy_timeout = {BUSY_TIMEOUT_MS};"));
        let version: i64 = peek
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| format!("Failed reading SQLite user_version: {e}"))?;
        let table_count: i64 = peek
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
                [],
                |row| row.get(0),
            )
            .map_err(|e| format!("Failed inspecting SQLite schema: {e}"))?;
        Ok((version, table_count > 0))
    }

    /// Create or reuse an identical, integrity-verified pre-migration backup
    /// (issue #212). Caller must hold `MigrationLockGuard`.
    fn ensure_pre_migration_backup(
        path: &Path,
        from_version: i64,
    ) -> Result<std::path::PathBuf, String> {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "sampati".to_string());
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let prefix = format!(
            "{stem}.pre-migration-v{from_version}-to-v{}-",
            Self::CURRENT_SCHEMA_VERSION
        );

        // Clean up any orphaned temp snapshots left by earlier hard crashes.
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with(&format!("{stem}.pre-migration-")) && name.ends_with(".tmp") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }

        let tmp_path = dir.join(format!(
            "{stem}.pre-migration-v{from_version}-to-v{}.{}.{}.tmp",
            Self::CURRENT_SCHEMA_VERSION,
            std::process::id(),
            uuid::Uuid::new_v4()
        ));

        {
            let peek =
                Connection::open(path).map_err(|e| format!("Failed opening SQLite DB: {e}"))?;
            let _ = peek.execute_batch(&format!("PRAGMA busy_timeout = {BUSY_TIMEOUT_MS};"));
            if let Err(e) = peek.execute(
                "VACUUM INTO ?1",
                rusqlite::params![tmp_path.to_string_lossy()],
            ) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!(
                    "Refusing to migrate '{}' (schema v{from_version} -> v{}): automatic pre-migration backup failed ({e}). Your data was not touched; free disk space or fix permissions and restart.",
                    path.display(),
                    Self::CURRENT_SCHEMA_VERSION
                ));
            }
        }

        let tmp_len = match std::fs::metadata(&tmp_path) {
            Ok(m) => m.len(),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("Failed inspecting temporary backup: {e}"));
            }
        };
        let tmp_hash = match Self::sha256_file(&tmp_path) {
            Ok(h) => h,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("Failed hashing temporary backup: {e}"));
            }
        };

        // Check existing permanent backups for the same (from_version, to_version).
        let mut candidates: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .map(|n| {
                            let s = n.to_string_lossy();
                            s.starts_with(&prefix) && s.ends_with(".db.bak")
                        })
                        .unwrap_or(false)
            })
            .collect();
        candidates.sort();

        for candidate in candidates {
            let cand_len = std::fs::metadata(&candidate).map(|m| m.len()).unwrap_or(0);
            if cand_len != tmp_len {
                continue;
            }
            if let Ok(cand_hash) = Self::sha256_file(&candidate)
                && cand_hash == tmp_hash
                && Self::verify_backup_snapshot(&candidate, from_version)
            {
                let _ = std::fs::remove_file(&tmp_path);
                eprintln!(
                    "Sampati: upgrading database schema v{from_version} -> v{}; reusing identical verified pre-migration backup at {}",
                    Self::CURRENT_SCHEMA_VERSION,
                    candidate.display()
                );
                return Ok(candidate);
            }
        }

        let final_path = Self::pre_migration_backup_path(path, from_version);
        if let Err(e) = std::fs::rename(&tmp_path, &final_path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!(
                "Refusing to migrate '{}' (schema v{from_version} -> v{}): failed finalizing pre-migration backup to '{}' ({e}). Your data was not touched.",
                path.display(),
                Self::CURRENT_SCHEMA_VERSION,
                final_path.display()
            ));
        }
        eprintln!(
            "Sampati: upgrading database schema v{from_version} -> v{}; taking automatic pre-migration backup at {}",
            Self::CURRENT_SCHEMA_VERSION,
            final_path.display()
        );
        Ok(final_path)
    }

    fn sha256_file(path: &Path) -> Result<String, String> {
        use sha2::{Digest, Sha256};
        use std::io::Read as _;
        let mut file = std::fs::File::open(path)
            .map_err(|e| format!("Failed opening '{}' for hashing: {e}", path.display()))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = file
                .read(&mut buf)
                .map_err(|e| format!("Failed reading '{}' for hashing: {e}", path.display()))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex::encode(hasher.finalize()))
    }

    fn verify_backup_snapshot(path: &Path, expected_version: i64) -> bool {
        let Ok(conn) = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            return false;
        };
        let ver_ok = conn
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .map(|v| v == expected_version)
            .unwrap_or(false);
        if !ver_ok {
            return false;
        }
        conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))
            .map(|s| s.eq_ignore_ascii_case("ok"))
            .unwrap_or(false)
    }

    fn pre_migration_backup_path(path: &Path, from_version: i64) -> std::path::PathBuf {
        let stamp = Utc::now().format("%Y%m%d%H%M%S");
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "sampati".to_string());
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let mut candidate = dir.join(format!(
            "{stem}.pre-migration-v{from_version}-to-v{}-{stamp}.db.bak",
            Self::CURRENT_SCHEMA_VERSION
        ));
        let mut n = 1;
        while candidate.exists() {
            n += 1;
            candidate = dir.join(format!(
                "{stem}.pre-migration-v{from_version}-to-v{}-{stamp}-{n}.db.bak",
                Self::CURRENT_SCHEMA_VERSION
            ));
        }
        candidate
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
        Ok(Self::from_connections(
            conns,
            MigrationStatus {
                from_version: Self::CURRENT_SCHEMA_VERSION,
                to_version: Self::CURRENT_SCHEMA_VERSION,
                migrated: false,
                pre_migration_backup: None,
            },
        ))
    }

    fn from_connections(conns: Vec<Connection>, migration: MigrationStatus) -> Self {
        Self {
            pool: Arc::new(ConnectionPool {
                idle: Mutex::new(conns),
                available: Condvar::new(),
            }),
            migration: Arc::new(migration),
        }
    }

    pub fn migration_status(&self) -> &MigrationStatus {
        &self.migration
    }

    pub fn schema_version(&self) -> Result<i64, String> {
        let conn = self.lock();
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| format!("Failed reading SQLite user_version: {e}"))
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
        Self::init_conn_inner(conn)
            .map_err(|e| e.format_for_startup(None, 0, Self::CURRENT_SCHEMA_VERSION, None))
    }

    fn init_conn_inner(conn: Connection) -> Result<Connection, MigrationError> {
        // WAL is what makes concurrent readers possible while a write
        // is in progress; it persists in the database file. Must run
        // outside any transaction.
        conn.execute_batch("PRAGMA journal_mode = WAL;")
            .map_err(|e| MigrationError {
                stage: "SQLite WAL configuration".to_string(),
                cause: e.to_string(),
                rolled_back: false,
                rollback_error: None,
            })?;
        Self::configure_conn(&conn).map_err(|cause| MigrationError {
            stage: "SQLite connection configuration".to_string(),
            cause,
            rolled_back: false,
            rollback_error: None,
        })?;
        let current: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| MigrationError {
                stage: "reading SQLite user_version".to_string(),
                cause: e.to_string(),
                rolled_back: false,
                rollback_error: None,
            })?;
        if current > Self::CURRENT_SCHEMA_VERSION {
            return Err(MigrationError {
                stage: "schema version check".to_string(),
                cause: format!(
                    "Database schema version {current} is newer than this build supports ({}); refusing to downgrade. Your data was not touched. Run the newer Sampati version, or restore a backup taken before that upgrade.",
                    Self::CURRENT_SCHEMA_VERSION
                ),
                rolled_back: false,
                rollback_error: None,
            });
        }

        if current == 0 {
            // Fresh database: create base tables first so migrations v1..v14
            // can add their indexes, triggers, FTS5 tables, and version stamps.
            Self::run_in_tx(&conn, "base schema initialization", |c| {
                c.execute_batch(SCHEMA_SQL)
                    .map_err(|e| format!("Failed initializing SQLite schema: {e}"))
            })?;
            Self::run_migrations(&conn, current)?;
        } else {
            // Existing database: run numbered migrations first so a failed
            // migration rolls back cleanly without leaving future SCHEMA_SQL
            // tables behind, then apply SCHEMA_SQL idempotently to ensure
            // every table, view, and base index exists (#212).
            Self::run_migrations(&conn, current)?;
            Self::run_in_tx(&conn, "base schema initialization", |c| {
                c.execute_batch(SCHEMA_SQL)
                    .map_err(|e| format!("Failed initializing SQLite schema: {e}"))
            })?;
        }
        // Issue #212: two historical features shared schema v7, so a
        // database at v7 (or higher) may still lack
        // `manual_evidence_uploads.attestation`. Repair it unconditionally
        // whenever absent, regardless of recorded `user_version`.
        let has_attestation =
            Self::table_has_column(&conn, "manual_evidence_uploads", "attestation").map_err(
                |cause| MigrationError {
                    stage: "schema repair check (manual_evidence_uploads.attestation)".to_string(),
                    cause,
                    rolled_back: false,
                    rollback_error: None,
                },
            )?;
        if !has_attestation {
            Self::run_in_tx(
                &conn,
                "schema repair (manual_evidence_uploads.attestation)",
                Self::migrate_manual_evidence_attestation,
            )?;
        }
        Ok(conn)
    }

    pub const CURRENT_SCHEMA_VERSION: i64 = 14;

    /// Run a schema or migration step inside a single `BEGIN IMMEDIATE`
    /// transaction. Prevents nested transactions and preserves any rollback
    /// failure alongside the original error (issue #212).
    fn run_in_tx<F>(conn: &Connection, stage: &str, f: F) -> Result<(), MigrationError>
    where
        F: FnOnce(&Connection) -> Result<(), String>,
    {
        if !conn.is_autocommit() {
            return Err(MigrationError {
                stage: stage.to_string(),
                cause: "nested transaction detected; connection is already inside an active transaction".to_string(),
                rolled_back: false,
                rollback_error: None,
            });
        }
        conn.execute_batch("BEGIN IMMEDIATE;")
            .map_err(|e| MigrationError {
                stage: stage.to_string(),
                cause: format!("Failed starting transaction: {e}"),
                rolled_back: false,
                rollback_error: None,
            })?;
        match f(conn) {
            Ok(()) => match conn.execute_batch("COMMIT;") {
                Ok(()) => Ok(()),
                Err(commit_err) => {
                    let (rolled_back, rollback_error) = if !conn.is_autocommit() {
                        match conn.execute_batch("ROLLBACK;") {
                            Ok(()) => (true, None),
                            Err(rb_err) => (false, Some(rb_err.to_string())),
                        }
                    } else {
                        (false, None)
                    };
                    Err(MigrationError {
                        stage: stage.to_string(),
                        cause: format!("Failed committing transaction: {commit_err}"),
                        rolled_back,
                        rollback_error,
                    })
                }
            },
            Err(cause) => {
                let (rolled_back, rollback_error) = if !conn.is_autocommit() {
                    match conn.execute_batch("ROLLBACK;") {
                        Ok(()) => (true, None),
                        Err(rb_err) => (false, Some(rb_err.to_string())),
                    }
                } else {
                    (false, None)
                };
                Err(MigrationError {
                    stage: stage.to_string(),
                    cause,
                    rolled_back,
                    rollback_error,
                })
            }
        }
    }

    fn run_migration_tx<F>(
        conn: &Connection,
        target_version: i64,
        step_name: &str,
        f: F,
    ) -> Result<(), MigrationError>
    where
        F: FnOnce(&Connection) -> Result<(), String>,
    {
        let stage = format!("migration v{target_version} ({step_name})");
        Self::run_in_tx(conn, &stage, |c| {
            f(c)?;
            c.execute_batch(&format!("PRAGMA user_version = {target_version};"))
                .map_err(|e| {
                    format!("Failed updating SQLite user_version to {target_version}: {e}")
                })
        })
    }

    fn table_has_column(conn: &Connection, table: &str, column: &str) -> Result<bool, String> {
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .map_err(|e| format!("Failed inspecting {table} columns: {e}"))?;
        let exists = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing {table} columns: {e}"))?
            .filter_map(Result::ok)
            .any(|name| name == column);
        Ok(exists)
    }

    fn run_migrations(conn: &Connection, current: i64) -> Result<(), MigrationError> {
        if current < 1 {
            Self::run_migration_tx(
                conn,
                1,
                "installed_plugins_columns",
                Self::migrate_installed_plugins_columns,
            )?;
        }
        if current < 2 {
            Self::run_migration_tx(conn, 2, "integration_tables", |c| {
                c.execute_batch(INTEGRATION_V2_SQL)
                    .map_err(|e| format!("Failed migrating integration tables: {e}"))
            })?;
        }
        if current < 3 {
            Self::run_migration_tx(
                conn,
                3,
                "manual_evidence_common_control",
                Self::migrate_manual_evidence_common_control,
            )?;
        }
        if current < 4 {
            // Auto-mapping tables (review queue + plugin provenance) ship in
            // schema.sql as CREATE TABLE IF NOT EXISTS, which already ran
            // above; record the version atomically.
            Self::run_migration_tx(conn, 4, "auto_mapping_tables", |_| Ok(()))?;
        }
        if current < 5 {
            // Citation-architecture tables (framework metadata + clauses)
            // ship in schema.sql as CREATE TABLE IF NOT EXISTS, which
            // already ran above; record the version atomically.
            Self::run_migration_tx(conn, 5, "citation_architecture", |_| Ok(()))?;
        }
        if current < 6 {
            // users.token_version: session generation bumped on password
            // reset/change so every older session is revoked at once.
            Self::run_migration_tx(
                conn,
                6,
                "users_token_version",
                Self::migrate_users_token_version,
            )?;
        }
        if current < 7 {
            // Consolidated v7 step: revoked_plugin_versions ships in
            // schema.sql, and manual_evidence_uploads.attestation is added
            // here (and also repaired unconditionally after run_migrations
            // for any DB that landed on the earlier v7 without attestation).
            Self::run_migration_tx(
                conn,
                7,
                "revoked_plugins_and_attestation",
                Self::migrate_manual_evidence_attestation,
            )?;
        }
        if current < 8 {
            // entities.focus_framework: the framework chosen during setup
            // whose posture headlines the dashboard (issue #128).
            Self::run_migration_tx(
                conn,
                8,
                "entities_focus_framework",
                Self::migrate_entities_focus_framework,
            )?;
        }
        if current < 9 {
            // Audit hash chain + salted commitments (issue #151).
            Self::run_migration_tx(conn, 9, "audit_hash_chain", Self::migrate_audit_hash_chain)?;
        }
        if current < 10 {
            // Recorded sessions (issue #146): user_sessions ships in
            // schema.sql; record the version atomically.
            Self::run_migration_tx(conn, 10, "user_sessions", |_| Ok(()))?;
        }
        if current < 11 {
            // Finding remediation workflow + applied applicability answers
            // (issue #143) plus its column-dependent indexes (#212).
            Self::run_migration_tx(conn, 11, "finding_workflow", Self::migrate_finding_workflow)?;
        }
        if current < 12 {
            // installed_plugins.tree_sha256 (issue #147).
            Self::run_migration_tx(
                conn,
                12,
                "installed_plugins_tree_hash",
                Self::migrate_installed_plugins_tree_hash,
            )?;
        }
        if current < 13 {
            // Scale foundations (issue #145): FTS5 search indexes, worker
            // retry/recovery columns and indexes, subscription-gated webhooks.
            Self::run_migration_tx(conn, 13, "scale_fts_and_worker", Self::migrate_scale_v13)?;
        }
        if current < 14 {
            // Evidence expiry, soft-stale resource reconciliation and
            // mandatory review dates for risk decisions (issue #216).
            Self::run_migration_tx(
                conn,
                14,
                "evidence_expiry",
                Self::migrate_evidence_expiry_v14,
            )?;
        }
        Ok(())
    }

    fn migrate_evidence_expiry_v14(conn: &Connection) -> Result<(), String> {
        for (table, columns) in [
            (
                "findings",
                [
                    ("evidence_expires_at", "TEXT"),
                    ("decision_review_date", "TEXT"),
                    ("stale_at", "TEXT"),
                ]
                .as_slice(),
            ),
            (
                "finding_history",
                [("decision_review_date", "TEXT")].as_slice(),
            ),
            (
                "common_control_findings",
                [("evidence_expires_at", "TEXT"), ("stale_at", "TEXT")].as_slice(),
            ),
        ] {
            let mut stmt = conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .map_err(|e| format!("Failed inspecting {table} columns: {e}"))?;
            let existing: std::collections::HashSet<String> = stmt
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(|e| format!("Failed listing {table} columns: {e}"))?
                .filter_map(Result::ok)
                .collect();
            drop(stmt);
            for (col, decl) in columns {
                if !existing.contains(*col) {
                    conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {decl}"), [])
                        .map_err(|e| format!("Failed adding column '{col}' to {table}: {e}"))?;
                }
            }
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS ix_findings_tenant_expiry
                 ON findings(org_id, entity_id, stale_at, status, evidence_expires_at);
             CREATE INDEX IF NOT EXISTS ix_cc_findings_tenant_expiry
                 ON common_control_findings(org_id, entity_id, stale_at, status, evidence_expires_at);
             CREATE TABLE IF NOT EXISTS collected_resource_inventory (
                 org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
                 entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
                 plugin_instance_id TEXT NOT NULL,
                 evidence_type TEXT NOT NULL,
                 resource_id TEXT NOT NULL,
                 last_seen_at TEXT NOT NULL,
                 active INTEGER NOT NULL DEFAULT 1,
                 PRIMARY KEY(org_id, entity_id, plugin_instance_id, evidence_type, resource_id)
             );
             CREATE INDEX IF NOT EXISTS ix_collected_resource_inventory_active
                 ON collected_resource_inventory(org_id, entity_id, evidence_type, resource_id, active);",
        )
        .map_err(|e| format!("Failed creating v14 indexes/inventory table: {e}"))?;

        Self::backfill_evidence_expiry_v14(conn)
    }

    /// Populate `evidence_expires_at` for existing `pass` rows in `findings`
    /// and `common_control_findings` so upgraded databases immediately honour
    /// read-path expiry without waiting for a manual re-evaluation.
    fn backfill_evidence_expiry_v14(conn: &Connection) -> Result<(), String> {
        let mut ctrl_stmt = conn
            .prepare("SELECT framework, control_id, max_evidence_age_hours, manual_evidence FROM controls")
            .map_err(|e| format!("Failed preparing controls backfill query: {e}"))?;
        let mut control_limits: std::collections::HashMap<(String, String), (i64, Option<i64>)> =
            std::collections::HashMap::new();
        let ctrl_rows = ctrl_stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|e| format!("Failed reading controls for backfill: {e}"))?;
        for row in ctrl_rows.flatten() {
            let review_days = row
                .3
                .as_deref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .and_then(|v| v.get("review_interval_days").and_then(|d| d.as_i64()))
                .filter(|d| *d > 0);
            control_limits.insert((row.0, row.1), (row.2.max(1), review_days));
        }
        drop(ctrl_stmt);

        let compute_earliest_expiry = |org_id: &str,
                                       entity_id: &str,
                                       ev_ids: &[String],
                                       max_age_hours: i64,
                                       review_interval_days: Option<i64>|
         -> Option<DateTime<Utc>> {
            let mut earliest: Option<DateTime<Utc>> = None;
            for ev_id in ev_ids {
                let exp = if let Some(manual_id) = ev_id.strip_prefix("manual:") {
                    conn.query_row(
                        "SELECT expires_at, created_at FROM manual_evidence_uploads
                         WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
                        rusqlite::params![manual_id, org_id, entity_id],
                        |r| Ok((parse_opt_dt(r.get(0)?), parse_dt(&r.get::<_, String>(1)?))),
                    )
                    .ok()
                    .and_then(|(exp_opt, created)| {
                        let exp = exp_opt?;
                        Some(match review_interval_days {
                            Some(days) if days > 0 => {
                                exp.min(created + chrono::Duration::days(days))
                            }
                            _ => exp,
                        })
                    })
                } else {
                    conn.query_row(
                        "SELECT collected_at FROM evidence
                         WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
                        rusqlite::params![ev_id, org_id, entity_id],
                        |r| Ok(parse_dt(&r.get::<_, String>(0)?)),
                    )
                    .ok()
                    .map(|collected| collected + chrono::Duration::hours(max_age_hours))
                };
                if let Some(dt) = exp {
                    earliest = Some(match earliest {
                        Some(cur) => cur.min(dt),
                        None => dt,
                    });
                }
            }
            earliest
        };

        let mut f_stmt = conn
            .prepare(
                "SELECT id, org_id, entity_id, framework, control_id, evidence_ids
                 FROM findings
                 WHERE status = 'pass' AND evidence_expires_at IS NULL",
            )
            .map_err(|e| format!("Failed preparing findings backfill query: {e}"))?;
        let f_rows: Vec<(String, String, String, String, String, String)> = f_stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(|e| format!("Failed reading findings for backfill: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(f_stmt);

        for (id, org_id, entity_id, framework, control_id, ev_json) in f_rows {
            let ev_ids: Vec<String> = serde_json::from_str(&ev_json).unwrap_or_default();
            let (max_age, review_days) = control_limits
                .get(&(framework, control_id))
                .copied()
                .unwrap_or((168, None));
            if let Some(exp) =
                compute_earliest_expiry(&org_id, &entity_id, &ev_ids, max_age, review_days)
            {
                conn.execute(
                    "UPDATE findings SET evidence_expires_at = ?1 WHERE id = ?2",
                    rusqlite::params![exp.to_rfc3339(), &id],
                )
                .map_err(|e| format!("Failed backfilling finding expiry: {e}"))?;
            }
        }

        let mut cc_limits: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT id, review_interval_days FROM common_controls")
            && let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        {
            for (id, days) in rows.flatten() {
                cc_limits.insert(id, days.max(1));
            }
        }

        let mut ccf_stmt = conn
            .prepare(
                "SELECT id, org_id, entity_id, common_control_id, evidence_ids
                 FROM common_control_findings
                 WHERE status = 'pass' AND evidence_expires_at IS NULL",
            )
            .map_err(|e| format!("Failed preparing common_control_findings backfill query: {e}"))?;
        let ccf_rows: Vec<(String, String, String, String, String)> = ccf_stmt
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map_err(|e| format!("Failed reading common_control_findings for backfill: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(ccf_stmt);

        for (id, org_id, entity_id, cc_id, ev_json) in ccf_rows {
            let ev_ids: Vec<String> = serde_json::from_str(&ev_json).unwrap_or_default();
            let review_days = cc_limits.get(&cc_id).copied().unwrap_or(365);
            let max_age_hours = review_days.saturating_mul(24).max(24);
            if let Some(exp) = compute_earliest_expiry(
                &org_id,
                &entity_id,
                &ev_ids,
                max_age_hours,
                Some(review_days),
            ) {
                conn.execute(
                    "UPDATE common_control_findings SET evidence_expires_at = ?1 WHERE id = ?2",
                    rusqlite::params![exp.to_rfc3339(), &id],
                )
                .map_err(|e| format!("Failed backfilling common control finding expiry: {e}"))?;
            }
        }

        Ok(())
    }

    fn migrate_finding_workflow(conn: &Connection) -> Result<(), String> {
        for (table, columns) in [
            (
                "findings",
                [
                    ("due_date", "TEXT"),
                    ("remediation_status", "TEXT NOT NULL DEFAULT 'open'"),
                    ("remediation_reason", "TEXT NOT NULL DEFAULT ''"),
                ]
                .as_slice(),
            ),
            (
                "finding_history",
                [
                    ("note", "TEXT NOT NULL DEFAULT ''"),
                    ("remediation_status", "TEXT"),
                    ("due_date", "TEXT"),
                ]
                .as_slice(),
            ),
        ] {
            let mut stmt = conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .map_err(|e| format!("Failed inspecting {table} columns: {e}"))?;
            let existing: std::collections::HashSet<String> = stmt
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(|e| format!("Failed listing {table} columns: {e}"))?
                .filter_map(Result::ok)
                .collect();
            drop(stmt);
            for (col, decl) in columns {
                if !existing.contains(*col) {
                    conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {decl}"), [])
                        .map_err(|e| format!("Failed adding column '{col}' to {table}: {e}"))?;
                }
            }
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS applicability_answers (
                 org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
                 entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
                 answers_json TEXT NOT NULL,
                 verdicts_json TEXT NOT NULL DEFAULT '{}',
                 excluded_frameworks_json TEXT NOT NULL DEFAULT '[]',
                 updated_by TEXT NOT NULL DEFAULT '',
                 updated_at TEXT NOT NULL,
                 PRIMARY KEY (org_id, entity_id)
             );
             CREATE INDEX IF NOT EXISTS ix_findings_tenant_remediation
                 ON findings(org_id, entity_id, remediation_status);
             CREATE INDEX IF NOT EXISTS ix_findings_tenant_due
                 ON findings(org_id, entity_id, due_date);",
        )
        .map_err(|e| format!("Failed creating v11 finding workflow schema: {e}"))?;
        Ok(())
    }

    fn migrate_installed_plugins_tree_hash(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(installed_plugins)")
            .map_err(|e| format!("Failed inspecting installed_plugins columns: {e}"))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing installed_plugins columns: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        if !existing.contains("tree_sha256") {
            conn.execute(
                "ALTER TABLE installed_plugins ADD COLUMN tree_sha256 TEXT",
                [],
            )
            .map_err(|e| format!("Failed adding tree_sha256 to installed_plugins: {e}"))?;
        }
        Ok(())
    }

    fn migrate_scale_v13(conn: &Connection) -> Result<(), String> {
        // job_runs gains retry/recovery columns. Fresh installs already
        // have them from schema.sql; older databases gain them here,
        // before scale_v13.sql indexes them.
        let mut stmt = conn
            .prepare("PRAGMA table_info(job_runs)")
            .map_err(|e| format!("Failed inspecting job_runs columns: {e}"))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing job_runs columns: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        for col in ["next_attempt_at", "heartbeat_at"] {
            if !existing.contains(col) {
                conn.execute_batch(&format!("ALTER TABLE job_runs ADD COLUMN {col} TEXT;"))
                    .map_err(|e| format!("Failed adding job_runs.{col}: {e}"))?;
            }
        }
        conn.execute_batch(SCALE_V13_SQL)
            .map_err(|e| format!("Failed applying scale migration: {e}"))
    }

    fn migrate_audit_hash_chain(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(audit_events)")
            .map_err(|e| format!("Failed inspecting audit_events columns: {e}"))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed listing audit_events columns: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        for col in [
            "prev_hash",
            "entry_hash",
            "actor_commitment",
            "actor_salt",
            "metadata_commitment",
            "metadata_salt",
        ] {
            if !existing.contains(col) {
                conn.execute(
                    &format!("ALTER TABLE audit_events ADD COLUMN {col} TEXT"),
                    [],
                )
                .map_err(|e| format!("Failed adding column '{col}' to audit_events: {e}"))?;
            }
        }
        // Backfill needs UPDATEs, which the immutability trigger
        // blocks; drop it for the backfill and recreate it with the
        // narrow lawful-erasure redaction exception.
        conn.execute_batch("DROP TRIGGER IF EXISTS trg_audit_events_no_update;")
            .map_err(|e| format!("Failed replacing audit immutability trigger: {e}"))?;
        // (rowid, id, org, entity, actor, action, target, metadata, at)
        type AuditRow = (
            i64,
            String,
            String,
            Option<String>,
            String,
            String,
            String,
            String,
            String,
        );
        let rows: Vec<AuditRow> = {
            let mut stmt = conn
                .prepare(
                    "SELECT rowid, id, org_id, entity_id, actor, action, target, metadata_json, at
                     FROM audit_events ORDER BY rowid ASC",
                )
                .map_err(|e| format!("Failed reading audit history for chaining: {e}"))?;
            let mapped = stmt
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                })
                .map_err(|e| format!("Failed reading audit history for chaining: {e}"))?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("Failed reading audit history for chaining: {e}"))?
        };
        let mut heads: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for (rowid, id, org_id, entity_id, actor, action, target, metadata, at) in rows {
            let prev = heads
                .get(&org_id)
                .cloned()
                .unwrap_or_else(|| AUDIT_GENESIS_HASH.to_string());
            let actor_salt = uuid::Uuid::new_v4().to_string();
            let metadata_salt = uuid::Uuid::new_v4().to_string();
            let actor_commitment = audit_commitment(&actor_salt, &actor);
            let metadata_commitment = audit_commitment(&metadata_salt, &metadata);
            let entry = audit_entry_hash(
                &prev,
                &id,
                &org_id,
                entity_id.as_deref(),
                &action,
                &target,
                &at,
                &actor_commitment,
                &metadata_commitment,
            );
            conn.execute(
                "UPDATE audit_events SET prev_hash = ?1, entry_hash = ?2,
                        actor_commitment = ?3, actor_salt = ?4,
                        metadata_commitment = ?5, metadata_salt = ?6
                 WHERE rowid = ?7",
                rusqlite::params![
                    prev,
                    entry,
                    actor_commitment,
                    actor_salt,
                    metadata_commitment,
                    metadata_salt,
                    rowid
                ],
            )
            .map_err(|e| format!("Failed chaining audit event {id}: {e}"))?;
            heads.insert(org_id, entry);
        }
        conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS ix_audit_events_entry_hash
                 ON audit_events(entry_hash) WHERE entry_hash IS NOT NULL;
             CREATE UNIQUE INDEX IF NOT EXISTS ix_audit_events_org_prev
                 ON audit_events(org_id, prev_hash) WHERE prev_hash IS NOT NULL;",
        )
        .map_err(|e| format!("Failed indexing audit hash chain: {e}"))?;
        conn.execute_batch(AUDIT_NO_UPDATE_TRIGGER_SQL)
            .map_err(|e| format!("Failed recreating audit immutability trigger: {e}"))?;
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
    /// of (or as well as) a single framework requirement. Also ensures the
    /// v3 common-control tables exist so genuine pre-v3 (v1/v2) databases can
    /// run v3..v14 before the final idempotent SCHEMA_SQL pass (issue #212).
    fn migrate_manual_evidence_common_control(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS common_controls (
                 id TEXT PRIMARY KEY,
                 title TEXT NOT NULL,
                 category TEXT NOT NULL DEFAULT 'general',
                 description TEXT NOT NULL,
                 evidence_types TEXT NOT NULL DEFAULT '[]',
                 test TEXT NOT NULL DEFAULT '{}',
                 manual_evidence TEXT,
                 owner_role_hint TEXT NOT NULL DEFAULT 'admin',
                 review_interval_days INTEGER NOT NULL DEFAULT 365,
                 version INTEGER NOT NULL DEFAULT 1,
                 status TEXT NOT NULL DEFAULT 'active',
                 source_bundle TEXT NOT NULL DEFAULT 'ce-bundled',
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS ix_common_controls_category
                 ON common_controls(category);
             CREATE TABLE IF NOT EXISTS control_mappings (
                 id TEXT PRIMARY KEY,
                 pack TEXT NOT NULL DEFAULT '',
                 framework TEXT NOT NULL,
                 framework_version TEXT NOT NULL DEFAULT '',
                 control_id TEXT NOT NULL,
                 common_control_id TEXT NOT NULL REFERENCES common_controls(id) ON DELETE CASCADE,
                 mapping_type TEXT NOT NULL DEFAULT 'related',
                 delta TEXT,
                 confidence TEXT NOT NULL DEFAULT 'low',
                 review_status TEXT NOT NULL DEFAULT 'final',
                 source TEXT NOT NULL DEFAULT '',
                 source_bundle TEXT NOT NULL DEFAULT 'ce-bundled',
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL,
                 UNIQUE(framework, framework_version, control_id, common_control_id)
             );
             CREATE INDEX IF NOT EXISTS ix_control_mappings_control
                 ON control_mappings(framework, control_id);
             CREATE INDEX IF NOT EXISTS ix_control_mappings_common
                 ON control_mappings(common_control_id);
             CREATE TABLE IF NOT EXISTS common_control_findings (
                 id TEXT PRIMARY KEY,
                 org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
                 entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
                 common_control_id TEXT NOT NULL,
                 title TEXT NOT NULL,
                 resource_id TEXT NOT NULL,
                 status TEXT NOT NULL DEFAULT 'unknown',
                 reason TEXT NOT NULL,
                 evidence_ids TEXT NOT NULL DEFAULT '[]',
                 details TEXT NOT NULL DEFAULT '{}',
                 first_seen TEXT NOT NULL,
                 last_seen TEXT NOT NULL,
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL,
                 UNIQUE(org_id, entity_id, common_control_id, resource_id)
             );
             CREATE INDEX IF NOT EXISTS ix_cc_findings_tenant_status
                 ON common_control_findings(org_id, entity_id, status);",
        )
        .map_err(|e| format!("Failed creating v3 common control tables: {e}"))?;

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
    /// Remediation due date as YYYY-MM-DD, when one is set.
    pub due_date: Option<String>,
    /// Mandatory review date (YYYY-MM-DD) for accepted_risk and false_positive
    /// decisions. Once this date passes, the finding returns to the posture
    /// denominator until re-reviewed (issue #216).
    #[serde(default)]
    pub decision_review_date: Option<String>,
    /// open | in_progress | accepted_risk | false_positive | remediated.
    /// Separate from the evaluation `status`: a failing control can be
    /// an accepted risk, and re-evaluation never overwrites this.
    pub remediation_status: String,
    /// Why the remediation status was chosen (required for
    /// accepted_risk and false_positive).
    pub remediation_reason: String,
    /// Earliest timestamp at which backing evidence for a `pass` finding
    /// becomes stale or expired. Used on read paths so stale passes are
    /// immediately degraded to `unknown` (issue #216).
    #[serde(default)]
    pub evidence_expires_at: Option<DateTime<Utc>>,
    /// Timestamp when this finding's resource disappeared from a complete
    /// collection run (soft-stale; NULL while active).
    #[serde(default)]
    pub stale_at: Option<DateTime<Utc>>,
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
    /// Triage note after this change ('' for evaluation-only rows).
    pub note: String,
    /// Remediation status after this change, when triage changed it.
    pub remediation_status: Option<String>,
    /// Due date after this change (YYYY-MM-DD), when triage set one.
    pub due_date: Option<String>,
    /// Review date after this change (YYYY-MM-DD), when triage set one for
    /// accepted_risk / false_positive.
    #[serde(default)]
    pub decision_review_date: Option<String>,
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
        let db = Database::from_connections(
            vec![Database::init_conn(conn).unwrap()],
            MigrationStatus {
                from_version: 0,
                to_version: Database::CURRENT_SCHEMA_VERSION,
                migrated: false,
                pre_migration_backup: None,
            },
        );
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
            err.contains("newer than this build supports") && err.contains("99"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn migration_lock_cannot_be_stolen_while_held_and_releases_on_drop() {
        let path = temp_db_path("lock-ownership");
        let lock_file = path.parent().unwrap().join("test.migration.lock");

        let guard = MigrationLockGuard::acquire(&path).unwrap();
        assert!(lock_file.is_file());

        // Another caller with a short timeout must block and fail cleanly
        // without stealing or deleting the active lock.
        let err =
            MigrationLockGuard::acquire_with_timeout(&path, std::time::Duration::from_millis(80))
                .err()
                .expect("second caller must not steal an active lock");
        assert!(
            err.contains("Timed out waiting for migration lock"),
            "{err}"
        );
        assert!(
            lock_file.is_file(),
            "failed contender must not delete the active lockfile"
        );

        // Once the owner drops its guard, the OS lock releases immediately.
        drop(guard);
        let guard2 =
            MigrationLockGuard::acquire_with_timeout(&path, std::time::Duration::from_millis(200))
                .expect("next caller must acquire lock immediately after release");
        drop(guard2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn migration_lock_serializes_concurrent_acquisitions() {
        use std::sync::atomic::AtomicUsize;

        let path = temp_db_path("lock-concurrent");
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(std::sync::Barrier::new(4));

        let mut handles = Vec::new();
        for _ in 0..4 {
            let p = path.clone();
            let active_c = Arc::clone(&active);
            let max_c = Arc::clone(&max_active);
            let b = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                b.wait();
                let _guard = MigrationLockGuard::acquire(&p).unwrap();
                let cur = active_c.fetch_add(1, Ordering::SeqCst) + 1;
                max_c.fetch_max(cur, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(30));
                active_c.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(
            max_active.load(Ordering::SeqCst),
            1,
            "at most one holder may own the migration lock at a time"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
