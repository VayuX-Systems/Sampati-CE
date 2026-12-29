// SPDX-License-Identifier: AGPL-3.0-or-later
//! Instance backup, restore verification and data export (issue #60).
//!
//! A backup is a set of files (database snapshot, evidence blobs, config)
//! plus a manifest with a SHA-256 per file. Verification detects a
//! corrupt or incomplete backup before anything is restored. Full data
//! export uses open formats: JSON for structured data, CSV per table.
//!
//! Domain logic only. Scheduling, taking the live SQLite snapshot and
//! the restore command are the remaining wiring step; see
//! `docs/backup-restore.md` for the disaster-recovery procedure.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const BACKUP_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupFile {
    pub path: String,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    pub path: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub format_version: u32,
    pub created_at: String,
    pub entries: Vec<BackupEntry>,
    /// SHA-256 of the canonical manifest body, so manifest edits are
    /// detected too.
    pub manifest_sha256: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn manifest_hash(created_at: &str, entries: &[BackupEntry]) -> Result<String, String> {
    let body = serde_json::json!({
        "format_version": BACKUP_FORMAT_VERSION,
        "created_at": created_at,
        "entries": entries,
    });
    let bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    Ok(sha256_hex(&bytes))
}

/// Build a manifest over the files that make up a backup.
pub fn create_backup(files: &[BackupFile], created_at: &str) -> Result<BackupManifest, String> {
    if files.is_empty() {
        return Err("backup must contain at least one file".into());
    }
    let mut entries: Vec<BackupEntry> = Vec::with_capacity(files.len());
    for file in files {
        if file.path.is_empty() || file.path.starts_with('/') || file.path.contains("..") {
            return Err(format!("invalid backup path: {:?}", file.path));
        }
        if entries.iter().any(|e| e.path == file.path) {
            return Err(format!("duplicate backup path: {}", file.path));
        }
        entries.push(BackupEntry {
            path: file.path.clone(),
            sha256: sha256_hex(&file.content),
            size_bytes: file.content.len() as u64,
        });
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(BackupManifest {
        format_version: BACKUP_FORMAT_VERSION,
        created_at: created_at.to_string(),
        manifest_sha256: manifest_hash(created_at, &entries)?,
        entries,
    })
}

/// Verify a backup before restoring it. A corrupt, missing or extra
/// file is an error, never a silent partial restore.
pub fn verify_backup(manifest: &BackupManifest, files: &[BackupFile]) -> Result<(), String> {
    if manifest.format_version != BACKUP_FORMAT_VERSION {
        return Err(format!(
            "unsupported backup format version {}",
            manifest.format_version
        ));
    }
    if manifest_hash(&manifest.created_at, &manifest.entries)? != manifest.manifest_sha256 {
        return Err("backup manifest was modified".into());
    }
    if files.len() != manifest.entries.len() {
        return Err(format!(
            "backup has {} files, manifest lists {}",
            files.len(),
            manifest.entries.len()
        ));
    }
    for entry in &manifest.entries {
        let file = files
            .iter()
            .find(|f| f.path == entry.path)
            .ok_or_else(|| format!("missing file in backup: {}", entry.path))?;
        if file.content.len() as u64 != entry.size_bytes
            || sha256_hex(&file.content) != entry.sha256
        {
            return Err(format!("corrupt file in backup: {}", entry.path));
        }
    }
    Ok(())
}

/// Full structured export in an open format. `tables` maps a table name
/// to its rows as JSON values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceExport {
    pub format_version: u32,
    pub exported_at: String,
    pub tables: BTreeMap<String, Vec<serde_json::Value>>,
}

impl InstanceExport {
    pub fn new(exported_at: &str, tables: BTreeMap<String, Vec<serde_json::Value>>) -> Self {
        Self {
            format_version: BACKUP_FORMAT_VERSION,
            exported_at: exported_at.to_string(),
            tables,
        }
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn from_json(raw: &str) -> Result<Self, String> {
        let export: Self = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        if export.format_version != BACKUP_FORMAT_VERSION {
            return Err(format!(
                "unsupported export format version {}",
                export.format_version
            ));
        }
        Ok(export)
    }
}

/// Render rows as CSV with a stable, sorted column order.
pub fn rows_to_csv(rows: &[BTreeMap<String, String>]) -> String {
    let mut columns: Vec<String> = Vec::new();
    for row in rows {
        for key in row.keys() {
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
    }
    columns.sort();
    let mut out = columns
        .iter()
        .map(|c| csv_cell(c))
        .collect::<Vec<_>>()
        .join(",");
    out.push('\n');
    for row in rows {
        let cells: Vec<String> = columns
            .iter()
            .map(|c| csv_cell(row.get(c).map(String::as_str).unwrap_or("")))
            .collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

fn csv_cell(raw: &str) -> String {
    if raw.contains([',', '"', '\n']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_string()
    }
}
