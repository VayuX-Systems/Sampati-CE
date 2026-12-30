//! Demo workspace: where it lives on disk and how it is filled with sample data.
//!
//! The demo workspace is a second, self-contained workspace with its own SQLite file, blob
//! directory and copy of the installed YAML compliance packs. Nothing is written to the primary
//! database, so removing the demo is deleting a directory and the append-only guarantees on the
//! primary `evidence` and `audit_events` tables are never involved.
//!
//! The sample data is not written per framework. It is derived from the rules of whatever packs
//! are installed: for each YAML control the seeder works out a field value that satisfies (or, for
//! a share of them, breaks) the rule, and the normal evaluator then produces the findings.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use crate::db::compat::params;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::AppState;
use crate::api::routes::auth_users::bootstrap_admin_in_db_with_hash;
use crate::config::Settings;
use crate::contracts::{
    CollectionStatus, ControlDefinition, EvidenceRecord, MapValue, RuleClause, RuleEngine,
    RuntimeKind, V1_SCHEMA_VERSION,
};
use crate::core::audit::append_audit_event;
use crate::core::exporters::generate_export;
use crate::core::normalizer::normalize_evidence_record;
use crate::core::pipeline::evaluate_controls_for_tenant;
use crate::core::plugin_loader::PluginRegistry;
use crate::core::security::hash_password_async;
use crate::db::{TenantScope, now_iso};

pub const DEMO_ORG_NAME: &str = "Fictional Co (demo data)";
pub const DEMO_ENTITY_NAME: &str = "Sample Entity (demo data)";
pub const DEMO_INDUSTRY: &str = "Sample data";
pub const DEMO_RESOURCE_ID: &str = "demo:fictional-co";
pub const DEMO_RESOURCE_NAME: &str = "Fictional Co (demo data)";
pub const DEMO_SOURCE_PLUGIN_ID: &str = "demo.seed";
pub const DEMO_ACTOR: &str = "demo-seed";
pub const DEMO_OWNER_EMAIL: &str = "demo-owner@demo.invalid";
pub const DEMO_EDITOR_EMAIL: &str = "demo-editor@demo.invalid";
pub const DEMO_VIEWER_EMAIL: &str = "demo-viewer@demo.invalid";

const MARKER_FILE: &str = "demo.json";
/// Written into a workspace directory the moment it is created. Reset and remove only ever
/// delete directories that carry this file (or the finished-seed marker).
const OWNER_FILE: &str = ".sampati-demo-workspace";

/// Largest single file that can be uploaded inside the demo workspace.
pub const DEMO_MAX_UPLOAD_BYTES: usize = 1024 * 1024;
/// Total size of all files uploaded into one demo workspace. A reset starts the count again.
pub const DEMO_UPLOAD_QUOTA_BYTES: u64 = 20 * 1024 * 1024;
/// Once the demo database is this large the workspace turns read-only until it is reset.
pub const DEMO_MAX_DATABASE_BYTES: u64 = 128 * 1024 * 1024;
const DEMO_NOTE: &str =
    "Fictional sample data created by Sampati demo mode. Not collected from any real system.";
const MAX_PACK_COPY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PACK_COPY_FILES: usize = 4000;

// ---------------------------------------------------------------------------------------------
// Seed plan (pure, no I/O)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceFreshness {
    /// Collected recently. Controls on it evaluate to pass or fail.
    Fresh,
    /// Collected long ago. Controls on it evaluate to unknown (stale).
    Stale,
    /// Never collected. Controls on it evaluate to unknown (missing).
    Missing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedEvidence {
    pub evidence_type: String,
    pub freshness: EvidenceFreshness,
    pub normalized: MapValue,
    pub raw: MapValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedManualUpload {
    pub control_id: String,
    pub file_type: String,
    pub expired: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SeedPlan {
    pub evidence: Vec<PlannedEvidence>,
    pub manual_uploads: Vec<PlannedManualUpload>,
    /// YAML controls whose rule the plan breaks on purpose.
    pub intended_failures: Vec<String>,
}

enum Want {
    Set(Value),
    Absent,
    Skip,
}

fn as_number(val: &Value) -> Option<f64> {
    match val {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn number_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn different_from(val: &Value) -> Value {
    match val {
        Value::Bool(b) => Value::Bool(!b),
        Value::Number(_) => as_number(val)
            .map(|n| number_value(n + 1.0))
            .unwrap_or_else(|| json!(1)),
        Value::String(s) => Value::String(format!("not-{s}")),
        _ => Value::String("demo-other-value".to_string()),
    }
}

/// A value for `clause.field` that makes the clause evaluate to true (`matching`) or false.
fn value_for_clause(clause: &RuleClause, matching: bool) -> Want {
    let target = clause.value.as_ref();
    let num = target.and_then(as_number);
    let shifted = |delta: f64| match num {
        Some(n) => Want::Set(number_value(n + delta)),
        None => Want::Skip,
    };
    let unlisted = || Want::Set(Value::String("demo-unlisted-value".to_string()));
    let first_listed = || match target.and_then(Value::as_array).and_then(|a| a.first()) {
        Some(v) => Want::Set(v.clone()),
        None => Want::Skip,
    };
    let containing = || match target {
        Some(Value::String(s)) => Want::Set(Value::String(s.clone())),
        Some(other) => Want::Set(Value::Array(vec![other.clone()])),
        None => Want::Skip,
    };
    let not_containing = || match target {
        Some(Value::String(s)) if s.is_empty() => Want::Skip,
        Some(Value::String(_)) => Want::Set(Value::String(String::new())),
        Some(_) => Want::Set(Value::Array(vec![])),
        None => Want::Skip,
    };
    let equal = || match target {
        Some(v) => Want::Set(v.clone()),
        None => Want::Skip,
    };
    let unequal = || match target {
        Some(v) => Want::Set(different_from(v)),
        None => Want::Skip,
    };

    match (clause.op.as_str(), matching) {
        ("exists", true) | ("not_exists", false) => Want::Set(Value::Bool(true)),
        ("exists", false) | ("not_exists", true) => Want::Absent,
        ("eq", true) | ("neq", false) => equal(),
        ("eq", false) | ("neq", true) => unequal(),
        ("gt", true) => shifted(1.0),
        ("gt", false) => shifted(0.0),
        ("gte", true) => shifted(0.0),
        ("gte", false) => shifted(-1.0),
        ("lt", true) => shifted(-1.0),
        ("lt", false) => shifted(0.0),
        ("lte", true) => shifted(0.0),
        ("lte", false) => shifted(1.0),
        ("in", true) | ("not_in", false) => first_listed(),
        ("in", false) | ("not_in", true) => unlisted(),
        ("contains", true) | ("not_contains", false) => containing(),
        ("contains", false) | ("not_contains", true) => not_containing(),
        // A regex cannot be inverted in general. Leaving the field out makes the clause false.
        ("regex", false) => Want::Absent,
        _ => Want::Skip,
    }
}

/// Where a rule field lives inside an evidence record, mirroring the evaluator's lookup.
fn field_location(field: &str) -> Option<(bool, Vec<&str>)> {
    if matches!(
        field,
        "resource_id" | "resource_name" | "evidence_type" | "collection_status"
    ) {
        return None;
    }
    let (in_raw, path) = if let Some(rest) = field.strip_prefix("raw.") {
        (true, rest)
    } else if let Some(rest) = field.strip_prefix("normalized.") {
        (false, rest)
    } else {
        (false, field)
    };
    let parts: Vec<&str> = path.split('.').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    Some((in_raw, parts))
}

fn get_path<'a>(map: &'a MapValue, parts: &[&str]) -> Option<&'a Value> {
    let (first, rest) = parts.split_first()?;
    let mut curr = map.get(*first)?;
    for part in rest {
        curr = curr.get(*part)?;
    }
    Some(curr)
}

fn set_path(map: &mut MapValue, parts: &[&str], value: Option<Value>) {
    let Some((first, rest)) = parts.split_first() else {
        return;
    };
    if rest.is_empty() {
        match value {
            Some(v) => {
                map.insert((*first).to_string(), v);
            }
            None => {
                map.remove(*first);
            }
        }
        return;
    }
    if value.is_none() && !map.contains_key(*first) {
        return;
    }
    let mut curr = map.entry((*first).to_string()).or_insert_with(|| json!({}));
    for (idx, part) in rest.iter().enumerate() {
        if !curr.is_object() {
            *curr = json!({});
        }
        let obj = curr.as_object_mut().expect("just made an object");
        if idx == rest.len() - 1 {
            match value {
                Some(v) => {
                    obj.insert((*part).to_string(), v);
                }
                None => {
                    obj.remove(*part);
                }
            }
            return;
        }
        curr = obj.entry((*part).to_string()).or_insert_with(|| json!({}));
    }
}

fn apply_clause(record: &mut PlannedEvidence, clause: &RuleClause, matching: bool, keep: bool) {
    let Some((in_raw, parts)) = field_location(&clause.field) else {
        return;
    };
    let map = if in_raw {
        &mut record.raw
    } else {
        &mut record.normalized
    };
    match value_for_clause(clause, matching) {
        Want::Skip => {}
        Want::Absent => set_path(map, &parts, None),
        Want::Set(new_val) => {
            // Two controls can put different bounds on one field (for example "<= 90" and
            // "<= 30"). While building the passing baseline, keep the tighter bound so both hold.
            if keep
                && let (Some(old), Some(new)) = (
                    get_path(map, &parts).and_then(as_number),
                    as_number(&new_val),
                )
            {
                let tighter = match clause.op.as_str() {
                    "lte" | "lt" => old <= new,
                    "gte" | "gt" => old >= new,
                    _ => false,
                };
                if tighter {
                    return;
                }
            }
            set_path(map, &parts, Some(new_val));
        }
    }
}

/// Work out the sample evidence for a set of controls.
///
/// The shape of the result is fixed by position, not by chance, so a reset always gives the same
/// workspace: one evidence type in eight is stale and one in eight is missing, every fifth YAML
/// control per framework is broken on purpose, and of every ten manual controls per framework six
/// get a current document, one an expired document and three none.
pub fn plan_seed(controls: &[ControlDefinition]) -> SeedPlan {
    let mut sorted: Vec<&ControlDefinition> = controls.iter().collect();
    sorted.sort_by(|a, b| {
        (&a.framework, &a.framework_version, &a.control_id).cmp(&(
            &b.framework,
            &b.framework_version,
            &b.control_id,
        ))
    });

    let evidence_types: BTreeSet<&str> = sorted
        .iter()
        .filter(|c| c.rule.engine != RuleEngine::Manual)
        .flat_map(|c| c.requires.iter().map(String::as_str))
        .collect();

    let mut records: BTreeMap<String, PlannedEvidence> = BTreeMap::new();
    for (idx, evidence_type) in evidence_types.iter().enumerate() {
        let freshness = match idx % 8 {
            5 => EvidenceFreshness::Stale,
            7 => EvidenceFreshness::Missing,
            _ => EvidenceFreshness::Fresh,
        };
        let mut raw = MapValue::new();
        raw.insert("demo_data".to_string(), Value::Bool(true));
        raw.insert("note".to_string(), Value::String(DEMO_NOTE.to_string()));
        records.insert(
            (*evidence_type).to_string(),
            PlannedEvidence {
                evidence_type: (*evidence_type).to_string(),
                freshness,
                normalized: MapValue::new(),
                raw,
            },
        );
    }

    let yaml_controls: Vec<&ControlDefinition> = sorted
        .iter()
        .copied()
        .filter(|c| c.rule.engine == RuleEngine::Yaml && !c.requires.is_empty())
        .collect();

    // Baseline: every YAML rule holds.
    for control in &yaml_controls {
        let Some(record) = records.get_mut(&control.requires[0]) else {
            continue;
        };
        for clause in &control.rule.all_of {
            apply_clause(record, clause, true, true);
        }
        if let Some(clause) = control.rule.any_of.first() {
            apply_clause(record, clause, true, true);
        }
        for clause in &control.rule.none_of {
            apply_clause(record, clause, false, true);
        }
    }

    // Then break a fixed share of the controls that sit on fresh evidence.
    let mut intended_failures = Vec::new();
    let mut per_framework: BTreeMap<&str, usize> = BTreeMap::new();
    for control in &yaml_controls {
        let Some(record) = records.get_mut(&control.requires[0]) else {
            continue;
        };
        if record.freshness != EvidenceFreshness::Fresh {
            continue;
        }
        let counter = per_framework.entry(control.framework.as_str()).or_insert(0);
        let position = *counter;
        *counter += 1;
        if position % 5 != 2 {
            continue;
        }
        if let Some(clause) = control.rule.all_of.first() {
            apply_clause(record, clause, false, false);
        } else if !control.rule.any_of.is_empty() {
            for clause in &control.rule.any_of {
                apply_clause(record, clause, false, false);
            }
        } else if let Some(clause) = control.rule.none_of.first() {
            apply_clause(record, clause, true, false);
        } else {
            continue;
        }
        intended_failures.push(control.control_id.clone());
    }

    let mut manual_uploads = Vec::new();
    let mut per_framework_manual: BTreeMap<&str, usize> = BTreeMap::new();
    for control in sorted
        .iter()
        .filter(|c| c.rule.engine == RuleEngine::Manual)
    {
        let counter = per_framework_manual
            .entry(control.framework.as_str())
            .or_insert(0);
        let position = *counter;
        *counter += 1;
        let expired = match position % 10 {
            3 => true,
            6 | 8 | 9 => continue,
            _ => false,
        };
        let file_type = control
            .manual_evidence
            .as_ref()
            .and_then(|m| m.accepted_types.first())
            .cloned()
            .unwrap_or_else(|| "pdf".to_string());
        manual_uploads.push(PlannedManualUpload {
            control_id: control.control_id.clone(),
            file_type,
            expired,
        });
    }

    SeedPlan {
        evidence: records.into_values().collect(),
        manual_uploads,
        intended_failures,
    }
}

// ---------------------------------------------------------------------------------------------
// On-disk layout
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct DemoPaths {
    pub root: PathBuf,
    pub database_path: PathBuf,
    pub storage_dir: PathBuf,
    pub plugins_dir: PathBuf,
}

impl DemoPaths {
    fn at(root: PathBuf) -> Self {
        Self {
            database_path: root.join("sampati-demo.db"),
            storage_dir: root.join("blobs"),
            plugins_dir: root.join("plugins"),
            root,
        }
    }

    /// A fresh directory under `base`. Each seed gets its own directory so that a reset never
    /// has to reuse a database file that an in-flight request may still hold open.
    pub fn new_generation(base: &Path) -> Result<Self, String> {
        let paths = Self::at(base.join(Uuid::new_v4().simple().to_string()));
        std::fs::create_dir_all(&paths.plugins_dir)
            .map_err(|e| format!("Failed creating demo workspace directory: {e}"))?;
        std::fs::write(paths.root.join(OWNER_FILE), b"sampati demo workspace\n")
            .map_err(|e| format!("Failed marking demo workspace directory: {e}"))?;
        Ok(paths)
    }

    /// Bytes the demo database takes on disk, write-ahead log included.
    pub fn database_bytes(database_path: &Path) -> u64 {
        let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let mut wal = database_path.as_os_str().to_owned();
        wal.push("-wal");
        size(database_path) + size(Path::new(&wal))
    }
}

/// Subdirectories of `base` that are real directories (a symlink is never followed).
fn real_subdirs(base: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

/// Absolute form of `path` with symlinks resolved as far as the path exists, so two spellings
/// of one location compare equal.
fn resolved(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut clean = PathBuf::new();
    for part in absolute.components() {
        match part {
            std::path::Component::ParentDir => {
                clean.pop();
            }
            std::path::Component::CurDir => {}
            other => clean.push(other),
        }
    }
    let mut missing = Vec::new();
    let mut existing = clean.as_path();
    loop {
        if let Ok(real) = existing.canonicalize() {
            let mut out = real;
            out.extend(missing.iter().rev());
            return out;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name.to_owned());
                existing = parent;
            }
            _ => return clean,
        }
    }
}

/// Why the configured demo directory must not be used, if it must not.
///
/// Reset and remove delete directories under the demo directory, so it has to be a place of its
/// own: not the folder that holds the primary database, and not the same as, above or inside the
/// primary evidence or plugin directories.
pub fn demo_dir_problem(settings: &Settings) -> Option<String> {
    let demo = resolved(&settings.demo_dir);
    if demo.parent().is_none() {
        return Some("SAMPATI_DEMO_DIR must not be the filesystem root".to_string());
    }
    let mut protected: Vec<(&str, PathBuf, bool)> = vec![
        (
            "evidence storage directory",
            resolved(&settings.storage_dir),
            true,
        ),
        ("plugins directory", resolved(&settings.plugins_dir), true),
    ];
    if settings.database_path.as_os_str() != ":memory:" {
        protected.push(("database", resolved(&settings.database_path), false));
    }
    for (label, path, is_dir) in protected {
        if path.starts_with(&demo) {
            return Some(format!(
                "SAMPATI_DEMO_DIR ({}) is the same as or contains the primary {label} ({}). \
                 Point it at a directory of its own.",
                demo.display(),
                path.display()
            ));
        }
        if is_dir && demo.starts_with(&path) {
            return Some(format!(
                "SAMPATI_DEMO_DIR ({}) is inside the primary {label} ({}). \
                 Point it at a directory of its own.",
                demo.display(),
                path.display()
            ));
        }
    }
    None
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DemoSeedSummary {
    pub seeded_at: String,
    pub packs: usize,
    pub controls: usize,
    pub evidence_records: usize,
    pub manual_uploads: usize,
    pub findings_pass: usize,
    pub findings_fail: usize,
    pub findings_partial: usize,
    pub findings_unknown: usize,
}

pub fn write_marker(paths: &DemoPaths, summary: &DemoSeedSummary) -> Result<(), String> {
    let body = serde_json::to_vec_pretty(summary)
        .map_err(|e| format!("Failed encoding demo marker: {e}"))?;
    std::fs::write(paths.root.join(MARKER_FILE), body)
        .map_err(|e| format!("Failed writing demo marker: {e}"))
}

/// The seeded demo workspace under `base`, if there is one. A directory without the marker is a
/// seed that never finished and is ignored.
pub fn find_existing(base: &Path) -> Option<(DemoPaths, DemoSeedSummary)> {
    let mut found: Vec<(DemoPaths, DemoSeedSummary)> = real_subdirs(base)
        .into_iter()
        .filter_map(|path| {
            let body = std::fs::read(path.join(MARKER_FILE)).ok()?;
            let summary: DemoSeedSummary = serde_json::from_slice(&body).ok()?;
            let paths = DemoPaths::at(path);
            paths.database_path.is_file().then_some((paths, summary))
        })
        .collect();
    found.sort_by(|a, b| a.1.seeded_at.cmp(&b.1.seeded_at));
    found.pop()
}

/// Delete every demo workspace under `base`, and nothing else: a directory is only touched if
/// demo mode created it (it carries the owner file or the seed marker). Anything else that
/// happens to sit in `base` is left alone.
///
/// Seed markers go first, so that even if a file cannot be deleted right now (an open handle on
/// Windows) the leftover is never picked up as a demo workspace again. The owner file stays, so
/// the next reset or remove tries the leftover again.
pub fn remove_all(base: &Path) -> Result<(), String> {
    let dirs: Vec<PathBuf> = real_subdirs(base)
        .into_iter()
        .filter(|dir| dir.join(OWNER_FILE).is_file() || dir.join(MARKER_FILE).is_file())
        .collect();
    for dir in &dirs {
        let marker = dir.join(MARKER_FILE);
        if marker.exists() {
            std::fs::remove_file(&marker)
                .map_err(|e| format!("Failed removing demo workspace marker: {e}"))?;
        }
    }
    for dir in &dirs {
        if let Err(err) = std::fs::remove_dir_all(dir) {
            tracing::warn!(
                "Could not fully delete demo workspace directory '{}': {err}",
                dir.display()
            );
        }
    }
    let _ = std::fs::remove_dir(base);
    Ok(())
}

fn copy_dir(src: &Path, dst: &Path, bytes: &mut u64, files: &mut usize) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("Failed creating '{}': {e}", dst.display()))?;
    let entries =
        std::fs::read_dir(src).map_err(|e| format!("Failed reading '{}': {e}", src.display()))?;
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let from = entry.path();
        let to = dst.join(&name);
        if file_type.is_dir() {
            copy_dir(&from, &to, bytes, files)?;
        } else if file_type.is_file() {
            *files += 1;
            *bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
            if *files > MAX_PACK_COPY_FILES || *bytes > MAX_PACK_COPY_BYTES {
                return Err(
                    "Installed compliance packs are too large to copy into the demo workspace"
                        .to_string(),
                );
            }
            std::fs::copy(&from, &to)
                .map_err(|e| format!("Failed copying '{}': {e}", from.display()))?;
        }
        // Symlinks and anything else are left out on purpose.
    }
    Ok(())
}

/// Copy the installed, enabled, pure-YAML compliance packs into the demo workspace. Packs that
/// run code (a subprocess check) and platform plugins are left out: the demo never executes
/// plugin code and never talks to a real system.
pub fn copy_compliance_packs(
    registry: &PluginRegistry,
    disabled: &HashSet<String>,
    dest_plugins_dir: &Path,
) -> Result<usize, String> {
    let mut ids: Vec<&String> = registry.compliance_plugins.keys().collect();
    ids.sort();
    let mut bytes = 0u64;
    let mut files = 0usize;
    let mut copied = 0usize;
    for id in ids {
        let plugin = &registry.compliance_plugins[id];
        let runs_code = plugin.command.is_some()
            || plugin
                .manifest
                .runtime
                .as_ref()
                .is_some_and(|r| *r != RuntimeKind::Yaml)
            || plugin
                .controls
                .iter()
                .any(|c| c.rule.engine == RuleEngine::Subprocess);
        if runs_code || disabled.contains(id) {
            continue;
        }
        let Some(dir_name) = plugin.plugin_dir.file_name() else {
            continue;
        };
        copy_dir(
            &plugin.plugin_dir,
            &dest_plugins_dir.join(dir_name),
            &mut bytes,
            &mut files,
        )?;
        copied += 1;
    }
    Ok(copied)
}

/// Settings for the demo workspace: the primary settings pointed at the demo directory, with
/// everything that reaches outside the process switched off.
pub fn demo_settings(primary: &Settings, paths: &DemoPaths) -> Settings {
    let derived = |label: &[u8]| {
        let mut hasher = Sha256::new();
        hasher.update(label);
        hasher.update(primary.jwt_secret.as_bytes());
        hex::encode(hasher.finalize())
    };

    let mut settings = primary.clone();
    settings.database_path = paths.database_path.clone();
    settings.storage_dir = paths.storage_dir.clone();
    settings.plugins_dir = paths.plugins_dir.clone();
    // A separate signing key: a demo session token is never valid on the primary workspace.
    settings.jwt_secret = derived(b"sampati-demo-workspace|");
    let mut digest_hasher = Sha256::new();
    digest_hasher.update(b"sampati-demo-api-key-digest|");
    digest_hasher.update(primary.api_key_digest_secret.as_bytes());
    settings.api_key_digest_secret = hex::encode(digest_hasher.finalize());
    // A key ring of its own as well: the demo never holds the keys that protect real secrets.
    settings.encryption_keys = vec![format!("demo:{}", derived(b"sampati-demo-keyring|"))];
    settings.max_upload_bytes = primary.max_upload_bytes.min(DEMO_MAX_UPLOAD_BYTES);
    settings.scheduler_enabled = false;
    settings.marketplace_enabled = false;
    settings.ai_provider = "none".to_string();
    settings.ai_model = String::new();
    settings.ai_api_key = String::new();
    settings.ai_base_url = String::new();
    settings.demo_workspace = true;
    settings
}

// ---------------------------------------------------------------------------------------------
// Seeding
// ---------------------------------------------------------------------------------------------

fn random_password() -> String {
    format!("{}-{}", Uuid::new_v4(), Uuid::new_v4())
}

fn insert_demo_user(
    conn: &crate::db::compat::Connection,
    scope: &TenantScope,
    email: &str,
    full_name: &str,
    role: &str,
    password_hash: &str,
    now: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, sso_subject, last_login_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, NULL, NULL, ?8, ?8)",
        params![
            Uuid::new_v4().to_string(),
            &scope.org_id,
            &scope.entity_id,
            email,
            full_name,
            password_hash,
            role,
            now
        ],
    )
    .map_err(|e| format!("Failed creating demo user: {e}"))?;
    Ok(())
}

fn insert_evidence(
    conn: &crate::db::compat::Connection,
    scope: &TenantScope,
    planned: &PlannedEvidence,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let collected_at = match planned.freshness {
        EvidenceFreshness::Fresh => now - Duration::hours(2),
        EvidenceFreshness::Stale => now - Duration::days(5 * 365),
        EvidenceFreshness::Missing => return Ok(()),
    };
    let record = normalize_evidence_record(
        EvidenceRecord {
            schema_version: V1_SCHEMA_VERSION.to_string(),
            evidence_type: planned.evidence_type.clone(),
            resource_id: DEMO_RESOURCE_ID.to_string(),
            resource_name: DEMO_RESOURCE_NAME.to_string(),
            source_plugin_id: DEMO_SOURCE_PLUGIN_ID.to_string(),
            collection_status: CollectionStatus::Complete,
            collected_at,
            raw: planned.raw.clone(),
            normalized: planned.normalized.clone(),
            collection_error: None,
            content_hash: None,
        },
        DEMO_SOURCE_PLUGIN_ID,
        &[],
    );
    conn.execute(
        "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
         VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?7, ?8, ?9, NULL, ?10, ?11, ?12, NULL, ?13, ?14)",
        params![
            Uuid::new_v4().to_string(),
            &scope.org_id,
            &scope.entity_id,
            &record.schema_version,
            &record.source_plugin_id,
            &record.evidence_type,
            &record.resource_id,
            &record.resource_name,
            record.collection_status.as_str(),
            serde_json::to_string(&record.raw).unwrap_or_else(|_| "{}".to_string()),
            serde_json::to_string(&record.normalized).unwrap_or_else(|_| "{}".to_string()),
            record.content_hash.unwrap_or_default(),
            collected_at.to_rfc3339(),
            now.to_rfc3339(),
        ],
    )
    .map_err(|e| format!("Failed inserting demo evidence: {e}"))?;
    Ok(())
}

fn insert_manual_upload(
    conn: &crate::db::compat::Connection,
    scope: &TenantScope,
    planned: &PlannedManualUpload,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let (created_at, expires_at) = if planned.expired {
        (now - Duration::days(200), now - Duration::days(20))
    } else {
        (now - Duration::days(10), now + Duration::days(170))
    };
    let title = format!("Sample document for {} (demo data)", planned.control_id);
    let document_ref = format!("demo://fictional-co/{}", planned.control_id);
    let summary = "Fictional sample entry created by demo mode. No real document is attached.";
    let mut hasher = Sha256::new();
    hasher.update(format!("{}|{title}|{document_ref}|{summary}", planned.control_id).as_bytes());
    conn.execute(
        "INSERT INTO manual_evidence_uploads (id, org_id, entity_id, control_id, title, document_ref, file_type, summary, content_hash, submitted_by, expires_at, storage_key, original_filename, mime_type, size_bytes, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, NULL, NULL, NULL, ?12)",
        params![
            Uuid::new_v4().to_string(),
            &scope.org_id,
            &scope.entity_id,
            &planned.control_id,
            &title,
            &document_ref,
            &planned.file_type,
            summary,
            hex::encode(hasher.finalize()),
            DEMO_ACTOR,
            expires_at.to_rfc3339(),
            created_at.to_rfc3339(),
        ],
    )
    .map_err(|e| format!("Failed inserting demo manual evidence: {e}"))?;
    Ok(())
}

/// Fill an empty demo workspace: a fictional organization, three demo users, sample evidence
/// derived from the installed packs, one evaluation run and one ready-made export.
pub async fn seed_demo_workspace(state: &AppState) -> Result<DemoSeedSummary, String> {
    if !state.settings.demo_workspace {
        return Err("Refusing to seed demo data outside the demo workspace".to_string());
    }

    let registry = state.registry.read().expect("registry poisoned").clone();
    let controls: Vec<ControlDefinition> = registry
        .compliance_plugins
        .values()
        .flat_map(|p| p.controls.iter().cloned())
        .collect();
    let plan = plan_seed(&controls);
    let now = Utc::now();

    // Hash off the async executor, before taking the database lock.
    // Nobody signs in to these accounts with a password; sessions are issued
    // by the demo endpoints. The hashes are of random values thrown away.
    let owner_hash = hash_password_async(random_password()).await?;
    let unusable_hash = hash_password_async(random_password()).await?;

    let scope = {
        let conn = state.db.lock();
        let (owner, _) = bootstrap_admin_in_db_with_hash(
            &conn,
            DEMO_ORG_NAME,
            DEMO_ENTITY_NAME,
            DEMO_INDUSTRY,
            DEMO_OWNER_EMAIL,
            "Demo Owner",
            &owner_hash,
        )?;
        let scope = TenantScope {
            org_id: owner.org_id,
            entity_id: owner.default_entity_id,
        };

        let tx = conn
            .unchecked_transaction()
            .map_err(|e| format!("Failed starting demo seed transaction: {e}"))?;
        let stamp = now_iso();
        insert_demo_user(
            &tx,
            &scope,
            DEMO_EDITOR_EMAIL,
            "Demo Editor",
            "editor",
            &unusable_hash,
            &stamp,
        )?;
        insert_demo_user(
            &tx,
            &scope,
            DEMO_VIEWER_EMAIL,
            "Demo Viewer",
            "viewer",
            &unusable_hash,
            &stamp,
        )?;
        for planned in &plan.evidence {
            insert_evidence(&tx, &scope, planned, now)?;
        }
        for planned in &plan.manual_uploads {
            insert_manual_upload(&tx, &scope, planned, now)?;
        }
        append_audit_event(
            &tx,
            &scope.org_id,
            Some(&scope.entity_id),
            DEMO_ACTOR,
            "demo.seed",
            &scope.entity_id,
            json!({
                "note": DEMO_NOTE,
                "evidence_types": plan.evidence.len(),
                "manual_uploads": plan.manual_uploads.len(),
            }),
        )?;
        tx.commit()
            .map_err(|e| format!("Failed committing demo seed: {e}"))?;
        scope
    };

    let evaluation = evaluate_controls_for_tenant(
        &state.db,
        &scope,
        &registry,
        state.executor.as_ref(),
        state.extensions.as_ref(),
        DEMO_ACTOR,
        None,
        None,
    )
    .await?;

    {
        let conn = state.db.lock();
        generate_export(&conn, &scope, DEMO_ACTOR, "csv", None, None)?;
    }

    Ok(DemoSeedSummary {
        seeded_at: now.to_rfc3339(),
        packs: registry.compliance_plugins.len(),
        controls: controls.len(),
        evidence_records: plan
            .evidence
            .iter()
            .filter(|e| e.freshness != EvidenceFreshness::Missing)
            .count(),
        manual_uploads: plan.manual_uploads.len(),
        findings_pass: evaluation.pass_count,
        findings_fail: evaluation.fail_count,
        findings_partial: evaluation.partial_count,
        findings_unknown: evaluation.unknown_count,
    })
}
