use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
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
        .user_agent("sampati-ce/0.1.2")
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

/// Reviewer strings that name a team or role, not a person. A verified badge
/// must name who reviewed the exact version, so these never count as a review.
const GENERIC_REVIEWERS: &[&str] = &[
    "maintainer",
    "maintainers",
    "maintainer-team",
    "maintainer team",
    "sampati maintainers",
    "vayux",
    "vayux systems",
    "vayux systems llp",
    "admin",
    "system",
];

pub fn is_named_reviewer(reviewer: &str) -> bool {
    let trimmed = reviewer.trim();
    !trimmed.is_empty()
        && !trimmed.to_ascii_lowercase().contains("maintainer")
        && !GENERIC_REVIEWERS
            .iter()
            .any(|g| trimmed.eq_ignore_ascii_case(g))
}

/// A release is verified only when the registry entry for that exact version
/// says so *and* names a reviewer and a valid review date, and the listing's
/// `latest_verified_version` points at this version. The status word alone
/// is never enough.
fn has_complete_review(version: &MarketplaceVersionEntry) -> bool {
    version.verification.status == "verified"
        && version
            .verification
            .reviewed_by
            .as_deref()
            .is_some_and(is_named_reviewer)
        && version
            .verification
            .reviewed_at
            .as_deref()
            .is_some_and(|at| chrono::DateTime::parse_from_rfc3339(at.trim()).is_ok())
}

pub fn is_verified_release(
    listing: &MarketplaceListing,
    version: &MarketplaceVersionEntry,
) -> bool {
    has_complete_review(version)
        && listing.latest_verified_version.as_deref() == Some(version.version.as_str())
}

/// Persist the registry's revoked versions so already-installed copies stop
/// collecting, not just stop installing. Called after every successful
/// registry fetch; a failed fetch leaves the last known revocations in place
/// (fail closed). Versions no longer revoked in a fresh registry are cleared.
pub fn sync_revoked_versions(
    conn: &Connection,
    listings: &[MarketplaceListing],
) -> Result<Vec<(String, String)>, String> {
    let mut revoked: Vec<(String, String, Option<String>)> = Vec::new();
    for listing in listings {
        for version in &listing.versions {
            if version.verification.status == "revoked" {
                revoked.push((
                    listing.plugin_id.clone(),
                    version.version.clone(),
                    version.verification.notes.clone(),
                ));
            }
        }
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed starting revocation sync: {e}"))?;
    let result = (|| -> Result<(), String> {
        conn.execute("DELETE FROM revoked_plugin_versions", [])
            .map_err(|e| format!("Failed clearing revoked plugin versions: {e}"))?;
        for (plugin_id, version, notes) in &revoked {
            conn.execute(
                "INSERT INTO revoked_plugin_versions (plugin_id, version, notes, synced_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![plugin_id, version, notes, crate::db::now_iso()],
            )
            .map_err(|e| format!("Failed recording revoked plugin version: {e}"))?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed committing revocation sync: {e}"))?,
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(err);
        }
    }
    Ok(revoked
        .into_iter()
        .map(|(plugin_id, version, _)| (plugin_id, version))
        .collect())
}

/// True when this exact installed plugin version is revoked in the last
/// synced registry. Checked before every collection and health check, so a
/// revoked version stops running even if it was installed before revocation.
pub fn is_version_revoked(
    conn: &Connection,
    plugin_id: &str,
    version: &str,
) -> Result<bool, String> {
    let found: Option<String> = conn
        .query_row(
            "SELECT version FROM revoked_plugin_versions WHERE plugin_id = ?1 AND version = ?2",
            params![plugin_id, version],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("Failed checking revoked plugin versions: {e}"))?;
    Ok(found.is_some())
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
            // A "verified" status without a named reviewer, a valid date and
            // a matching latest_verified_version is not a review: present it
            // as pending so no badge or silent install is based on it.
            for v in &mut p.versions {
                if v.verification.status == "verified"
                    && !(has_complete_review(v)
                        && p.latest_verified_version.as_deref() == Some(v.version.as_str()))
                {
                    v.verification.status = "pending".to_string();
                }
            }
            if let Some(latest) = &p.latest_verified_version
                && !p
                    .versions
                    .iter()
                    .any(|v| &v.version == latest && v.verification.status == "verified")
            {
                p.latest_verified_version = None;
            }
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

    {
        let conn = db.lock();
        sync_revoked_versions(&conn, &reg.plugins)?;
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

    let verified = is_verified_release(listing, version_entry);
    match version_entry.verification.status.as_str() {
        "verified" if verified => {}
        // Status word alone is not a review: an incomplete "verified" entry
        // is treated exactly like a pending one.
        "verified" | "pending" => {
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

    let is_verified = verified;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(
        status: &str,
        reviewed_by: Option<&str>,
        reviewed_at: Option<&str>,
        latest: Option<&str>,
    ) -> MarketplaceListing {
        MarketplaceListing {
            schema_version: "1.0.0".to_string(),
            plugin_id: "vendor.sample".to_string(),
            name: "Sample".to_string(),
            description: "Sample".to_string(),
            plugin_type: crate::contracts::PluginType::Platform,
            license: "MIT".to_string(),
            repository: "https://github.com/org/repo".to_string(),
            homepage: None,
            author: MarketplaceAuthor {
                name: "Vendor".to_string(),
                url: None,
                contact: None,
            },
            latest_verified_version: latest.map(str::to_string),
            permissions: Vec::new(),
            provides_evidence_types: Vec::new(),
            requires_evidence_types: Vec::new(),
            framework: None,
            framework_version: None,
            versions: vec![MarketplaceVersionEntry {
                version: "0.1.0".to_string(),
                commit_sha: "a".repeat(40),
                archive_url: "https://example.com/plugin.tgz".to_string(),
                artifact_sha256: "b".repeat(64),
                manifest_sha256: "c".repeat(64),
                sdk_version: ">=0.1.0,<0.2.0".to_string(),
                runtime: None,
                release_notes: String::new(),
                published_at: "2026-12-28T12:00:00Z".to_string(),
                verification: MarketplaceVerification {
                    status: status.to_string(),
                    reviewed_by: reviewed_by.map(str::to_string),
                    reviewed_at: reviewed_at.map(str::to_string),
                    notes: None,
                },
            }],
        }
    }

    #[test]
    fn verified_requires_named_reviewer_date_and_version_match() {
        let ok = listing(
            "verified",
            Some("PragneshKumar S. Singh"),
            Some("2026-12-31T00:00:00Z"),
            Some("0.1.0"),
        );
        assert!(is_verified_release(&ok, &ok.versions[0]));

        for bad in [
            listing(
                "verified",
                None,
                Some("2026-12-31T00:00:00Z"),
                Some("0.1.0"),
            ),
            listing(
                "verified",
                Some("maintainer-team"),
                Some("2026-12-31T00:00:00Z"),
                Some("0.1.0"),
            ),
            listing(
                "verified",
                Some("VayuX Systems LLP"),
                Some("2026-12-31T00:00:00Z"),
                Some("0.1.0"),
            ),
            listing(
                "verified",
                Some("PragneshKumar S. Singh"),
                None,
                Some("0.1.0"),
            ),
            listing(
                "verified",
                Some("PragneshKumar S. Singh"),
                Some("not-a-date"),
                Some("0.1.0"),
            ),
            listing(
                "verified",
                Some("PragneshKumar S. Singh"),
                Some("2026-12-31T00:00:00Z"),
                Some("0.2.0"),
            ),
            listing(
                "verified",
                Some("PragneshKumar S. Singh"),
                Some("2026-12-31T00:00:00Z"),
                None,
            ),
            listing(
                "pending",
                Some("PragneshKumar S. Singh"),
                Some("2026-12-31T00:00:00Z"),
                Some("0.1.0"),
            ),
            listing(
                "revoked",
                Some("PragneshKumar S. Singh"),
                Some("2026-12-31T00:00:00Z"),
                Some("0.1.0"),
            ),
        ] {
            assert!(!is_verified_release(&bad, &bad.versions[0]), "{bad:?}");
        }
    }

    #[test]
    fn incomplete_verified_is_presented_as_pending() {
        let filtered = filter_valid_pinned_listings(vec![listing(
            "verified",
            Some("maintainer-team"),
            None,
            Some("0.1.0"),
        )]);
        assert_eq!(filtered[0].versions[0].verification.status, "pending");
        assert_eq!(filtered[0].latest_verified_version, None);
    }

    #[test]
    fn revoked_versions_are_synced_and_checked() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE revoked_plugin_versions (
                plugin_id TEXT NOT NULL, version TEXT NOT NULL, notes TEXT,
                synced_at TEXT NOT NULL, PRIMARY KEY (plugin_id, version));",
        )
        .unwrap();
        let revoked = listing("revoked", None, None, None);
        let synced = sync_revoked_versions(&conn, std::slice::from_ref(&revoked)).unwrap();
        assert_eq!(
            synced,
            vec![("vendor.sample".to_string(), "0.1.0".to_string())]
        );
        assert!(is_version_revoked(&conn, "vendor.sample", "0.1.0").unwrap());
        assert!(!is_version_revoked(&conn, "vendor.sample", "0.2.0").unwrap());
        assert!(!is_version_revoked(&conn, "other.plugin", "0.1.0").unwrap());

        // A later registry that no longer revokes the version clears it.
        let restored = listing("pending", None, None, None);
        sync_revoked_versions(&conn, &[restored]).unwrap();
        assert!(!is_version_revoked(&conn, "vendor.sample", "0.1.0").unwrap());
    }
}
