use chrono::Utc;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use crate::db::compat::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use uuid::Uuid;

use crate::contracts::{
    CheckContext, CheckResult, CollectContext, ControlDefinition, ControlsFile, EvidenceBatch,
    HealthCheckResult, PROTOCOL_VERSION, PluginManifest, PluginType, ProtocolMethod,
    ProtocolRequest, ProtocolResponse, RuleEngine, RuntimeKind, redact_string, validate_control,
    validate_manifest,
};
use crate::core::posture::record_posture_snapshot;
use crate::db::{TenantScope, now_iso};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LawChunkSpec {
    pub framework: String,
    pub source: String,
    pub clause: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct LoadedPlatformPlugin {
    pub manifest: PluginManifest,
    pub plugin_dir: PathBuf,
    pub command: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LoadedCompliancePlugin {
    pub manifest: PluginManifest,
    pub plugin_dir: PathBuf,
    pub command: Option<Vec<String>>,
    pub controls: Vec<ControlDefinition>,
    pub law_chunks: Vec<LawChunkSpec>,
}

#[derive(Debug, Clone, Default)]
pub struct PluginRegistry {
    pub platform_plugins: HashMap<String, LoadedPlatformPlugin>,
    pub compliance_plugins: HashMap<String, LoadedCompliancePlugin>,
    pub load_errors: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncSummary {
    pub synced_controls: usize,
    pub pruned_controls: usize,
    pub pruned_chunks: usize,
    pub platform_plugins: usize,
    pub compliance_plugins: usize,
    pub load_errors: HashMap<String, String>,
}

pub trait PluginExecutor: Send + Sync {
    fn health_check<'a>(
        &'a self,
        plugin: &'a LoadedPlatformPlugin,
        context: &'a CollectContext,
    ) -> BoxFuture<'a, HealthCheckResult>;

    fn collect<'a>(
        &'a self,
        plugin: &'a LoadedPlatformPlugin,
        context: &'a CollectContext,
    ) -> BoxFuture<'a, EvidenceBatch>;

    fn evaluate_check<'a>(
        &'a self,
        plugin: &'a LoadedCompliancePlugin,
        context: &'a CheckContext,
    ) -> BoxFuture<'a, Vec<CheckResult>>;
}

#[derive(Debug, Clone)]
pub struct SubprocessPluginExecutor {
    pub timeout: Duration,
}

impl Default for SubprocessPluginExecutor {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
        }
    }
}

impl SubprocessPluginExecutor {
    pub fn new(timeout: Duration) -> Self {
        Self { timeout }
    }

    async fn invoke(
        &self,
        plugin_dir: &Path,
        command: &[String],
        request: &ProtocolRequest,
        known_secrets: &[String],
    ) -> Result<Value, String> {
        let secret_refs: Vec<&str> = known_secrets.iter().map(String::as_str).collect();
        let (program, args) = command
            .split_first()
            .ok_or_else(|| "Plugin command vector is empty".to_string())?;

        let stdin_payload = serde_json::to_vec(request)
            .map_err(|e| format!("Failed encoding protocol request: {e}"))?;

        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(plugin_dir)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        if let Ok(path_env) = std::env::var("PATH") {
            cmd.env("PATH", path_env);
        }
        if let Ok(node_path) = std::env::var("NODE_PATH") {
            cmd.env("NODE_PATH", node_path);
        }

        let mut child = cmd.spawn().map_err(|e| {
            format!(
                "Failed spawning plugin process '{}': {}",
                program,
                redact_string(&e.to_string(), &secret_refs)
            )
        })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&stdin_payload)
                .await
                .map_err(|e| format!("Failed writing plugin stdin: {e}"))?;
            drop(stdin);
        }

        let output = tokio::time::timeout(self.timeout, child.wait_with_output())
            .await
            .map_err(|_| {
                format!(
                    "Plugin subprocess timed out after {}s",
                    self.timeout.as_secs()
                )
            })?
            .map_err(|e| {
                format!(
                    "Plugin subprocess wait error: {}",
                    redact_string(&e.to_string(), &secret_refs)
                )
            })?;

        let stdout_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr_str =
            redact_string(String::from_utf8_lossy(&output.stderr).trim(), &secret_refs);

        if !output.status.success() && stdout_str.is_empty() {
            return Err(format!(
                "Plugin exited with status {}{}",
                output.status,
                if stderr_str.is_empty() {
                    String::new()
                } else {
                    format!(": {stderr_str}")
                }
            ));
        }

        let last_line = stdout_str
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .ok_or_else(|| {
                format!(
                    "Plugin produced empty stdout{}",
                    if stderr_str.is_empty() {
                        String::new()
                    } else {
                        format!(" (stderr: {stderr_str})")
                    }
                )
            })?;

        let response: ProtocolResponse = serde_json::from_str(last_line).map_err(|e| {
            format!(
                "Invalid JSON response from plugin: {} (raw redacted)",
                redact_string(&e.to_string(), &secret_refs)
            )
        })?;

        if !response.ok {
            let msg = response
                .error
                .unwrap_or_else(|| "Plugin returned ok=false without error message".to_string());
            return Err(redact_string(&msg, &secret_refs));
        }

        response
            .result
            .ok_or_else(|| "Plugin returned ok=true with null result".to_string())
    }
}

impl PluginExecutor for SubprocessPluginExecutor {
    fn health_check<'a>(
        &'a self,
        plugin: &'a LoadedPlatformPlugin,
        context: &'a CollectContext,
    ) -> BoxFuture<'a, HealthCheckResult> {
        Box::pin(async move {
            let known: Vec<String> = context.secrets.values().cloned().collect();
            let req = ProtocolRequest {
                protocol_version: PROTOCOL_VERSION.to_string(),
                method: ProtocolMethod::HealthCheck,
                context: Some(context.clone()),
                check_request: None,
            };
            let val = self
                .invoke(&plugin.plugin_dir, &plugin.command, &req, &known)
                .await?;
            serde_json::from_value(val)
                .map_err(|e| format!("Invalid HealthCheckResult from plugin: {e}"))
        })
    }

    fn collect<'a>(
        &'a self,
        plugin: &'a LoadedPlatformPlugin,
        context: &'a CollectContext,
    ) -> BoxFuture<'a, EvidenceBatch> {
        Box::pin(async move {
            let known: Vec<String> = context.secrets.values().cloned().collect();
            let req = ProtocolRequest {
                protocol_version: PROTOCOL_VERSION.to_string(),
                method: ProtocolMethod::Collect,
                context: Some(context.clone()),
                check_request: None,
            };
            let val = self
                .invoke(&plugin.plugin_dir, &plugin.command, &req, &known)
                .await?;
            serde_json::from_value(val)
                .map_err(|e| format!("Invalid EvidenceBatch from plugin: {e}"))
        })
    }

    fn evaluate_check<'a>(
        &'a self,
        plugin: &'a LoadedCompliancePlugin,
        context: &'a CheckContext,
    ) -> BoxFuture<'a, Vec<CheckResult>> {
        Box::pin(async move {
            let cmd = plugin.command.as_ref().ok_or_else(|| {
                format!(
                    "Compliance plugin '{}' has no executable command for subprocess rule evaluation",
                    plugin.manifest.id
                )
            })?;
            let req = ProtocolRequest {
                protocol_version: PROTOCOL_VERSION.to_string(),
                method: ProtocolMethod::EvaluateCheck,
                context: None,
                check_request: Some(context.clone()),
            };
            let val = self.invoke(&plugin.plugin_dir, cmd, &req, &[]).await?;
            serde_json::from_value(val)
                .map_err(|e| format!("Invalid Vec<CheckResult> from compliance plugin: {e}"))
        })
    }
}

fn ensure_safe_relative(plugin_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if p.is_absolute() || rel.trim().is_empty() {
        return Err(format!(
            "Plugin path '{rel}' must be relative to plugin dir"
        ));
    }
    for comp in p.components() {
        if !matches!(comp, Component::Normal(_) | Component::CurDir) {
            return Err(format!(
                "Path traversal is not permitted in plugin path '{rel}'"
            ));
        }
    }
    let candidate = plugin_dir.join(p);
    let canon_dir = std::fs::canonicalize(plugin_dir)
        .map_err(|e| format!("Failed resolving plugin dir: {e}"))?;
    let canon_target = std::fs::canonicalize(&candidate)
        .map_err(|_| format!("Declared plugin entrypoint '{rel}' does not exist on disk"))?;
    if !canon_target.starts_with(&canon_dir) {
        return Err(format!(
            "Plugin target '{rel}' escapes plugin directory boundary"
        ));
    }
    Ok(canon_target)
}

fn resolve_command(
    plugin_dir: &Path,
    manifest: &PluginManifest,
    required: bool,
) -> Result<Option<Vec<String>>, String> {
    if manifest.runtime == Some(RuntimeKind::Yaml) && !required {
        return Ok(None);
    }

    if !manifest.command.is_empty() {
        let mut resolved = Vec::with_capacity(manifest.command.len());
        let first = &manifest.command[0];
        if first.contains('/') || first.starts_with('.') {
            let safe_bin = ensure_safe_relative(plugin_dir, first)?;
            resolved.push(safe_bin.to_string_lossy().to_string());
        } else {
            resolved.push(first.clone());
        }
        for arg in &manifest.command[1..] {
            if !arg.starts_with('-')
                && (arg.ends_with(".js") || arg.ends_with(".mjs") || arg.contains('/'))
            {
                let safe_arg = ensure_safe_relative(plugin_dir, arg)?;
                resolved.push(safe_arg.to_string_lossy().to_string());
            } else {
                resolved.push(arg.clone());
            }
        }
        return Ok(Some(resolved));
    }

    let safe_entry = match ensure_safe_relative(plugin_dir, &manifest.entrypoint) {
        Ok(p) => p,
        Err(e) if !required => {
            if manifest.entrypoint.ends_with(".yaml") || manifest.entrypoint.ends_with(".yml") {
                return Ok(None);
            }
            return Err(e);
        }
        Err(e) => return Err(e),
    };

    if manifest.runtime == Some(RuntimeKind::Node) || manifest.entrypoint.ends_with(".js") {
        return Ok(Some(vec![
            "node".to_string(),
            safe_entry.to_string_lossy().to_string(),
        ]));
    }

    Ok(Some(vec![safe_entry.to_string_lossy().to_string()]))
}

fn parse_yaml_file_to_json(path: &Path) -> Result<Value, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    let yaml_val: serde_yaml_ng::Value = serde_yaml_ng::from_str(&raw)
        .map_err(|e| format!("Invalid YAML in '{}': {e}", path.display()))?;
    serde_json::to_value(yaml_val)
        .map_err(|e| format!("YAML->JSON conversion failed in '{}': {e}", path.display()))
}

fn load_controls_for_plugin(
    plugin_dir: &Path,
    manifest: &PluginManifest,
) -> Result<Vec<ControlDefinition>, String> {
    let framework = manifest
        .framework
        .as_deref()
        .ok_or_else(|| "Compliance plugin manifest missing framework".to_string())?;
    let mut yaml_paths = Vec::new();

    let controls_dir = plugin_dir.join("controls");
    if controls_dir.is_dir() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&controls_dir)
            .map_err(|e| format!("Failed reading controls dir: {e}"))?
            .filter_map(|res| res.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && matches!(p.extension().and_then(|s| s.to_str()), Some("yaml" | "yml"))
            })
            .collect();
        entries.sort();
        yaml_paths.extend(entries);
    }

    if yaml_paths.is_empty() {
        for candidate in ["controls.yaml", "controls.yml"] {
            let path = plugin_dir.join(candidate);
            if path.is_file() {
                yaml_paths.push(path);
            }
        }
    }

    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();
    for path in yaml_paths {
        let val = parse_yaml_file_to_json(&path)?;
        let controls_arr = val
            .get("controls")
            .and_then(|c| c.as_array())
            .ok_or_else(|| {
                format!(
                    "'{}' must contain top-level 'controls' array",
                    path.display()
                )
            })?;
        let parsed: ControlsFile = serde_json::from_value(val.clone())
            .map_err(|e| format!("Failed parsing controls file '{}': {e}", path.display()))?;
        if controls_arr.len() != parsed.controls.len() {
            return Err(format!("Control array mismatch in '{}'", path.display()));
        }
        for raw_control in controls_arr {
            let ctrl = validate_control(raw_control)?;
            if ctrl.framework != framework {
                return Err(format!(
                    "Control '{}' framework '{}' does not match plugin framework '{}'",
                    ctrl.control_id, ctrl.framework, framework
                ));
            }
            if !seen_ids.insert(ctrl.control_id.clone()) {
                return Err(format!(
                    "Duplicate control_id '{}' in compliance plugin '{}'",
                    ctrl.control_id, manifest.id
                ));
            }
            out.push(ctrl);
        }
    }
    Ok(out)
}

fn load_law_chunks_for_plugin(
    plugin_dir: &Path,
    framework: &str,
    controls: &[ControlDefinition],
) -> Vec<LawChunkSpec> {
    let mut chunks = Vec::new();
    let laws_dir = plugin_dir.join("laws");
    if laws_dir.is_dir()
        && let Ok(entries) = std::fs::read_dir(&laws_dir)
    {
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_file())
            .collect();
        paths.sort();

        for path in paths {
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            let source = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("law_text")
                .to_string();
            if !matches!(ext, "md" | "txt") {
                continue;
            }
            if let Ok(content) = std::fs::read_to_string(&path) {
                let mut current_clause = "General".to_string();
                let mut buffer = Vec::new();
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with('#') {
                        if !buffer.is_empty() {
                            let text = buffer.join("\n").trim().to_string();
                            if !text.is_empty() {
                                chunks.push(LawChunkSpec {
                                    framework: framework.to_string(),
                                    source: source.clone(),
                                    clause: current_clause.clone(),
                                    text,
                                });
                            }
                            buffer.clear();
                        }
                        current_clause = trimmed.trim_start_matches('#').trim().to_string();
                    } else if !trimmed.is_empty() {
                        buffer.push(trimmed.to_string());
                    } else if !buffer.is_empty() {
                        let text = buffer.join("\n").trim().to_string();
                        if !text.is_empty() {
                            chunks.push(LawChunkSpec {
                                framework: framework.to_string(),
                                source: source.clone(),
                                clause: current_clause.clone(),
                                text,
                            });
                        }
                        buffer.clear();
                    }
                }
                if !buffer.is_empty() {
                    let text = buffer.join("\n").trim().to_string();
                    if !text.is_empty() {
                        chunks.push(LawChunkSpec {
                            framework: framework.to_string(),
                            source: source.clone(),
                            clause: current_clause,
                            text,
                        });
                    }
                }
            }
        }
    }

    if chunks.is_empty() {
        for ctrl in controls {
            for cite in &ctrl.citations {
                let text = if cite.excerpt.trim().is_empty() {
                    format!("{}: {}", ctrl.title, ctrl.description)
                } else {
                    cite.excerpt.clone()
                };
                chunks.push(LawChunkSpec {
                    framework: framework.to_string(),
                    source: cite.source.clone(),
                    clause: cite.clause.clone(),
                    text,
                });
            }
        }
    }
    chunks
}

pub fn discover_plugins(plugins_dir: &Path) -> PluginRegistry {
    let mut registry = PluginRegistry::default();
    if !plugins_dir.is_dir() {
        return registry;
    }

    let mut dirs: Vec<PathBuf> = match std::fs::read_dir(plugins_dir) {
        Ok(rd) => rd
            .filter_map(|res| res.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect(),
        Err(e) => {
            registry.load_errors.insert(
                "_plugins_dir".to_string(),
                format!("Failed reading plugins dir: {e}"),
            );
            return registry;
        }
    };
    dirs.sort();

    for dir in dirs {
        let dir_name = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();
        if dir_name.starts_with('.') {
            continue;
        }

        let manifest_path = ["manifest.yaml", "manifest.yml"]
            .iter()
            .map(|name| dir.join(name))
            .find(|p| p.is_file());
        let Some(manifest_path) = manifest_path else {
            continue;
        };

        let result: Result<(), String> = (|| {
            let val = parse_yaml_file_to_json(&manifest_path)?;
            let manifest = validate_manifest(&val)?;
            let id = manifest.id.clone();

            match manifest.plugin_type {
                PluginType::Platform => {
                    let cmd = resolve_command(&dir, &manifest, true)?.ok_or_else(|| {
                        "Platform plugin must define an executable command".to_string()
                    })?;
                    if registry.platform_plugins.contains_key(&id) {
                        return Err(format!("Duplicate platform plugin id '{id}'"));
                    }
                    registry.platform_plugins.insert(
                        id,
                        LoadedPlatformPlugin {
                            manifest,
                            plugin_dir: dir.clone(),
                            command: cmd,
                        },
                    );
                }
                PluginType::Compliance => {
                    let controls = load_controls_for_plugin(&dir, &manifest)?;
                    let needs_subprocess = controls
                        .iter()
                        .any(|c| c.rule.engine == RuleEngine::Subprocess);
                    let cmd = resolve_command(&dir, &manifest, needs_subprocess)?;
                    let fw = manifest.framework.as_deref().unwrap_or("");
                    let law_chunks = load_law_chunks_for_plugin(&dir, fw, &controls);
                    if registry.compliance_plugins.contains_key(&id) {
                        return Err(format!("Duplicate compliance plugin id '{id}'"));
                    }
                    registry.compliance_plugins.insert(
                        id,
                        LoadedCompliancePlugin {
                            manifest,
                            plugin_dir: dir.clone(),
                            command: cmd,
                            controls,
                            law_chunks,
                        },
                    );
                }
            }
            Ok(())
        })();

        if let Err(err) = result {
            registry.load_errors.insert(dir_name, err);
        }
    }

    registry
}

pub fn reconcile_compliance_plugins(
    conn: &Connection,
    registry: &PluginRegistry,
) -> Result<SyncSummary, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<SyncSummary, String> {
        let summary = reconcile_compliance_plugins_inner(conn, registry)?;
        let mut stmt = conn
            .prepare("SELECT org_id, id FROM entities")
            .map_err(|e| e.to_string())?;
        let scopes: Vec<TenantScope> = stmt
            .query_map([], |r| {
                Ok(TenantScope {
                    org_id: r.get(0)?,
                    entity_id: r.get(1)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        for scope in scopes {
            record_posture_snapshot(conn, &scope, Utc::now())?;
        }
        Ok(summary)
    })();
    match result {
        Ok(summary) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(summary)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

fn reconcile_compliance_plugins_inner(
    conn: &Connection,
    registry: &PluginRegistry,
) -> Result<SyncSummary, String> {
    let now = now_iso();

    let disabled_plugins: HashSet<String> = {
        let mut stmt = conn
            .prepare("SELECT plugin_id FROM installed_plugins WHERE enabled = 0")
            .map_err(|e| format!("Failed checking disabled plugins: {e}"))?;
        let items: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| format!("Failed mapping disabled plugins: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Failed collecting disabled plugins: {e}"))?;
        items.into_iter().collect()
    };

    let mut active_controls: HashMap<(String, String, String), (&str, &ControlDefinition)> =
        HashMap::new();
    let mut active_frameworks: HashSet<String> = HashSet::new();
    let mut chunks_by_framework: BTreeMap<String, Vec<&LawChunkSpec>> = BTreeMap::new();

    for (plugin_id, plugin) in &registry.compliance_plugins {
        if disabled_plugins.contains(plugin_id) {
            continue;
        }
        if let Some(fw) = &plugin.manifest.framework {
            active_frameworks.insert(fw.clone());
        }
        for ctrl in &plugin.controls {
            active_controls.insert(
                (
                    ctrl.framework.clone(),
                    ctrl.framework_version.clone(),
                    ctrl.control_id.clone(),
                ),
                (plugin_id.as_str(), ctrl),
            );
        }
        for chunk in &plugin.law_chunks {
            chunks_by_framework
                .entry(chunk.framework.clone())
                .or_default()
                .push(chunk);
        }
    }

    let mut existing_stmt = conn
        .prepare("SELECT id, framework, framework_version, control_id FROM controls")
        .map_err(|e| format!("Failed querying existing controls: {e}"))?;
    let existing: Vec<(String, String, String, String)> = existing_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(|e| format!("Failed mapping existing controls: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting existing controls: {e}"))?;
    drop(existing_stmt);

    let mut pruned_controls = 0usize;
    for (id, fw, fw_ver, ctrl_id) in existing {
        if !active_controls.contains_key(&(fw, fw_ver, ctrl_id)) {
            conn.execute("DELETE FROM controls WHERE id = ?1", params![id])
                .map_err(|e| format!("Failed pruning removed control: {e}"))?;
            pruned_controls += 1;
        }
    }

    let mut synced_controls = 0usize;
    for ((_fw, _ver, _cid), (plugin_id, ctrl)) in &active_controls {
        let existing_id: Option<String> = conn
            .query_row(
                "SELECT id FROM controls WHERE framework = ?1 AND framework_version = ?2 AND control_id = ?3",
                params![&ctrl.framework, &ctrl.framework_version, &ctrl.control_id],
                |r| r.get(0),
            )
            .ok();
        let row_id = existing_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let requires_json =
            serde_json::to_string(&ctrl.requires).unwrap_or_else(|_| "[]".to_string());
        let rule_json = serde_json::to_string(&ctrl.rule).unwrap_or_else(|_| "{}".to_string());
        let manual_json = ctrl
            .manual_evidence
            .as_ref()
            .and_then(|m| serde_json::to_string(m).ok());
        let citations_json =
            serde_json::to_string(&ctrl.citations).unwrap_or_else(|_| "[]".to_string());

        conn.execute(
            "INSERT INTO controls (id, plugin_id, control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
             ON CONFLICT(framework, framework_version, control_id) DO UPDATE SET
               plugin_id = excluded.plugin_id,
               title = excluded.title,
               description = excluded.description,
               category = excluded.category,
               severity = excluded.severity,
               requires = excluded.requires,
               max_evidence_age_hours = excluded.max_evidence_age_hours,
               rule = excluded.rule,
               manual_evidence = excluded.manual_evidence,
               citations = excluded.citations,
               remediation = excluded.remediation,
               owner_role_hint = excluded.owner_role_hint,
               updated_at = excluded.updated_at",
            params![
                &row_id,
                plugin_id,
                &ctrl.control_id,
                &ctrl.framework,
                &ctrl.framework_version,
                &ctrl.title,
                &ctrl.description,
                &ctrl.category,
                ctrl.severity.as_str(),
                &requires_json,
                ctrl.max_evidence_age_hours as i64,
                &rule_json,
                &manual_json,
                &citations_json,
                &ctrl.remediation,
                &ctrl.owner_role_hint,
                &now,
                &now
            ],
        )
        .map_err(|e| format!("Failed upserting control '{}': {e}", ctrl.control_id))?;
        synced_controls += 1;
    }

    let mut chunk_stmt = conn
        .prepare("SELECT DISTINCT framework FROM framework_chunks")
        .map_err(|e| format!("Failed reading chunk frameworks: {e}"))?;
    let chunk_fws: Vec<String> = chunk_stmt
        .query_map([], |r| r.get(0))
        .map_err(|e| format!("Failed iterating chunk frameworks: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting chunk frameworks: {e}"))?;
    drop(chunk_stmt);

    let mut pruned_chunks = 0usize;
    for fw in chunk_fws {
        if !active_frameworks.contains(&fw) || chunks_by_framework.contains_key(&fw) {
            let deleted = conn
                .execute(
                    "DELETE FROM framework_chunks WHERE framework = ?1",
                    params![&fw],
                )
                .map_err(|e| format!("Failed clearing chunks for '{fw}': {e}"))?;
            if !active_frameworks.contains(&fw) {
                pruned_chunks += deleted;
            }
        }
    }

    for (fw, chunks) in chunks_by_framework {
        for chunk in chunks {
            let id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO framework_chunks (id, framework, source, clause, text, embedding_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)",
                params![&id, &fw, &chunk.source, &chunk.clause, &chunk.text, &now],
            )
            .map_err(|e| format!("Failed inserting framework chunk: {e}"))?;
        }
    }

    Ok(SyncSummary {
        synced_controls,
        pruned_controls,
        pruned_chunks,
        platform_plugins: registry.platform_plugins.len(),
        compliance_plugins: registry.compliance_plugins.len(),
        load_errors: registry.load_errors.clone(),
    })
}
