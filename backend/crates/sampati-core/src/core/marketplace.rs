use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::contracts::{PermissionDecl, PluginType, RuntimeKind};
use crate::core::audit::append_audit_event;
use crate::core::plugin_installer::{
    InstalledPluginRecord, PluginProvenance, install_plugin_archive_from_source,
};
use crate::core::plugin_loader::PluginRegistry;
use crate::db::Database;

const MAX_INDEX_BYTES: usize = 5 * 1024 * 1024;
const MAX_ARCHIVE_DOWNLOAD_BYTES: usize = 50 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplaceAuthor {
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub contact: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplaceVerification {
    pub status: String,
    #[serde(default)]
    pub reviewed_by: Option<String>,
    #[serde(default)]
    pub reviewed_at: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplaceVersionEntry {
    pub version: String,
    pub commit_sha: String,
    pub archive_url: String,
    pub artifact_sha256: String,
    pub manifest_sha256: String,
    pub sdk_version: String,
    #[serde(default)]
    pub runtime: Option<RuntimeKind>,
    #[serde(default)]
    pub release_notes: String,
    pub published_at: String,
    pub verification: MarketplaceVerification,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplaceListing {
    pub schema_version: String,
    pub plugin_id: String,
    pub name: String,
    pub description: String,
    pub plugin_type: PluginType,
    pub license: String,
    pub repository: String,
    #[serde(default)]
    pub homepage: Option<String>,
    pub author: MarketplaceAuthor,
    pub latest_verified_version: Option<String>,
    #[serde(default)]
    pub permissions: Vec<PermissionDecl>,
    #[serde(default)]
    pub provides_evidence_types: Vec<String>,
    #[serde(default)]
    pub requires_evidence_types: Vec<String>,
    #[serde(default)]
    pub framework: Option<String>,
    #[serde(default)]
    pub framework_version: Option<String>,
    pub versions: Vec<MarketplaceVersionEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplaceSecurityPolicy {
    #[serde(default)]
    pub requires_maintainer_review: bool,
    #[serde(default)]
    pub requires_commit_sha_pin: bool,
    #[serde(default)]
    pub requires_sha256_integrity: bool,
    #[serde(default)]
    pub update_policy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplaceRegistry {
    pub schema_version: String,
    #[serde(default)]
    pub generated_at: Option<String>,
    #[serde(default)]
    pub security_policy: Option<MarketplaceSecurityPolicy>,
    #[serde(default)]
    pub plugins: Vec<MarketplaceListing>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplaceFetchResponse {
    pub enabled: bool,
    pub index_url: String,
    pub generated_at: Option<String>,
    pub security_policy: Option<MarketplaceSecurityPolicy>,
    pub plugins: Vec<MarketplaceListing>,
    pub fetch_error: Option<String>,
}

fn is_hex_len(val: &str, expected_len: usize) -> bool {
    val.len() == expected_len && val.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_loopback_http(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1:")
        || lower.starts_with("http://127.0.0.1/")
        || lower.starts_with("http://localhost:")
        || lower.starts_with("http://localhost/")
}

fn validate_marketplace_url(
    url: &str,
    allow_local_file: bool,
    allow_dev_http: bool,
) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.starts_with("https://") {
        return Ok(());
    }
    if allow_dev_http && is_loopback_http(trimmed) {
        return Ok(());
    }
    if allow_local_file && trimmed.starts_with("file://") {
        return Ok(());
    }
    Err(format!(
        "Blocked insecure marketplace URL '{trimmed}' (HTTPS required)"
    ))
}

fn file_url_to_path(url: &str) -> Result<PathBuf, String> {
    let raw = url
        .strip_prefix("file://")
        .ok_or_else(|| "Expected file:// URL".to_string())?;
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err("file:// marketplace path must be absolute".to_string());
    }
    Ok(path)
}

async fn fetch_bounded_bytes(
    url: &str,
    max_bytes: usize,
    allow_local_file: bool,
    allow_dev_http: bool,
) -> Result<Vec<u8>, String> {
    validate_marketplace_url(url, allow_local_file, allow_dev_http)?;
    if url.trim().starts_with("file://") {
        let path = file_url_to_path(url.trim())?;
        let data = tokio::fs::read(&path).await.map_err(|e| {
            format!(
                "Failed reading local marketplace mirror '{}': {e}",
                path.display()
            )
        })?;
        if data.len() > max_bytes {
            return Err(format!(
                "Local marketplace file exceeds {max_bytes} bytes limit"
            ));
        }
        return Ok(data);
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("sampati-ce/0.1.0")
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))?;

    let resp = client
        .get(url.trim())
        .send()
        .await
        .map_err(|e| format!("Marketplace request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Marketplace server returned HTTP {} for '{}'",
            resp.status(),
            url.trim()
        ));
    }
    if let Some(len) = resp.content_length()
        && len as usize > max_bytes
    {
        return Err(format!(
            "Marketplace payload exceeds maximum size of {} MB",
            max_bytes / (1024 * 1024)
        ));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading marketplace response body: {e}"))?;
    if bytes.len() > max_bytes {
        return Err(format!(
            "Marketplace payload exceeds maximum size of {} MB",
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(bytes.to_vec())
}

fn filter_valid_pinned_listings(plugins: Vec<MarketplaceListing>) -> Vec<MarketplaceListing> {
    plugins
        .into_iter()
        .filter_map(|mut p| {
            p.versions.retain(|v| {
                matches!(
                    v.verification.status.as_str(),
                    "verified" | "pending" | "revoked"
                ) && is_hex_len(&v.commit_sha, 40)
                    && is_hex_len(&v.artifact_sha256, 64)
                    && is_hex_len(&v.manifest_sha256, 64)
            });
            if p.versions.is_empty() { None } else { Some(p) }
        })
        .collect()
}

pub async fn fetch_marketplace_index(
    enabled: bool,
    index_url: &str,
    env: &str,
) -> MarketplaceFetchResponse {
    if !enabled {
        return MarketplaceFetchResponse {
            enabled: false,
            index_url: index_url.to_string(),
            generated_at: None,
            security_policy: None,
            plugins: Vec::new(),
            fetch_error: None,
        };
    }

    let allow_dev_http = env == "development" || env == "test";
    let allow_local_file = index_url.trim().starts_with("file://");

    match fetch_bounded_bytes(index_url, MAX_INDEX_BYTES, allow_local_file, allow_dev_http).await {
        Ok(raw) => match serde_json::from_slice::<MarketplaceRegistry>(&raw) {
            Ok(reg) => {
                if reg.schema_version != "1.0.0" {
                    return MarketplaceFetchResponse {
                        enabled: true,
                        index_url: index_url.to_string(),
                        generated_at: None,
                        security_policy: None,
                        plugins: Vec::new(),
                        fetch_error: Some(format!(
                            "Unsupported marketplace index schema_version '{}'",
                            reg.schema_version
                        )),
                    };
                }
                MarketplaceFetchResponse {
                    enabled: true,
                    index_url: index_url.to_string(),
                    generated_at: reg.generated_at,
                    security_policy: reg.security_policy,
                    plugins: filter_valid_pinned_listings(reg.plugins),
                    fetch_error: None,
                }
            }
            Err(e) => MarketplaceFetchResponse {
                enabled: true,
                index_url: index_url.to_string(),
                generated_at: None,
                security_policy: None,
                plugins: Vec::new(),
                fetch_error: Some(format!("Invalid marketplace registry JSON: {e}")),
            },
        },
        Err(err) => MarketplaceFetchResponse {
            enabled: true,
            index_url: index_url.to_string(),
            generated_at: None,
            security_policy: None,
            plugins: Vec::new(),
            fetch_error: Some(err),
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn install_from_marketplace(
    plugins_dir: &Path,
    db: &Database,
    enabled: bool,
    index_url: &str,
    env: &str,
    plugin_id: &str,
    requested_version: Option<&str>,
    allow_unverified: bool,
    actor: &str,
    org_id: &str,
    entity_id: &str,
) -> Result<(PluginRegistry, InstalledPluginRecord), String> {
    if !enabled {
        return Err(
            "Marketplace integration is disabled (SAMPATI_MARKETPLACE_ENABLED=false)".to_string(),
        );
    }
    let allow_dev_http = env == "development" || env == "test";
    let index_is_file = index_url.trim().starts_with("file://");
    let raw_index =
        fetch_bounded_bytes(index_url, MAX_INDEX_BYTES, index_is_file, allow_dev_http).await?;
    let reg: MarketplaceRegistry = serde_json::from_slice(&raw_index)
        .map_err(|e| format!("Invalid marketplace registry JSON: {e}"))?;
    if reg.schema_version != "1.0.0" {
        return Err(format!(
            "Unsupported marketplace index schema_version '{}'",
            reg.schema_version
        ));
    }

    let listing = reg
        .plugins
        .iter()
        .find(|p| p.plugin_id == plugin_id)
        .ok_or_else(|| format!("Plugin '{plugin_id}' not found in Marketplace index"))?;

    let target_ver = requested_version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(listing.latest_verified_version.as_deref())
        .or_else(|| {
            listing
                .versions
                .iter()
                .find(|v| v.verification.status != "revoked")
                .map(|v| v.version.as_str())
        })
        .ok_or_else(|| format!("Plugin '{plugin_id}' has no installable release version"))?;

    let version_entry = listing
        .versions
        .iter()
        .find(|v| v.version == target_ver)
        .ok_or_else(|| {
            format!("Version '{target_ver}' for '{plugin_id}' is not published in Marketplace")
        })?;

    match version_entry.verification.status.as_str() {
        "verified" => {}
        "pending" => {
            if !allow_unverified {
                return Err(format!(
                    "Plugin '{plugin_id}@{target_ver}' is UNVERIFIED (pending maintainer review). Acknowledge risk explicitly (`allow_unverified: true`) before installing."
                ));
            }
        }
        status => {
            return Err(format!(
                "Refusing to install '{plugin_id}@{target_ver}': status is '{status}' (revoked/blocked)"
            ));
        }
    }
    if !is_hex_len(&version_entry.commit_sha, 40) {
        return Err(format!(
            "Refusing to install '{plugin_id}@{target_ver}': commit_sha must be an immutable 40-char Git SHA"
        ));
    }
    if !is_hex_len(&version_entry.artifact_sha256, 64)
        || !is_hex_len(&version_entry.manifest_sha256, 64)
    {
        return Err(format!(
            "Refusing to install '{plugin_id}@{target_ver}': invalid SHA-256 verification digest"
        ));
    }

    // Security boundary: remote HTTPS registries may NEVER instruct the core to read local file:// paths.
    let archive_bytes = fetch_bounded_bytes(
        &version_entry.archive_url,
        MAX_ARCHIVE_DOWNLOAD_BYTES,
        index_is_file,
        allow_dev_http,
    )
    .await?;

    let actual_artifact_sha256 = hex::encode(Sha256::digest(&archive_bytes));
    if !actual_artifact_sha256.eq_ignore_ascii_case(&version_entry.artifact_sha256) {
        let conn = db.lock();
        let _ = append_audit_event(
            &conn,
            org_id,
            Some(entity_id),
            actor,
            "plugin.marketplace.checksum_mismatch",
            plugin_id,
            serde_json::json!({
                "version": version_entry.version,
                "commit_sha": version_entry.commit_sha,
                "expected_artifact_sha256": version_entry.artifact_sha256,
                "actual_artifact_sha256": actual_artifact_sha256,
            }),
        );
        return Err(format!(
            "Marketplace SHA-256 verification failed for '{}@{}' (expected {}, got {}) — possible post-commit tampering; installation aborted.",
            plugin_id, version_entry.version, version_entry.artifact_sha256, actual_artifact_sha256
        ));
    }

    let filename = version_entry
        .archive_url
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("plugin.tar.gz");

    let is_verified = version_entry.verification.status == "verified";
    let provenance = PluginProvenance {
        repository_url: Some(listing.repository.clone()),
        commit_sha: Some(version_entry.commit_sha.clone()),
        artifact_sha256: Some(version_entry.artifact_sha256.clone()),
        manifest_sha256: Some(version_entry.manifest_sha256.clone()),
        verified_by: if is_verified {
            version_entry.verification.reviewed_by.clone()
        } else {
            None
        },
        verified_at: if is_verified {
            version_entry.verification.reviewed_at.clone()
        } else {
            None
        },
    };
    let source_label = if is_verified {
        "marketplace"
    } else {
        "marketplace_unverified"
    };

    let conn = db.lock();
    install_plugin_archive_from_source(
        plugins_dir,
        &conn,
        filename,
        &archive_bytes,
        actor,
        Some(org_id),
        Some(entity_id),
        source_label,
        &provenance,
        Some(&listing.plugin_id),
        Some(&version_entry.version),
        Some(&version_entry.manifest_sha256),
    )
}
