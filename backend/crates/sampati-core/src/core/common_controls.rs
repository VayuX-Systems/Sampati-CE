// SPDX-License-Identifier: AGPL-3.0-or-later
//! Common-control library: build once, map to every framework (#61).
//!
//! One set of common controls with stable IDs, evidence types and test
//! rules, each mapped to clauses in the eight pre-installed CE packs
//! (DPDP, CERT-In, ISO 27001, NIST CSF, CIS Controls, GDPR, Essential
//! Eight, IT SPDI). One piece of evidence can then satisfy many
//! frameworks, and counts stay honest: unique controls are counted
//! separately from framework mappings.
//!
//! Mapping confidence is recorded per mapping and expert review is
//! still pending — see `docs/common-controls.md`. Mappings are a
//! starting point for scoping, not legal advice.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameworkMapping {
    pub framework: String,
    pub clause: String,
    /// `high`, `medium` or `low` — how direct the mapping is.
    pub confidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommonControl {
    pub id: String,
    pub title: String,
    pub evidence_types: Vec<String>,
    /// Declarative test rule over collected evidence fields.
    pub test_rule: String,
    pub mappings: Vec<FrameworkMapping>,
}

fn control(
    id: &str,
    title: &str,
    evidence: &str,
    test_rule: &str,
    mappings: &[(&str, &str, &str)],
) -> CommonControl {
    CommonControl {
        id: id.to_string(),
        title: title.to_string(),
        evidence_types: vec![evidence.to_string()],
        test_rule: test_rule.to_string(),
        mappings: mappings
            .iter()
            .map(|(framework, clause, confidence)| FrameworkMapping {
                framework: framework.to_string(),
                clause: clause.to_string(),
                confidence: confidence.to_string(),
            })
            .collect(),
    }
}

/// The built-in common-control library.
pub fn builtin_common_controls() -> Vec<CommonControl> {
    vec![
        control(
            "CC-01",
            "Multi-factor authentication",
            "IdP MFA enrolment report",
            "mfa_enforced == true",
            &[
                ("DPDP", "s.8(5) security safeguards", "medium"),
                ("CERT-In", "Directions: access control", "low"),
                ("ISO 27001", "A.5.17 authentication information", "high"),
                ("NIST CSF", "PR.AA-03", "high"),
                ("CIS Controls", "6.3 / 6.5 MFA", "high"),
                ("GDPR", "Art. 32", "medium"),
                ("Essential Eight", "Multi-factor authentication", "high"),
                ("IT SPDI", "Rule 8 reasonable security practices", "low"),
            ],
        ),
        control(
            "CC-02",
            "Least-privilege access control",
            "Access matrix and approvals",
            "privileged_accounts_reviewed == true",
            &[
                ("DPDP", "s.8(5)", "medium"),
                ("ISO 27001", "A.5.15 access control", "high"),
                ("NIST CSF", "PR.AA-05", "high"),
                ("CIS Controls", "3.3 / 5.4", "high"),
                ("GDPR", "Art. 32", "medium"),
                (
                    "Essential Eight",
                    "Restrict administrative privileges",
                    "high",
                ),
                ("IT SPDI", "Rule 8", "low"),
            ],
        ),
        control(
            "CC-03",
            "Quarterly access reviews",
            "Signed access-review records",
            "access_review_age_days <= 92",
            &[
                ("ISO 27001", "A.5.18 access rights", "high"),
                ("NIST CSF", "PR.AA-05", "medium"),
                ("CIS Controls", "5.3 / 6.1", "high"),
                ("GDPR", "Art. 32", "low"),
                ("DPDP", "s.8(5)", "low"),
            ],
        ),
        control(
            "CC-04",
            "Encryption at rest",
            "Storage encryption configuration",
            "encryption_at_rest == true",
            &[
                ("DPDP", "s.8(5)", "medium"),
                ("ISO 27001", "A.8.24 cryptography", "high"),
                ("NIST CSF", "PR.DS-01", "high"),
                ("CIS Controls", "3.11", "high"),
                ("GDPR", "Art. 32(1)(a)", "high"),
                ("IT SPDI", "Rule 8", "medium"),
            ],
        ),
        control(
            "CC-05",
            "Encryption in transit",
            "TLS scan report",
            "tls_min_version >= 1.2",
            &[
                ("DPDP", "s.8(5)", "medium"),
                ("ISO 27001", "A.8.24", "high"),
                ("NIST CSF", "PR.DS-02", "high"),
                ("CIS Controls", "3.10", "high"),
                ("GDPR", "Art. 32(1)(a)", "high"),
            ],
        ),
        control(
            "CC-06",
            "Centralised logging and monitoring",
            "SIEM/log platform coverage report",
            "log_sources_connected >= 1",
            &[
                ("CERT-In", "Directions: log retention (180 days)", "medium"),
                ("ISO 27001", "A.8.15 logging", "high"),
                ("NIST CSF", "DE.CM-01", "high"),
                ("CIS Controls", "8.2 / 8.5", "high"),
                ("GDPR", "Art. 32", "low"),
            ],
        ),
        control(
            "CC-07",
            "Incident response plan",
            "Approved IR plan and exercise record",
            "ir_plan_tested_within_days <= 365",
            &[
                ("DPDP", "s.8(6) breach notification", "medium"),
                ("CERT-In", "6-hour incident reporting", "high"),
                ("ISO 27001", "A.5.24 incident management", "high"),
                ("NIST CSF", "RS.MA-01", "high"),
                ("CIS Controls", "17.1", "high"),
                ("GDPR", "Art. 33 / 34", "high"),
            ],
        ),
        control(
            "CC-08",
            "Backups with restore testing",
            "Backup job logs and restore test record",
            "backup_restore_tested == true",
            &[
                ("ISO 27001", "A.8.13 information backup", "high"),
                ("NIST CSF", "PR.DS-11", "high"),
                ("CIS Controls", "11.1 / 11.4", "high"),
                ("GDPR", "Art. 32(1)(c)", "high"),
                ("Essential Eight", "Regular backups", "high"),
                ("DPDP", "s.8(5)", "low"),
            ],
        ),
        control(
            "CC-09",
            "Vulnerability management",
            "Scanner reports and remediation SLA",
            "critical_vulns_open == 0",
            &[
                ("ISO 27001", "A.8.8 technical vulnerabilities", "high"),
                ("NIST CSF", "ID.RA-01", "high"),
                ("CIS Controls", "7.1 / 7.5", "high"),
                (
                    "Essential Eight",
                    "Patch applications / operating systems",
                    "high",
                ),
                ("CERT-In", "Directions: vulnerability reporting", "low"),
            ],
        ),
        control(
            "CC-10",
            "Patch management",
            "Patch compliance report",
            "patch_age_days <= 30",
            &[
                ("ISO 27001", "A.8.8", "medium"),
                ("NIST CSF", "PR.PS-02", "medium"),
                ("CIS Controls", "7.3 / 7.4", "high"),
                ("Essential Eight", "Patch applications", "high"),
            ],
        ),
        control(
            "CC-11",
            "Asset inventory",
            "Asset register export",
            "asset_register_updated_within_days <= 92",
            &[
                ("ISO 27001", "A.5.9 inventory of assets", "high"),
                ("NIST CSF", "ID.AM-01 / ID.AM-02", "high"),
                ("CIS Controls", "1.1 / 2.1", "high"),
                ("DPDP", "s.8(5)", "low"),
                ("GDPR", "Art. 30 records of processing", "medium"),
            ],
        ),
        control(
            "CC-12",
            "Data classification",
            "Classification register",
            "classification_coverage >= 0.9",
            &[
                ("ISO 27001", "A.5.12 classification", "high"),
                ("NIST CSF", "ID.AM-05", "medium"),
                ("CIS Controls", "3.7", "high"),
                ("GDPR", "Art. 30", "low"),
                ("IT SPDI", "Rule 3 sensitive personal data", "medium"),
            ],
        ),
        control(
            "CC-13",
            "Privacy notice and consent",
            "Published notice and consent records",
            "consent_records_present == true",
            &[
                ("DPDP", "s.5 notice / s.6 consent", "high"),
                ("GDPR", "Art. 6 / 13 / 14", "high"),
                ("IT SPDI", "Rule 5 consent", "medium"),
                ("ISO 27001", "A.5.34 privacy and PII protection", "medium"),
            ],
        ),
        control(
            "CC-14",
            "Data principal / subject rights",
            "Rights-request log with SLA",
            "rights_requests_overdue == 0",
            &[
                ("DPDP", "s.11-14 rights", "high"),
                ("GDPR", "Art. 15-22", "high"),
                ("ISO 27001", "A.5.34", "medium"),
            ],
        ),
        control(
            "CC-15",
            "Retention and erasure",
            "Retention schedule and erasure log",
            "retention_schedule_approved == true",
            &[
                ("DPDP", "s.8(7) erasure", "high"),
                ("GDPR", "Art. 5(1)(e) / 17", "high"),
                ("ISO 27001", "A.5.33 protection of records", "medium"),
                ("CIS Controls", "3.4 / 3.5", "medium"),
            ],
        ),
        control(
            "CC-16",
            "Vendor / processor management",
            "Vendor register and DPAs",
            "vendors_with_dpa_ratio >= 0.9",
            &[
                ("DPDP", "s.8(2) processor engagement", "medium"),
                ("ISO 27001", "A.5.19 supplier relationships", "high"),
                ("NIST CSF", "GV.SC-01", "medium"),
                ("CIS Controls", "15.1", "high"),
                ("GDPR", "Art. 28 processors", "high"),
            ],
        ),
        control(
            "CC-17",
            "Security awareness training",
            "Training completion records",
            "training_completion >= 0.95",
            &[
                ("ISO 27001", "A.6.3 awareness", "high"),
                ("NIST CSF", "PR.AT-01", "high"),
                ("CIS Controls", "14.1", "high"),
                ("GDPR", "Art. 39 / 32", "low"),
                ("DPDP", "s.8(5)", "low"),
            ],
        ),
        control(
            "CC-18",
            "Secure configuration baselines",
            "Baseline compliance scans",
            "baseline_compliance >= 0.9",
            &[
                ("ISO 27001", "A.8.9 configuration management", "high"),
                ("NIST CSF", "PR.PS-01", "high"),
                ("CIS Controls", "4.1", "high"),
                ("Essential Eight", "User application hardening", "medium"),
            ],
        ),
        control(
            "CC-19",
            "Endpoint protection",
            "EDR/antivirus coverage report",
            "endpoint_protection_coverage >= 0.95",
            &[
                ("ISO 27001", "A.8.7 malware protection", "high"),
                ("NIST CSF", "PR.PS-04", "medium"),
                ("CIS Controls", "10.1", "high"),
                ("Essential Eight", "User application hardening", "low"),
            ],
        ),
        control(
            "CC-20",
            "Application control / allow-listing",
            "Allow-list policy and exceptions",
            "application_control_enabled == true",
            &[
                ("Essential Eight", "Application control", "high"),
                ("CIS Controls", "2.5 / 10.5", "medium"),
                ("ISO 27001", "A.8.19 software installation", "medium"),
                ("NIST CSF", "PR.PS-01", "low"),
            ],
        ),
        control(
            "CC-21",
            "Network segmentation",
            "Network diagram and firewall rules",
            "segmentation_reviewed == true",
            &[
                ("ISO 27001", "A.8.22 segregation of networks", "high"),
                ("NIST CSF", "PR.IR-01", "medium"),
                ("CIS Controls", "13.4", "high"),
                ("GDPR", "Art. 32", "low"),
            ],
        ),
        control(
            "CC-22",
            "Change management",
            "Change tickets with approvals",
            "changes_without_approval == 0",
            &[
                ("ISO 27001", "A.8.32 change management", "high"),
                ("NIST CSF", "PR.PS-02", "low"),
                ("CIS Controls", "3.3 (process)", "low"),
            ],
        ),
        control(
            "CC-23",
            "Business continuity and DR",
            "BC/DR plan and test record",
            "dr_tested_within_days <= 365",
            &[
                ("ISO 27001", "A.5.29 / A.5.30 continuity", "high"),
                ("NIST CSF", "RC.RP-01", "high"),
                ("CIS Controls", "11.5", "medium"),
                ("GDPR", "Art. 32(1)(c)", "medium"),
            ],
        ),
        control(
            "CC-24",
            "Risk assessment",
            "Risk register with owners and review dates",
            "risk_register_reviewed_within_days <= 92",
            &[
                ("ISO 27001", "Clause 6.1 / A.5.7", "medium"),
                ("NIST CSF", "ID.RA-01 / GV.RM-01", "high"),
                ("CIS Controls", "3.1 (process)", "low"),
                ("GDPR", "Art. 35 DPIA", "medium"),
                (
                    "DPDP",
                    "s.10 significant data fiduciary (where applicable)",
                    "low",
                ),
            ],
        ),
        control(
            "CC-25",
            "Policy management and acknowledgement",
            "Published policies with acknowledgement export",
            "policy_acknowledgement_rate >= 0.95",
            &[
                ("ISO 27001", "A.5.1 policies", "high"),
                ("NIST CSF", "GV.PO-01", "high"),
                ("CIS Controls", "14.2", "medium"),
                ("IT SPDI", "Rule 8 documented security programme", "medium"),
            ],
        ),
        control(
            "CC-26",
            "Audit logging of admin actions",
            "Admin audit trail export",
            "admin_actions_logged == true",
            &[
                ("CERT-In", "Directions: log retention", "medium"),
                ("ISO 27001", "A.8.15", "high"),
                ("NIST CSF", "DE.CM-03", "medium"),
                ("CIS Controls", "8.5", "high"),
            ],
        ),
        control(
            "CC-27",
            "Secure SDLC",
            "Code review and SAST records",
            "sast_enabled == true",
            &[
                ("ISO 27001", "A.8.25 secure development", "high"),
                ("NIST CSF", "PR.PS-02", "medium"),
                ("CIS Controls", "16.1", "high"),
            ],
        ),
        control(
            "CC-28",
            "Time synchronisation",
            "NTP configuration evidence",
            "ntp_synced == true",
            &[
                ("CERT-In", "Directions: NTP synchronisation", "high"),
                ("ISO 27001", "A.8.17 clock synchronisation", "high"),
                ("CIS Controls", "8.4", "medium"),
            ],
        ),
    ]
}

/// Dedup-aware counts: unique controls versus framework mappings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommonControlCounts {
    pub unique_controls: usize,
    pub total_mappings: usize,
    pub mappings_per_framework: BTreeMap<String, usize>,
}

pub fn counts(controls: &[CommonControl]) -> CommonControlCounts {
    let mut per_framework: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0;
    for control in controls {
        for mapping in &control.mappings {
            *per_framework.entry(mapping.framework.clone()).or_insert(0) += 1;
            total += 1;
        }
    }
    CommonControlCounts {
        unique_controls: controls.len(),
        total_mappings: total,
        mappings_per_framework: per_framework,
    }
}

/// Structural validation of the library itself.
pub fn validate(controls: &[CommonControl]) -> Result<(), String> {
    let mut seen: Vec<&str> = Vec::new();
    for control in controls {
        if seen.contains(&control.id.as_str()) {
            return Err(format!("duplicate common control id: {}", control.id));
        }
        seen.push(&control.id);
        if control.mappings.len() < 2 {
            return Err(format!("{} maps to fewer than 2 frameworks", control.id));
        }
        for mapping in &control.mappings {
            if !matches!(mapping.confidence.as_str(), "high" | "medium" | "low") {
                return Err(format!(
                    "{} has invalid confidence {:?}",
                    control.id, mapping.confidence
                ));
            }
        }
    }
    Ok(())
}
