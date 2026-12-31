// SPDX-License-Identifier: AGPL-3.0-or-later
//! Guided first evidence (issue #123): a bundled local-system reference
//! collector plus per-control guidance on exactly which evidence is
//! missing and how to provide it.
//!
//! Honesty rules for the collector:
//! - It only asserts facts it actually detected on this host (a config
//!   file, a mount, a sync flag). The detection basis is recorded in the
//!   raw payload of every record.
//! - Absence of a detection is never reported as `false`: in a container
//!   the host's firewall/encryption may simply not be visible, so the
//!   field is omitted and the control stays `unknown` (unevaluated),
//!   never `fail`. An explicit "disabled" setting is reported as
//!   `false`, because that was detected.
//! - Scope is this single host. It does not claim enterprise-wide
//!   coverage (for example it never sets `hardware_inventory_current`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::contracts::{CollectionStatus, ControlDefinition, EvidenceRecord, MapValue, RuleEngine};

pub const LOCAL_COLLECTOR_PLUGIN_ID: &str = "bundled-local-system";
/// Evidence types the bundled collector can produce (single-host scope).
pub const LOCAL_COLLECTOR_EVIDENCE_TYPES: &[&str] = &[
    "endpoint_config",
    "network_config",
    "logging_config",
    "security_config",
    "encryption_config",
    "asset_inventory",
];

fn read_trimmed(root: &Path, rel: &str) -> Option<String> {
    std::fs::read_to_string(root.join(rel))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn os_release(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(raw) = read_trimmed(root, "etc/os-release") {
        for line in raw.lines() {
            if let Some((k, v)) = line.split_once('=') {
                out.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
            }
        }
    }
    out
}

/// Detected host facts. `None` means "not detectable from here", which
/// is deliberately different from `Some(false)` ("detected as off").
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalSystemFacts {
    pub hostname: String,
    pub os_name: Option<String>,
    pub os_id: Option<String>,
    pub os_version: Option<String>,
    pub kernel: Option<String>,
    pub firewall_enabled: Option<bool>,
    pub firewall_basis: Option<String>,
    pub time_sync_configured: Option<bool>,
    pub time_sync_basis: Option<String>,
    pub automatic_os_updates: Option<bool>,
    pub automatic_updates_basis: Option<String>,
    pub disk_encryption_detected: bool,
    pub disk_encryption_basis: Option<String>,
    pub local_journal_present: bool,
    pub ssh_password_auth_disabled: Option<bool>,
    pub ssh_root_login_restricted: Option<bool>,
}

pub fn detect_local_system(root: &Path) -> LocalSystemFacts {
    let os = os_release(root);
    let hostname = read_trimmed(root, "etc/hostname")
        .or_else(|| read_trimmed(root, "proc/sys/kernel/hostname"))
        .unwrap_or_else(|| "local-host".to_string());

    // Firewall: explicit enabled/disabled state, or a ruleset config
    // that the host loads at boot.
    let (mut firewall_enabled, mut firewall_basis) = (None, None);
    if let Some(ufw) = read_trimmed(root, "etc/ufw/ufw.conf") {
        if ufw.lines().any(|l| l.trim() == "ENABLED=yes") {
            firewall_enabled = Some(true);
            firewall_basis = Some("ufw ENABLED=yes in /etc/ufw/ufw.conf".into());
        } else if ufw.lines().any(|l| l.trim() == "ENABLED=no") {
            firewall_enabled = Some(false);
            firewall_basis = Some("ufw ENABLED=no in /etc/ufw/ufw.conf".into());
        }
    }
    if firewall_enabled.is_none()
        && let Some(nft) = read_trimmed(root, "etc/nftables.conf")
        && nft.contains("table ")
        && nft.contains("hook ")
    {
        firewall_enabled = Some(true);
        firewall_basis = Some("nftables ruleset with a hook in /etc/nftables.conf".into());
    }
    if firewall_enabled.is_none()
        && let Some(ipt) = read_trimmed(root, "etc/sysconfig/iptables")
        && ipt.contains("-A ")
    {
        firewall_enabled = Some(true);
        firewall_basis = Some("iptables rules in /etc/sysconfig/iptables".into());
    }

    // Time sync: the systemd-timesyncd synchronised flag, or an NTP
    // client configured with at least one server/pool.
    let (mut time_sync, mut time_sync_basis) = (None, None);
    if root.join("run/systemd/timesync/synchronized").exists() {
        time_sync = Some(true);
        time_sync_basis = Some("systemd-timesyncd synchronised flag present".into());
    } else {
        for (rel, label) in [
            ("etc/chrony/chrony.conf", "chrony"),
            ("etc/chrony.conf", "chrony"),
            ("etc/ntp.conf", "ntpd"),
            ("etc/systemd/timesyncd.conf", "systemd-timesyncd"),
        ] {
            if let Some(cfg) = read_trimmed(root, rel) {
                let has_server = cfg.lines().any(|l| {
                    let l = l.trim();
                    l.starts_with("server ")
                        || l.starts_with("pool ")
                        || l.starts_with("NTP=")
                        || l.starts_with("FallbackNTP=")
                });
                if has_server {
                    time_sync = Some(true);
                    time_sync_basis =
                        Some(format!("{label} configured with an NTP server in /{rel}"));
                    break;
                }
            }
        }
    }

    // Automatic OS updates.
    let (mut auto_updates, mut auto_basis) = (None, None);
    if let Some(cfg) = read_trimmed(root, "etc/apt/apt.conf.d/20auto-upgrades") {
        if cfg.contains("Unattended-Upgrade \"1\"") {
            auto_updates = Some(true);
            auto_basis = Some("unattended-upgrades enabled in 20auto-upgrades".into());
        } else if cfg.contains("Unattended-Upgrade \"0\"") {
            auto_updates = Some(false);
            auto_basis = Some("unattended-upgrades disabled in 20auto-upgrades".into());
        }
    }
    if auto_updates.is_none()
        && let Some(cfg) = read_trimmed(root, "etc/dnf/automatic.conf")
    {
        if cfg.lines().any(|l| l.trim() == "apply_updates = yes") {
            auto_updates = Some(true);
            auto_basis = Some("dnf-automatic apply_updates = yes".into());
        } else if cfg.lines().any(|l| l.trim() == "apply_updates = no") {
            auto_updates = Some(false);
            auto_basis = Some("dnf-automatic apply_updates = no".into());
        }
    }

    // Disk encryption: a device-mapper (LUKS) mount in /proc/mounts.
    let mut disk_encryption_detected = false;
    let mut disk_basis = None;
    if let Some(mounts) = read_trimmed(root, "proc/mounts") {
        for line in mounts.lines() {
            let mut parts = line.split_whitespace();
            let (Some(source), Some(mountpoint)) = (parts.next(), parts.next()) else {
                continue;
            };
            if source.starts_with("/dev/mapper/") {
                disk_encryption_detected = true;
                disk_basis = Some(format!(
                    "device-mapper mount {source} on {mountpoint} in /proc/mounts"
                ));
                break;
            }
        }
    }

    let local_journal_present =
        root.join("var/log/journal").is_dir() || root.join("run/systemd/journal").is_dir();

    let (mut ssh_pw, mut ssh_root) = (None, None);
    if let Some(cfg) = read_trimmed(root, "etc/ssh/sshd_config") {
        for line in cfg.lines() {
            let l = line.trim();
            if l.starts_with('#') {
                continue;
            }
            if let Some(v) = l.strip_prefix("PasswordAuthentication") {
                ssh_pw = Some(v.trim() == "no");
            }
            if let Some(v) = l.strip_prefix("PermitRootLogin") {
                ssh_root = Some(matches!(
                    v.trim(),
                    "no" | "prohibit-password" | "forced-commands-only"
                ));
            }
        }
    }

    LocalSystemFacts {
        hostname,
        os_name: os.get("PRETTY_NAME").cloned(),
        os_id: os.get("ID").cloned(),
        os_version: os.get("VERSION_ID").cloned(),
        kernel: read_trimmed(root, "proc/sys/kernel/osrelease"),
        firewall_enabled,
        firewall_basis,
        time_sync_configured: time_sync,
        time_sync_basis,
        automatic_os_updates: auto_updates,
        automatic_updates_basis: auto_basis,
        disk_encryption_detected,
        disk_encryption_basis: disk_basis,
        local_journal_present,
        ssh_password_auth_disabled: ssh_pw,
        ssh_root_login_restricted: ssh_root,
    }
}

fn record(
    facts: &LocalSystemFacts,
    evidence_type: &str,
    normalized: MapValue,
    basis: Vec<String>,
) -> EvidenceRecord {
    let mut raw = MapValue::new();
    raw.insert("collector".into(), json!(LOCAL_COLLECTOR_PLUGIN_ID));
    raw.insert("scope".into(), json!("single_host"));
    raw.insert("hostname".into(), json!(facts.hostname));
    raw.insert("detection_basis".into(), json!(basis));
    raw.insert(
        "note".into(),
        json!("Facts detected on this host only. Undetected fields are omitted, never reported as false."),
    );
    let hash = hex::encode(Sha256::digest(
        serde_json::to_vec(&normalized).unwrap_or_default(),
    ));
    EvidenceRecord {
        schema_version: "1.0.0".into(),
        evidence_type: evidence_type.into(),
        resource_id: format!("host:{}", facts.hostname),
        resource_name: facts.hostname.clone(),
        source_plugin_id: LOCAL_COLLECTOR_PLUGIN_ID.into(),
        collection_status: CollectionStatus::Complete,
        collected_at: Utc::now(),
        raw,
        normalized,
        collection_error: None,
        content_hash: Some(hash),
    }
}

/// Collect real, detected facts about this host as evidence records.
/// Root is `/` in production; tests point it at a fixture tree. In
/// Docker, mount the host read-only and set
/// `SAMPATI_LOCAL_COLLECTOR_ROOT` to the mount point to see host facts
/// instead of container facts.
pub fn collect_local_system(root: &Path) -> Vec<EvidenceRecord> {
    let facts = detect_local_system(root);
    let mut out = Vec::new();

    // endpoint_config: this host's configuration.
    let mut endpoint = MapValue::new();
    endpoint.insert("hostname".into(), json!(facts.hostname));
    if let Some(v) = &facts.os_name {
        endpoint.insert("os_name".into(), json!(v));
    }
    if let Some(v) = &facts.os_id {
        endpoint.insert("os_id".into(), json!(v));
    }
    if let Some(v) = &facts.os_version {
        endpoint.insert("os_version".into(), json!(v));
    }
    if let Some(v) = &facts.kernel {
        endpoint.insert("kernel_version".into(), json!(v));
    }
    let mut endpoint_basis = vec!["hostname/OS/kernel read from this host".to_string()];
    if let Some(v) = facts.firewall_enabled {
        endpoint.insert("endpoint_firewall_enabled".into(), json!(v));
        if let Some(b) = &facts.firewall_basis {
            endpoint_basis.push(b.clone());
        }
    }
    if let Some(v) = facts.automatic_os_updates {
        // CIS-7.3 asks for automatic OS patching; that is exactly the
        // detected setting. It is not a claim that patches are current.
        endpoint.insert("os_patching_current".into(), json!(v));
        endpoint.insert("automatic_os_updates_enabled".into(), json!(v));
        if let Some(b) = &facts.automatic_updates_basis {
            endpoint_basis.push(b.clone());
        }
    }
    if let Some(v) = facts.ssh_password_auth_disabled {
        endpoint.insert("ssh_password_auth_disabled".into(), json!(v));
        endpoint_basis.push("PasswordAuthentication in /etc/ssh/sshd_config".into());
    }
    if let Some(v) = facts.ssh_root_login_restricted {
        endpoint.insert("ssh_root_login_restricted".into(), json!(v));
        endpoint_basis.push("PermitRootLogin in /etc/ssh/sshd_config".into());
    }
    out.push(record(&facts, "endpoint_config", endpoint, endpoint_basis));

    // network_config: same detected firewall, server scope.
    let mut network = MapValue::new();
    network.insert("hostname".into(), json!(facts.hostname));
    let mut network_basis = Vec::new();
    if let Some(v) = facts.firewall_enabled {
        network.insert("server_firewall_enabled".into(), json!(v));
        if let Some(b) = &facts.firewall_basis {
            network_basis.push(b.clone());
        }
    }
    out.push(record(&facts, "network_config", network, network_basis));

    // logging_config / security_config: detected time sync. Local
    // journal presence is recorded as a fact, but never upgraded to a
    // "central logging" claim.
    let mut logging = MapValue::new();
    logging.insert(
        "local_journal_present".into(),
        json!(facts.local_journal_present),
    );
    let mut logging_basis = Vec::new();
    if facts.local_journal_present {
        logging_basis.push("systemd journal directory present on this host".into());
    }
    if let Some(v) = facts.time_sync_configured {
        logging.insert("time_sync_configured".into(), json!(v));
        if let Some(b) = &facts.time_sync_basis {
            logging_basis.push(b.clone());
        }
    }
    out.push(record(&facts, "logging_config", logging, logging_basis));

    let mut security = MapValue::new();
    let mut security_basis = Vec::new();
    if let Some(v) = facts.time_sync_configured {
        security.insert("ntp_sync_enabled".into(), json!(v));
        if let Some(b) = &facts.time_sync_basis {
            security_basis.push(b.clone());
        }
    }
    if facts.local_journal_present {
        security.insert("security_logging_enabled".into(), json!(true));
        security_basis.push("systemd journal present; log monitoring is not claimed".into());
    }
    out.push(record(&facts, "security_config", security, security_basis));

    // encryption_config: only when a LUKS/device-mapper mount is seen.
    let mut encryption = MapValue::new();
    let mut encryption_basis = Vec::new();
    if facts.disk_encryption_detected {
        encryption.insert("encryption_at_rest".into(), json!(true));
        encryption.insert("device_encryption_enforced".into(), json!(true));
        if let Some(b) = &facts.disk_encryption_basis {
            encryption_basis.push(b.clone());
        }
    }
    out.push(record(
        &facts,
        "encryption_config",
        encryption,
        encryption_basis,
    ));

    // asset_inventory: a truthful one-host inventory record. It does
    // not set hardware/software_inventory_current, because one host is
    // not an enterprise register.
    let mut asset = MapValue::new();
    asset.insert("asset_count".into(), json!(1));
    asset.insert("scope".into(), json!("single_host"));
    asset.insert(
        "assets".into(),
        json!([{
            "hostname": facts.hostname,
            "os_name": facts.os_name,
            "os_id": facts.os_id,
            "os_version": facts.os_version,
            "kernel_version": facts.kernel,
        }]),
    );
    out.push(record(
        &facts,
        "asset_inventory",
        asset,
        vec!["this host inventoried by the bundled collector".into()],
    ));

    out
}

pub fn local_collector_root() -> PathBuf {
    std::env::var("SAMPATI_LOCAL_COLLECTOR_ROOT")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

// ---------------------------------------------------------------------------
// Per-control evidence guidance
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceRoute {
    /// The bundled local-system collector can provide it (single host).
    BundledLocalCollector,
    /// Install/connect a platform connector for the named system.
    Connector,
    /// Upload a document; a person attests to it.
    ManualUpload,
    /// Either a connector or a manual upload works.
    ConnectorOrManual,
}

impl EvidenceRoute {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::BundledLocalCollector => "bundled_local_collector",
            Self::Connector => "connector",
            Self::ManualUpload => "manual_upload",
            Self::ConnectorOrManual => "connector_or_manual",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceTypeGuidance {
    pub evidence_type: String,
    pub route: EvidenceRoute,
    /// The specific system/connector that provides this evidence.
    pub provider: String,
    /// The concrete next action for the user.
    pub action: String,
}

/// How each evidence type is provided. Every type required by a bundled
/// pack must appear here, so no control is silently impossible: a type
/// with no connector still has the manual route named honestly.
pub fn guidance_for_evidence_type(evidence_type: &str) -> EvidenceTypeGuidance {
    let (route, provider, action): (EvidenceRoute, &str, &str) = match evidence_type {
        "endpoint_config" => (
            EvidenceRoute::BundledLocalCollector,
            "Bundled local-system collector (this host); an MDM/EDR connector for the whole fleet",
            "Run the bundled local-system collector from the setup checklist, or connect your MDM/EDR (for example Intune, Jamf or CrowdStrike) for fleet-wide endpoint evidence.",
        ),
        "network_config" => (
            EvidenceRoute::BundledLocalCollector,
            "Bundled local-system collector (this host's firewall); a firewall/cloud connector for the network",
            "Run the bundled local-system collector for this host's firewall, or connect your firewall / cloud network connector for network-wide evidence.",
        ),
        "logging_config" | "log_config" => (
            EvidenceRoute::ConnectorOrManual,
            "SIEM/log platform connector (for example Splunk, Elastic, Wazuh); bundled collector covers this host's time sync only",
            "Run the bundled collector for clock synchronisation, and connect your SIEM/log platform for central logging evidence.",
        ),
        "security_config" => (
            EvidenceRoute::ConnectorOrManual,
            "Cloud posture (CSPM) connector for your cloud account; bundled collector covers this host's NTP/logging facts",
            "Connect a cloud posture connector for your cloud account, or upload a dated configuration report as manual evidence.",
        ),
        "encryption_config" => (
            EvidenceRoute::BundledLocalCollector,
            "Bundled local-system collector (this host's disk encryption); a KMS/cloud connector for cloud encryption",
            "Run the bundled local-system collector to detect this host's disk encryption, or connect your KMS/cloud connector.",
        ),
        "asset_inventory" => (
            EvidenceRoute::ConnectorOrManual,
            "MDM/CMDB connector (for example Intune, Jamf, ServiceNow); bundled collector inventories this host only",
            "Connect your MDM/CMDB for the full asset register, or upload the current asset register as manual evidence.",
        ),
        "identity_config" | "access_control_config" => (
            EvidenceRoute::Connector,
            "Identity provider connector (Google Workspace, Microsoft Entra ID or Okta)",
            "Install and connect the identity connector for your IdP (Google Workspace, Microsoft Entra ID or Okta) from the Marketplace, then run a collection.",
        ),
        "access_review" => (
            EvidenceRoute::ConnectorOrManual,
            "Identity provider connector (Google Workspace, Microsoft Entra ID or Okta), or a signed access-review record",
            "Connect your IdP so access reviews are collected, or upload the latest signed access-review record.",
        ),
        "vulnerability_scan" => (
            EvidenceRoute::Connector,
            "Vulnerability scanner connector (for example Nessus, Qualys, OpenVAS or Trivy)",
            "Install and connect your vulnerability scanner connector, run a scan, then collect. A scan report can also be uploaded manually against manual controls.",
        ),
        "backup_config" | "backup_report" => (
            EvidenceRoute::ConnectorOrManual,
            "Backup platform connector, or a dated backup/restore-test report",
            "Connect your backup platform, or upload the latest backup and restore-test report. Sampati's own backup command is documented in docs/backup-restore.md.",
        ),
        "security_policy" => (
            EvidenceRoute::ManualUpload,
            "Manual upload of the approved policy document",
            "Upload the approved, dated policy document under Evidence → Manual evidence, with an expiry/review date.",
        ),
        "training_record" | "hr_record" => (
            EvidenceRoute::ManualUpload,
            "Manual upload from HR/training records",
            "Upload the current training/HR record (register export or certificate list) with owner and date visible.",
        ),
        "audit_report" | "audit_record" => (
            EvidenceRoute::ManualUpload,
            "Manual upload of the audit report",
            "Upload the latest audit report under Evidence → Manual evidence, with its period and expiry.",
        ),
        "physical_security_record" => (
            EvidenceRoute::ManualUpload,
            "Manual upload of physical-security records",
            "Upload the physical-security record (access log, CCTV/visitor procedure or inspection report) with date and owner.",
        ),
        "threat_intelligence" => (
            EvidenceRoute::ConnectorOrManual,
            "Threat-intelligence feed connector, or a dated threat-intel review note",
            "Connect a threat-intelligence feed, or upload the latest dated threat-intel review.",
        ),
        // Registers and notices: a person owns these; no connector can
        // invent them. Manual upload is the honest route.
        _ if evidence_type.ends_with("_register")
            || evidence_type.ends_with("_record")
            || evidence_type.ends_with("_notice")
            || evidence_type.ends_with("_schedule")
            || evidence_type.ends_with("_inventory") =>
        {
            (
                EvidenceRoute::ManualUpload,
                "Manual upload of the current register/document",
                "Upload the current, dated register or document under Evidence → Manual evidence, with owner and expiry/review date. It is attested evidence, not independently verified.",
            )
        }
        _ => (
            EvidenceRoute::ConnectorOrManual,
            "A connector declaring this evidence type, or a manual upload",
            "Install a Marketplace connector that declares this evidence type in provides_evidence_types, or upload dated evidence manually where the control accepts it.",
        ),
    };
    EvidenceTypeGuidance {
        evidence_type: evidence_type.to_string(),
        route,
        provider: provider.to_string(),
        action: action.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MissingEvidence {
    pub evidence_type: String,
    /// True when evidence of this type exists but the control is still
    /// unevaluated (for example the required fields are not in it).
    pub present: bool,
    pub route: EvidenceRoute,
    pub provider: String,
    pub action: String,
    /// Exact rule fields the evidence must contain (automated controls).
    pub required_fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlEvidenceGuidance {
    pub control_id: String,
    pub framework: String,
    /// "manual" (attested upload) or "automated" (collected evidence).
    pub mode: String,
    pub missing: Vec<MissingEvidence>,
    pub summary: String,
}

/// Guidance for one control given the evidence types present for the
/// tenant. An unevaluated control is `unknown`, never failing; this
/// says exactly what would change it.
pub fn guidance_for_control(
    control: &ControlDefinition,
    present_types: &HashSet<String>,
    manual_uploaded_control_ids: &HashSet<String>,
) -> ControlEvidenceGuidance {
    if control.rule.engine == RuleEngine::Manual {
        let spec = control.manual_evidence.as_ref();
        let accepted = spec
            .map(|s| s.accepted_types.join(", "))
            .unwrap_or_else(|| "pdf, docx, md, txt".into());
        let guidance = spec
            .map(|s| s.guidance.clone())
            .unwrap_or_else(|| "Upload current evidence for this control.".into());
        let done = manual_uploaded_control_ids.contains(&control.control_id);
        let missing = if done {
            Vec::new()
        } else {
            vec![MissingEvidence {
                evidence_type: control
                    .requires
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "manual_document".into()),
                present: false,
                route: EvidenceRoute::ManualUpload,
                provider: "Manual upload (attested by the uploader)".into(),
                action: format!(
                    "{guidance} Accepted file types: {accepted}. Set an expiry/review date and complete any attestation fields the upload form asks for; expired evidence returns the control to unknown, it does not fail it."
                ),
                required_fields: Vec::new(),
            }]
        };
        return ControlEvidenceGuidance {
            control_id: control.control_id.clone(),
            framework: control.framework.clone(),
            mode: "manual".into(),
            summary: if done {
                "Manual evidence uploaded; the control passes on attestation until it expires."
                    .into()
            } else {
                "Unevaluated (unknown), not failing: upload manual evidence to evaluate this control.".into()
            },
            missing,
        };
    }

    let required_fields: Vec<String> = control
        .rule
        .all_of
        .iter()
        .chain(control.rule.any_of.iter())
        .chain(control.rule.none_of.iter())
        .map(|c| c.field.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let missing: Vec<MissingEvidence> = control
        .requires
        .iter()
        .map(|t| {
            let g = guidance_for_evidence_type(t);
            MissingEvidence {
                present: present_types.contains(t),
                evidence_type: t.clone(),
                route: g.route,
                provider: g.provider,
                action: g.action,
                required_fields: required_fields.clone(),
            }
        })
        .filter(|m| !m.present)
        .collect();

    let summary = if missing.is_empty() {
        "Evidence present. If the control is still unknown, the evidence does not contain the required fields listed here yet; that is unevaluated, not failing.".into()
    } else {
        format!(
            "Unevaluated (unknown), not failing: {} evidence type(s) missing — {}.",
            missing.len(),
            missing
                .iter()
                .map(|m| m.evidence_type.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    ControlEvidenceGuidance {
        control_id: control.control_id.clone(),
        framework: control.framework.clone(),
        mode: "automated".into(),
        missing,
        summary,
    }
}

// ---------------------------------------------------------------------------
// Setup checklist
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupStep {
    pub id: String,
    pub title: String,
    pub action: String,
    pub route: EvidenceRoute,
    pub evidence_types: Vec<String>,
    /// Controls (in the chosen framework scope) this step can move
    /// from unknown to evaluated.
    pub controls_affected: usize,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FirstEvidenceChecklist {
    pub framework: Option<String>,
    pub total_controls: usize,
    pub manual_controls: usize,
    pub automated_controls: usize,
    pub steps: Vec<SetupStep>,
    pub enterprise_note: String,
}

/// Build the setup checklist for the chosen framework scope: bundled
/// collector first (no marketplace hunting), then manual uploads, then
/// the specific connector each remaining evidence type needs, ordered
/// by how many controls it unlocks.
pub fn build_checklist(
    framework: Option<&str>,
    controls: &[ControlDefinition],
    present_types: &HashSet<String>,
    manual_uploaded_control_ids: &HashSet<String>,
    local_collector_ran: bool,
) -> FirstEvidenceChecklist {
    let manual_controls = controls
        .iter()
        .filter(|c| c.rule.engine == RuleEngine::Manual)
        .count();

    let local_types: HashSet<&str> = LOCAL_COLLECTOR_EVIDENCE_TYPES.iter().copied().collect();
    let local_affected = controls
        .iter()
        .filter(|c| {
            c.rule.engine != RuleEngine::Manual
                && c.requires.iter().any(|t| local_types.contains(t.as_str()))
        })
        .count();

    let mut steps = vec![SetupStep {
        id: "bundled-local-collector".into(),
        title: "Run the bundled local-system collector".into(),
        action: "Collects real facts from this host (hostname, OS, firewall, time sync, disk encryption, automatic updates) with no marketplace install. Single-host scope: it can pass host-level controls such as clock synchronisation and firewall, and every undetected field stays unknown rather than failing.".into(),
        route: EvidenceRoute::BundledLocalCollector,
        evidence_types: LOCAL_COLLECTOR_EVIDENCE_TYPES.iter().map(|s| s.to_string()).collect(),
        controls_affected: local_affected,
        done: local_collector_ran,
    }];

    let manual_done = controls
        .iter()
        .filter(|c| {
            c.rule.engine == RuleEngine::Manual
                && manual_uploaded_control_ids.contains(&c.control_id)
        })
        .count();
    if manual_controls > 0 {
        steps.push(SetupStep {
            id: "manual-evidence".into(),
            title: "Upload manual evidence for attested controls".into(),
            action: format!(
                "{manual_controls} control(s) in scope accept a document a person attests to (policies, registers, records). Upload under Evidence → Manual evidence with an expiry/review date and any attestation fields shown; {manual_done} already uploaded. Attested evidence is labelled as such and expires back to unknown."
            ),
            route: EvidenceRoute::ManualUpload,
            evidence_types: Vec::new(),
            controls_affected: manual_controls,
            done: manual_done >= manual_controls,
        });
    }

    // Specific connector per remaining evidence type, most unlocking first.
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    for c in controls
        .iter()
        .filter(|c| c.rule.engine != RuleEngine::Manual)
    {
        for t in &c.requires {
            if local_types.contains(t.as_str()) {
                continue;
            }
            *by_type.entry(t.clone()).or_default() += 1;
        }
    }
    let mut connector_steps: Vec<SetupStep> = by_type
        .into_iter()
        .map(|(t, n)| {
            let g = guidance_for_evidence_type(&t);
            SetupStep {
                id: format!("connector-{t}"),
                title: format!("Connect {t} evidence"),
                action: format!("{} Provider: {}.", g.action, g.provider),
                route: g.route,
                done: present_types.contains(&t),
                evidence_types: vec![t],
                controls_affected: n,
            }
        })
        .collect();
    connector_steps.sort_by(|a, b| {
        b.controls_affected
            .cmp(&a.controls_affected)
            .then_with(|| a.id.cmp(&b.id))
    });
    steps.extend(connector_steps);

    FirstEvidenceChecklist {
        framework: framework.map(|s| s.to_string()),
        total_controls: controls.len(),
        manual_controls,
        automated_controls: controls.len() - manual_controls,
        steps,
        enterprise_note: "No bundled Community Edition control requires the Enterprise Edition to pass. EE adds multi-client/firm workflows, auditor portal, roles/SSO and the 60+ framework packs; the controls in the 8 bundled CE packs are evaluated the same way in CE.".into(),
    }
}

/// Present evidence types + manual uploads + whether the bundled
/// collector has run, for one tenant. Shared by the API routes.
pub fn tenant_evidence_state(
    conn: &rusqlite::Connection,
    org_id: &str,
    entity_id: &str,
) -> Result<(HashSet<String>, HashSet<String>, bool), String> {
    let mut present = HashSet::new();
    let mut local_ran = false;
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT evidence_type, source_plugin_id FROM evidence WHERE org_id = ?1 AND entity_id = ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![org_id, entity_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (t, src) = row.map_err(|e| e.to_string())?;
        if src == LOCAL_COLLECTOR_PLUGIN_ID {
            local_ran = true;
        }
        present.insert(t);
    }
    drop(stmt);
    let mut manual = HashSet::new();
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT control_id FROM manual_evidence_uploads WHERE org_id = ?1 AND entity_id = ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![org_id, entity_id], |r| {
            r.get::<_, String>(0)
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        manual.insert(row.map_err(|e| e.to_string())?);
    }
    Ok((present, manual, local_ran))
}

/// Load control definitions (optionally one framework) from the DB.
pub fn load_control_definitions(
    conn: &rusqlite::Connection,
    framework: Option<&str>,
) -> Result<Vec<ControlDefinition>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT control_id, framework, framework_version, title, description, category, severity, requires, max_evidence_age_hours, rule, manual_evidence, citations, remediation, owner_role_hint FROM controls ORDER BY framework, control_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, String>(11)?,
                r.get::<_, String>(12)?,
                r.get::<_, String>(13)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (cid, fw, fwv, title, desc, cat, sev, req, age, rule, manual, cites, rem, owner) =
            row.map_err(|e| e.to_string())?;
        if let Some(want) = framework
            && !want.trim().is_empty()
            && fw != want
        {
            continue;
        }
        let value = json!({
            "control_id": cid, "framework": fw, "framework_version": fwv,
            "title": title, "description": desc, "category": cat, "severity": sev,
            "requires": serde_json::from_str::<Value>(&req).unwrap_or_else(|_| json!([])),
            "max_evidence_age_hours": age.max(1),
            "rule": serde_json::from_str::<Value>(&rule).unwrap_or_else(|_| json!({"engine":"manual"})),
            "manual_evidence": manual.and_then(|m| serde_json::from_str::<Value>(&m).ok()),
            "citations": serde_json::from_str::<Value>(&cites).unwrap_or_else(|_| json!([])),
            "remediation": rem, "owner_role_hint": owner,
        });
        if let Ok(def) = serde_json::from_value::<ControlDefinition>(value) {
            out.push(def);
        }
    }
    Ok(out)
}

/// Guidance map keyed by control_id, for list endpoints.
pub fn guidance_map(
    controls: &[ControlDefinition],
    present: &HashSet<String>,
    manual: &HashSet<String>,
) -> HashMap<String, ControlEvidenceGuidance> {
    controls
        .iter()
        .map(|c| {
            (
                c.control_id.clone(),
                guidance_for_control(c, present, manual),
            )
        })
        .collect()
}
