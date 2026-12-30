use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use crate::db::compat::{Connection, OptionalExtension, params};
use chrono::{DateTime, Utc};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::{Archive, EntryType};
use zip::ZipArchive;

use crate::contracts::{PluginType, RuleEngine, RuntimeKind};
use crate::core::audit::append_audit_event;
use crate::core::plugin_loader::{
    PluginRegistry, SyncSummary, discover_plugins, reconcile_compliance_plugins,
};
use crate::db::{now_iso, parse_dt};

const MAX_ARCHIVE_BYTES: usize = 50 * 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 4000;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginProvenance {
    #[serde(default)]
    pub repository_url: Option<String>,
    #[serde(default)]
    pub commit_sha: Option<String>,
    #[serde(default)]
    pub artifact_sha256: Option<String>,
    #[serde(default)]
    pub manifest_sha256: Option<String>,
    #[serde(default)]
    pub verified_by: Option<String>,
    #[serde(default)]
    pub verified_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledPluginRecord {
    pub plugin_id: String,
    pub plugin_type: String,
    pub dir_name: String,
    pub source: String,
    pub enabled: bool,
    pub version: String,
    pub name: String,
    pub installed_by: String,
    pub installed_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub control_count: usize,
    pub removable: bool,
    #[serde(flatten, default)]
    pub provenance: PluginProvenance,
}

pub fn sanitize_plugin_dir_name(plugin_id: &str) -> Result<String, String> {
    let cleaned: String = plugin_id
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('.').to_string();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("Invalid plugin id for directory name".to_string());
    }
    Ok(trimmed)
}

fn sanitize_archive_entry_path(raw: &Path) -> Result<PathBuf, String> {
    if raw.is_absolute() {
        return Err(format!(
            "Absolute path '{}' forbidden in plugin archive",
            raw.display()
        ));
    }
    let mut clean = PathBuf::new();
    for comp in raw.components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.contains('\\') || s == ".." {
                    return Err(format!("Unsafe path component '{s}' in plugin archive"));
                }
                clean.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Path traversal '{}' forbidden in plugin archive",
                    raw.display()
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("Empty archive path".to_string());
    }
    Ok(clean)
}

fn extract_tar_gz(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let gz = GzDecoder::new(Cursor::new(bytes));
    let mut archive = Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| format!("Invalid tar.gz archive: {e}"))?;

    let mut total_unpacked: u64 = 0;
    let mut count: usize = 0;

    for entry_res in entries {
        count += 1;
        if count > MAX_ARCHIVE_ENTRIES {
            return Err("Plugin archive exceeds maximum file count limit".to_string());
        }
        let mut entry = entry_res.map_err(|e| format!("Failed reading tar entry: {e}"))?;
        let etype = entry.header().entry_type();
        let raw_path = entry
            .path()
            .map_err(|e| format!("Invalid tar entry path: {e}"))?
            .to_path_buf();

        if matches!(
            etype,
            EntryType::XHeader
                | EntryType::XGlobalHeader
                | EntryType::GNULongName
                | EntryType::GNULongLink
        ) {
            continue;
        }
        if matches!(
            etype,
            EntryType::Symlink
                | EntryType::Link
                | EntryType::Char
                | EntryType::Block
                | EntryType::Fifo
        ) {
            return Err(format!(
                "Unsupported special/link entry '{}' in plugin archive",
                raw_path.display()
            ));
        }

        let rel = match sanitize_archive_entry_path(&raw_path) {
            Ok(p) => p,
            Err(_) if raw_path == Path::new(".") || raw_path == Path::new("./") => continue,
            Err(e) => return Err(e),
        };
        let target = dest.join(&rel);

        if etype == EntryType::Directory {
            std::fs::create_dir_all(&target)
                .map_err(|e| format!("Failed creating plugin subdirectory: {e}"))?;
            continue;
        }
        if etype != EntryType::Regular && etype != EntryType::Continuous {
            continue;
        }

        let size = entry.header().size().unwrap_or(0);
        total_unpacked = total_unpacked.saturating_add(size);
        if total_unpacked > MAX_UNPACKED_BYTES {
            return Err("Plugin archive exceeds maximum unpacked size limit".to_string());
        }

        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating parent directory: {e}"))?;
        }

        let mut buf = Vec::with_capacity(usize::try_from(size).unwrap_or(0).min(1024 * 1024));
        entry
            .by_ref()
            .take(MAX_UNPACKED_BYTES)
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed extracting '{}': {e}", rel.display()))?;
        std::fs::write(&target, &buf)
            .map_err(|e| format!("Failed writing '{}': {e}", rel.display()))?;

        #[cfg(unix)]
        if let Ok(mode) = entry.header().mode()
            && (mode & 0o111) != 0
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
        }
    }

    Ok(())
}

fn extract_zip(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Invalid ZIP archive: {e}"))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err("ZIP archive exceeds maximum entry limit".to_string());
    }

    let mut total_unpacked: u64 = 0;
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("Failed reading ZIP entry: {e}"))?;
        let raw_name = file
            .name()
            .map_err(|e| format!("Invalid ZIP entry header: {e}"))?
            .into_owned();
        if file.is_symlink() {
            return Err(format!(
                "Symlink entry '{raw_name}' forbidden in plugin ZIP"
            ));
        }
        let rel = match sanitize_archive_entry_path(Path::new(&raw_name)) {
            Ok(p) => p,
            Err(_) if raw_name == "./" || raw_name == "." => continue,
            Err(e) => return Err(e),
        };
        let target = dest.join(&rel);

        if file.is_dir() {
            std::fs::create_dir_all(&target)
                .map_err(|e| format!("Failed creating ZIP dir: {e}"))?;
            continue;
        }

        total_unpacked = total_unpacked.saturating_add(file.size());
        if total_unpacked > MAX_UNPACKED_BYTES {
            return Err("Plugin ZIP exceeds maximum unpacked size limit".to_string());
        }

        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating ZIP parent dir: {e}"))?;
        }

        let mut buf = Vec::new();
        file.by_ref()
            .take(MAX_UNPACKED_BYTES)
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed extracting '{}': {e}", rel.display()))?;
        std::fs::write(&target, &buf)
            .map_err(|e| format!("Failed writing '{}': {e}", rel.display()))?;

        #[cfg(unix)]
        if let Some(mode) = file.unix_mode()
            && (mode & 0o111) != 0
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
        }
    }

    Ok(())
}

fn find_plugin_root(staging: &Path) -> Result<PathBuf, String> {
    if staging.join("manifest.yaml").is_file() || staging.join("manifest.yml").is_file() {
        return Ok(staging.to_path_buf());
    }

    let dirs: Vec<PathBuf> = std::fs::read_dir(staging)
        .map_err(|e| format!("Failed reading extracted staging dir: {e}"))?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| !n.starts_with('.') && n != "__MACOSX")
        })
        .collect();

    if dirs.len() == 1 {
        let single = &dirs[0];
        if single.join("manifest.yaml").is_file() || single.join("manifest.yml").is_file() {
            return Ok(single.clone());
        }
    }

    Err(
        "Plugin archive must contain 'manifest.yaml' at root or inside a single top-level directory"
            .to_string(),
    )
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("Failed creating '{}': {e}", dst.display()))?;
    for entry in
        std::fs::read_dir(src).map_err(|e| format!("Failed reading '{}': {e}", src.display()))?
    {
        let entry = entry.map_err(|e| format!("Dir entry error: {e}"))?;
        let file_type = entry
            .file_type()
            .map_err(|e| format!("File type error: {e}"))?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if file_type.is_symlink() {
            return Err("Symlinks are not allowed inside plugin directories".to_string());
        }
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            std::fs::copy(&src_path, &dst_path)
                .map_err(|e| format!("Failed copying '{}': {e}", src_path.display()))?;
            #[cfg(unix)]
            if let Ok(meta) = std::fs::metadata(&src_path) {
                let _ = std::fs::set_permissions(&dst_path, meta.permissions());
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn upsert_installed_plugin_row(
    conn: &Connection,
    plugin_id: &str,
    plugin_type: &str,
    dir_name: &str,
    source: &str,
    version: &str,
    name: &str,
    actor: &str,
    control_count: usize,
    provenance: &PluginProvenance,
) -> Result<InstalledPluginRecord, String> {
    let now = now_iso();
    conn.execute(
        "INSERT INTO installed_plugins (
            plugin_id, plugin_type, dir_name, source, enabled, version, name, installed_by, installed_at, updated_at,
            repository_url, commit_sha, artifact_sha256, manifest_sha256, verified_by, verified_at
         )
         VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6, ?7, ?8, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT(plugin_id) DO UPDATE SET
           plugin_type = excluded.plugin_type,
           dir_name = excluded.dir_name,
           source = excluded.source,
           enabled = 1,
           version = excluded.version,
           name = excluded.name,
           installed_by = excluded.installed_by,
           updated_at = excluded.updated_at,
           repository_url = excluded.repository_url,
           commit_sha = excluded.commit_sha,
           artifact_sha256 = excluded.artifact_sha256,
           manifest_sha256 = excluded.manifest_sha256,
           verified_by = excluded.verified_by,
           verified_at = excluded.verified_at",
        params![
            plugin_id,
            plugin_type,
            dir_name,
            source,
            version,
            name,
            actor,
            &now,
            &provenance.repository_url,
            &provenance.commit_sha,
            &provenance.artifact_sha256,
            &provenance.manifest_sha256,
            &provenance.verified_by,
            &provenance.verified_at,
        ],
    )
    .map_err(|e| format!("Failed persisting installed plugin metadata: {e}"))?;

    Ok(InstalledPluginRecord {
        plugin_id: plugin_id.to_string(),
        plugin_type: plugin_type.to_string(),
        dir_name: dir_name.to_string(),
        source: source.to_string(),
        enabled: true,
        version: version.to_string(),
        name: name.to_string(),
        installed_by: actor.to_string(),
        installed_at: parse_dt(&now),
        updated_at: parse_dt(&now),
        control_count,
        removable: true,
        provenance: provenance.clone(),
    })
}

fn manifest_sha256_hex(plugin_dir: &Path) -> Result<String, String> {
    let manifest_path = if plugin_dir.join("manifest.yaml").is_file() {
        plugin_dir.join("manifest.yaml")
    } else if plugin_dir.join("manifest.yml").is_file() {
        plugin_dir.join("manifest.yml")
    } else {
        return Err("Missing manifest.yaml in staged plugin directory".to_string());
    };
    let bytes = std::fs::read(&manifest_path)
        .map_err(|e| format!("Failed reading staged manifest for SHA-256 verification: {e}"))?;
    Ok(hex::encode(Sha256::digest(&bytes)))
}

#[derive(Debug, Default)]
struct StageInstallConstraints<'a> {
    require_pure_yaml: bool,
    expected_plugin_id: Option<&'a str>,
    expected_version: Option<&'a str>,
    expected_manifest_sha256: Option<&'a str>,
}

#[allow(clippy::too_many_arguments)]
fn commit_staged_plugin(
    staged_root: &Path,
    plugins_dir: &Path,
    conn: &Connection,
    source: &str,
    actor: &str,
    org_id: Option<&str>,
    entity_id: Option<&str>,
    provenance: &PluginProvenance,
    constraints: StageInstallConstraints<'_>,
) -> Result<(PluginRegistry, InstalledPluginRecord), String> {
    let validate_container = tempfile::tempdir()
        .map_err(|e| format!("Failed creating plugin validation staging dir: {e}"))?;
    let candidate_dir = validate_container.path().join("candidate");
    copy_dir_recursive(staged_root, &candidate_dir)?;

    if let Some(expected_manifest_hash) = constraints.expected_manifest_sha256 {
        let actual_manifest_hash = manifest_sha256_hex(&candidate_dir)?;
        if !actual_manifest_hash.eq_ignore_ascii_case(expected_manifest_hash) {
            return Err(format!(
                "Manifest integrity mismatch (expected {expected_manifest_hash}, got {actual_manifest_hash})"
            ));
        }
    }

    let staged_registry = discover_plugins(validate_container.path());
    if let Some(err) = staged_registry.load_errors.get("candidate") {
        return Err(format!("Plugin package validation failed: {err}"));
    }

    let (plugin_id, plugin_type, version, name, control_count) = if let Some(p) =
        staged_registry.platform_plugins.values().next()
    {
        if constraints.require_pure_yaml {
            return Err("YAML installer accepts compliance plugins only; use Archive Upload for platform plugins".to_string());
        }
        (
            p.manifest.id.clone(),
            "platform".to_string(),
            p.manifest.version.clone(),
            p.manifest.name.clone(),
            0usize,
        )
    } else if let Some(c) = staged_registry.compliance_plugins.values().next() {
        if constraints.require_pure_yaml
            && (c.manifest.runtime == Some(RuntimeKind::Node)
                || c.manifest.runtime == Some(RuntimeKind::Binary)
                || c.controls
                    .iter()
                    .any(|ctrl| ctrl.rule.engine == RuleEngine::Subprocess))
        {
            return Err(
                "YAML pack installer supports declarative YAML/manual rules only; upload an archive for subprocess compliance plugins"
                    .to_string(),
            );
        }
        (
            c.manifest.id.clone(),
            "compliance".to_string(),
            c.manifest.version.clone(),
            c.manifest.name.clone(),
            c.controls.len(),
        )
    } else {
        return Err("No valid platform or compliance plugin found in package".to_string());
    };

    if let Some(expected_id) = constraints.expected_plugin_id
        && plugin_id != expected_id
    {
        return Err(format!(
            "Archive manifest id '{plugin_id}' does not match expected plugin_id '{expected_id}'"
        ));
    }
    if let Some(expected_ver) = constraints.expected_version
        && version != expected_ver
    {
        return Err(format!(
            "Archive manifest version '{version}' does not match pinned version '{expected_ver}'"
        ));
    }

    std::fs::create_dir_all(plugins_dir)
        .map_err(|e| format!("Failed creating plugins directory: {e}"))?;

    let dir_name = sanitize_plugin_dir_name(&plugin_id)?;
    let target_dir = plugins_dir.join(&dir_name);
    if target_dir.exists() {
        std::fs::remove_dir_all(&target_dir)
            .map_err(|e| format!("Failed replacing existing plugin folder: {e}"))?;
    }
    copy_dir_recursive(&candidate_dir, &target_dir)?;

    let rec = upsert_installed_plugin_row(
        conn,
        &plugin_id,
        &plugin_type,
        &dir_name,
        source,
        &version,
        &name,
        actor,
        control_count,
        provenance,
    )?;

    let registry = discover_plugins(plugins_dir);
    reconcile_compliance_plugins(conn, &registry)?;

    if let Some(oid) = org_id {
        let _ = append_audit_event(
            conn,
            oid,
            entity_id,
            actor,
            if source == "marketplace_unverified" {
                "plugin.marketplace.install_unverified"
            } else if source == "marketplace" {
                "plugin.marketplace.install"
            } else {
                "plugin.install"
            },
            &plugin_id,
            serde_json::json!({
                "plugin_type": plugin_type,
                "source": source,
                "version": version,
                "control_count": control_count,
                "commit_sha": provenance.commit_sha,
                "artifact_sha256": provenance.artifact_sha256,
            }),
        );
    }

    Ok((registry, rec))
}

#[allow(clippy::too_many_arguments)]
pub fn install_plugin_archive_from_source(
    plugins_dir: &Path,
    conn: &Connection,
    filename: &str,
    bytes: &[u8],
    actor: &str,
    org_id: Option<&str>,
    entity_id: Option<&str>,
    source: &str,
    provenance: &PluginProvenance,
    expected_plugin_id: Option<&str>,
    expected_version: Option<&str>,
    expected_manifest_sha256: Option<&str>,
) -> Result<(PluginRegistry, InstalledPluginRecord), String> {
    if bytes.is_empty() {
        return Err("Plugin archive is empty".to_string());
    }
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "Plugin archive exceeds maximum compressed size of {} MB",
            MAX_ARCHIVE_BYTES / (1024 * 1024)
        ));
    }

    let extract_dir =
        tempfile::tempdir().map_err(|e| format!("Failed creating extraction staging dir: {e}"))?;
    let lower = filename.trim().to_ascii_lowercase();
    if lower.ends_with(".zip") {
        extract_zip(bytes, extract_dir.path())?;
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        extract_tar_gz(bytes, extract_dir.path())?;
    } else {
        return Err(
            "Unsupported archive format. Use a .tar.gz, .tgz, or .zip plugin bundle".to_string(),
        );
    }

    let plugin_root = find_plugin_root(extract_dir.path())?;
    commit_staged_plugin(
        &plugin_root,
        plugins_dir,
        conn,
        source,
        actor,
        org_id,
        entity_id,
        provenance,
        StageInstallConstraints {
            require_pure_yaml: false,
            expected_plugin_id,
            expected_version,
            expected_manifest_sha256,
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn install_plugin_archive(
    plugins_dir: &Path,
    conn: &Connection,
    filename: &str,
    bytes: &[u8],
    actor: &str,
    org_id: Option<&str>,
    entity_id: Option<&str>,
) -> Result<(PluginRegistry, InstalledPluginRecord), String> {
    install_plugin_archive_from_source(
        plugins_dir,
        conn,
        filename,
        bytes,
        actor,
        org_id,
        entity_id,
        "ui_archive",
        &PluginProvenance::default(),
        None,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn install_yaml_compliance_pack(
    plugins_dir: &Path,
    conn: &Connection,
    manifest_yaml: &str,
    controls_yaml: &str,
    laws: &[(String, String)],
    actor: &str,
    org_id: Option<&str>,
    entity_id: Option<&str>,
) -> Result<(PluginRegistry, InstalledPluginRecord), String> {
    if manifest_yaml.trim().is_empty() || controls_yaml.trim().is_empty() {
        return Err("Both manifest.yaml and controls.yaml are required".to_string());
    }

    let staging =
        tempfile::tempdir().map_err(|e| format!("Failed creating YAML staging dir: {e}"))?;
    std::fs::write(staging.path().join("manifest.yaml"), manifest_yaml)
        .map_err(|e| format!("Failed writing staged manifest.yaml: {e}"))?;

    let controls_dir = staging.path().join("controls");
    std::fs::create_dir_all(&controls_dir)
        .map_err(|e| format!("Failed creating staged controls dir: {e}"))?;
    std::fs::write(controls_dir.join("controls.yaml"), controls_yaml)
        .map_err(|e| format!("Failed writing staged controls.yaml: {e}"))?;

    if !laws.is_empty() {
        let laws_dir = staging.path().join("laws");
        std::fs::create_dir_all(&laws_dir)
            .map_err(|e| format!("Failed creating staged laws dir: {e}"))?;
        for (raw_name, content) in laws {
            let safe_name: String = raw_name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let final_name = if safe_name.ends_with(".md") || safe_name.ends_with(".txt") {
                safe_name
            } else {
                format!("{safe_name}.md")
            };
            std::fs::write(laws_dir.join(final_name), content)
                .map_err(|e| format!("Failed writing law excerpt: {e}"))?;
        }
    }

    commit_staged_plugin(
        staging.path(),
        plugins_dir,
        conn,
        "ui_yaml",
        actor,
        org_id,
        entity_id,
        &PluginProvenance::default(),
        StageInstallConstraints {
            require_pure_yaml: true,
            ..Default::default()
        },
    )
}

#[derive(Debug, Clone)]
struct ExistingInstalledMeta {
    source: String,
    enabled: bool,
    installed_by: String,
    installed_at: String,
    provenance: PluginProvenance,
}

pub fn sync_installed_plugins_table(
    plugins_dir: &Path,
    conn: &Connection,
    registry: &PluginRegistry,
) -> Result<Vec<InstalledPluginRecord>, String> {
    let mut existing_meta: HashMap<String, ExistingInstalledMeta> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT plugin_id, source, enabled, installed_by, installed_at,
                        repository_url, commit_sha, artifact_sha256, manifest_sha256, verified_by, verified_at
                 FROM installed_plugins",
            )
            .map_err(|e| format!("Failed querying installed_plugins: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    ExistingInstalledMeta {
                        source: r.get(1)?,
                        enabled: r.get::<_, i64>(2)? != 0,
                        installed_by: r.get(3)?,
                        installed_at: r.get(4)?,
                        provenance: PluginProvenance {
                            repository_url: r.get(5)?,
                            commit_sha: r.get(6)?,
                            artifact_sha256: r.get(7)?,
                            manifest_sha256: r.get(8)?,
                            verified_by: r.get(9)?,
                            verified_at: r.get(10)?,
                        },
                    },
                ))
            })
            .map_err(|e| format!("Failed mapping installed_plugins: {e}"))?;
        for item in rows {
            let (pid, meta) = item.map_err(|e| format!("installed_plugins row error: {e}"))?;
            existing_meta.insert(pid, meta);
        }
    }

    let canon_root = std::fs::canonicalize(plugins_dir).ok();
    let now = now_iso();
    let mut active_ids = HashSet::new();
    let mut records = Vec::new();

    for p in registry.platform_plugins.values() {
        active_ids.insert(p.manifest.id.clone());
        let dir_name = p
            .plugin_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&p.manifest.id)
            .to_string();
        let meta = existing_meta
            .get(&p.manifest.id)
            .cloned()
            .unwrap_or_else(|| ExistingInstalledMeta {
                source: "filesystem".to_string(),
                enabled: true,
                installed_by: "system:discovery".to_string(),
                installed_at: now.clone(),
                provenance: PluginProvenance::default(),
            });
        let removable = canon_root.as_ref().is_some_and(|root| {
            std::fs::canonicalize(&p.plugin_dir).is_ok_and(|c| c.starts_with(root))
        });

        conn.execute(
            "INSERT INTO installed_plugins (
                plugin_id, plugin_type, dir_name, source, enabled, version, name, installed_by, installed_at, updated_at,
                repository_url, commit_sha, artifact_sha256, manifest_sha256, verified_by, verified_at
             )
             VALUES (?1, 'platform', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(plugin_id) DO UPDATE SET
               dir_name = excluded.dir_name,
               version = excluded.version,
               name = excluded.name,
               updated_at = excluded.updated_at",
            params![
                &p.manifest.id,
                &dir_name,
                &meta.source,
                if meta.enabled { 1i64 } else { 0i64 },
                &p.manifest.version,
                &p.manifest.name,
                &meta.installed_by,
                &meta.installed_at,
                &now,
                &meta.provenance.repository_url,
                &meta.provenance.commit_sha,
                &meta.provenance.artifact_sha256,
                &meta.provenance.manifest_sha256,
                &meta.provenance.verified_by,
                &meta.provenance.verified_at,
            ],
        )
        .map_err(|e| format!("Failed syncing installed platform plugin '{}': {e}", p.manifest.id))?;

        records.push(InstalledPluginRecord {
            plugin_id: p.manifest.id.clone(),
            plugin_type: PluginType::Platform.as_str().to_string(),
            dir_name,
            source: meta.source,
            enabled: meta.enabled,
            version: p.manifest.version.clone(),
            name: p.manifest.name.clone(),
            installed_by: meta.installed_by,
            installed_at: parse_dt(&meta.installed_at),
            updated_at: parse_dt(&now),
            control_count: 0,
            removable,
            provenance: meta.provenance,
        });
    }

    for c in registry.compliance_plugins.values() {
        active_ids.insert(c.manifest.id.clone());
        let dir_name = c
            .plugin_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&c.manifest.id)
            .to_string();
        let meta = existing_meta
            .get(&c.manifest.id)
            .cloned()
            .unwrap_or_else(|| ExistingInstalledMeta {
                source: "filesystem".to_string(),
                enabled: true,
                installed_by: "system:discovery".to_string(),
                installed_at: now.clone(),
                provenance: PluginProvenance::default(),
            });
        let removable = canon_root.as_ref().is_some_and(|root| {
            std::fs::canonicalize(&c.plugin_dir).is_ok_and(|cpath| cpath.starts_with(root))
        });

        conn.execute(
            "INSERT INTO installed_plugins (
                plugin_id, plugin_type, dir_name, source, enabled, version, name, installed_by, installed_at, updated_at,
                repository_url, commit_sha, artifact_sha256, manifest_sha256, verified_by, verified_at
             )
             VALUES (?1, 'compliance', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(plugin_id) DO UPDATE SET
               dir_name = excluded.dir_name,
               version = excluded.version,
               name = excluded.name,
               updated_at = excluded.updated_at",
            params![
                &c.manifest.id,
                &dir_name,
                &meta.source,
                if meta.enabled { 1i64 } else { 0i64 },
                &c.manifest.version,
                &c.manifest.name,
                &meta.installed_by,
                &meta.installed_at,
                &now,
                &meta.provenance.repository_url,
                &meta.provenance.commit_sha,
                &meta.provenance.artifact_sha256,
                &meta.provenance.manifest_sha256,
                &meta.provenance.verified_by,
                &meta.provenance.verified_at,
            ],
        )
        .map_err(|e| format!("Failed syncing installed compliance plugin '{}': {e}", c.manifest.id))?;

        records.push(InstalledPluginRecord {
            plugin_id: c.manifest.id.clone(),
            plugin_type: PluginType::Compliance.as_str().to_string(),
            dir_name,
            source: meta.source,
            enabled: meta.enabled,
            version: c.manifest.version.clone(),
            name: c.manifest.name.clone(),
            installed_by: meta.installed_by,
            installed_at: parse_dt(&meta.installed_at),
            updated_at: parse_dt(&now),
            control_count: c.controls.len(),
            removable,
            provenance: meta.provenance,
        });
    }

    for stale_id in existing_meta.keys() {
        if !active_ids.contains(stale_id) {
            let _ = conn.execute(
                "DELETE FROM installed_plugins WHERE plugin_id = ?1",
                params![stale_id],
            );
        }
    }

    records.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    Ok(records)
}

#[allow(clippy::too_many_arguments)]
pub fn set_plugin_enabled(
    plugins_dir: &Path,
    conn: &Connection,
    registry: &PluginRegistry,
    plugin_id: &str,
    enabled: bool,
    actor: &str,
    org_id: &str,
    entity_id: &str,
) -> Result<SyncSummary, String> {
    sync_installed_plugins_table(plugins_dir, conn, registry)?;
    let updated = conn
        .execute(
            "UPDATE installed_plugins SET enabled = ?1, updated_at = ?2 WHERE plugin_id = ?3",
            params![if enabled { 1i64 } else { 0i64 }, now_iso(), plugin_id],
        )
        .map_err(|e| format!("Failed updating plugin enabled flag: {e}"))?;
    if updated == 0 {
        return Err(format!("Plugin '{plugin_id}' not found"));
    }

    if !enabled {
        conn.execute(
            "UPDATE plugin_instances SET enabled = 0, updated_at = ?1 WHERE plugin_id = ?2",
            params![now_iso(), plugin_id],
        )
        .map_err(|e| format!("Failed pausing plugin instances: {e}"))?;
    }

    let summary = reconcile_compliance_plugins(conn, registry)?;
    let _ = append_audit_event(
        conn,
        org_id,
        Some(entity_id),
        actor,
        "plugin.toggle",
        plugin_id,
        serde_json::json!({ "enabled": enabled }),
    );
    Ok(summary)
}

pub fn uninstall_plugin(
    plugins_dir: &Path,
    conn: &Connection,
    registry: &PluginRegistry,
    plugin_id: &str,
    actor: &str,
    org_id: &str,
    entity_id: &str,
) -> Result<(PluginRegistry, SyncSummary), String> {
    let dir_on_disk = registry
        .platform_plugins
        .get(plugin_id)
        .map(|p| p.plugin_dir.clone())
        .or_else(|| {
            registry
                .compliance_plugins
                .get(plugin_id)
                .map(|c| c.plugin_dir.clone())
        })
        .ok_or_else(|| format!("Plugin '{plugin_id}' is not currently installed"))?;

    let canon_root = std::fs::canonicalize(plugins_dir)
        .map_err(|_| "Managed plugins directory does not exist".to_string())?;
    let canon_target = std::fs::canonicalize(&dir_on_disk)
        .map_err(|_| "Plugin directory missing on disk".to_string())?;
    if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
        return Err(
            "Refusing to delete plugin directory outside managed SAMPATI_PLUGINS_DIR".to_string(),
        );
    }

    // Remove owned instances & encrypted secrets across tenants while leaving immutable evidence untouched
    let mut inst_stmt = conn
        .prepare(
            "SELECT id, org_id, entity_id, secret_refs FROM plugin_instances WHERE plugin_id = ?1",
        )
        .map_err(|e| format!("Failed querying instances for plugin uninstall: {e}"))?;
    let instances: Vec<(String, String, String, String)> = inst_stmt
        .query_map(params![plugin_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map_err(|e| format!("Failed mapping instances: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting instances: {e}"))?;
    drop(inst_stmt);

    for (iid, oid, eid, refs_json) in instances {
        let refs: HashMap<String, String> = serde_json::from_str(&refs_json).unwrap_or_default();
        for sid in refs.values() {
            let _ = conn.execute(
                "DELETE FROM encrypted_secrets WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
                params![sid, &oid, &eid],
            );
        }
        conn.execute("DELETE FROM plugin_instances WHERE id = ?1", params![iid])
            .map_err(|e| format!("Failed removing plugin instance during uninstall: {e}"))?;
    }

    std::fs::remove_dir_all(&canon_target)
        .map_err(|e| format!("Failed removing plugin directory from disk: {e}"))?;

    conn.execute(
        "DELETE FROM installed_plugins WHERE plugin_id = ?1",
        params![plugin_id],
    )
    .map_err(|e| format!("Failed removing installed_plugins record: {e}"))?;

    // Check remaining DB record cleanup (even if empty table)
    let _existing_row: Option<String> = conn
        .query_row(
            "SELECT plugin_id FROM installed_plugins WHERE plugin_id = ?1",
            params![plugin_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None);

    let next_registry = discover_plugins(plugins_dir);
    let summary = reconcile_compliance_plugins(conn, &next_registry)?;

    let _ = append_audit_event(
        conn,
        org_id,
        Some(entity_id),
        actor,
        "plugin.uninstall",
        plugin_id,
        serde_json::json!({
            "pruned_controls": summary.pruned_controls,
            "pruned_chunks": summary.pruned_chunks,
        }),
    );

    Ok((next_registry, summary))
}
