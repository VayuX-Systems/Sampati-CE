use std::collections::{HashMap, HashSet};

use crate::db::compat::{Connection, OptionalExtension, params};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::core::audit::append_audit_event;
use crate::core::pdf_report::render_pdf_report;
use crate::core::posture::{FrameworkSummary, compute_frameworks_summary, posture_score};
use crate::db::{ExportRow, FindingRow, TenantScope, now_iso, parse_dt, parse_opt_dt};

#[derive(Debug, Clone, Serialize)]
pub struct ReportMetadata {
    pub organization_name: String,
    pub entity_name: String,
    pub entity_industry: String,
    pub entity_country: String,
    pub org_id: String,
    pub entity_id: String,
    pub framework: Option<String>,
    pub framework_version: Option<String>,
    pub status_filter: Option<String>,
    pub generated_by: String,
    pub generated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReportCitation {
    pub source: String,
    pub clause: String,
    pub excerpt: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceReferenceKind {
    Collected,
    Manual,
    Unresolved,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EvidenceReference {
    pub reference_id: String,
    pub kind: EvidenceReferenceKind,
    pub evidence_type: String,
    pub source: String,
    pub title: Option<String>,
    pub resource_id: Option<String>,
    pub resource_name: Option<String>,
    pub collection_status: String,
    pub collected_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub submitted_by: Option<String>,
    pub content_hash: Option<String>,
    pub expired: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditReportRow {
    pub finding: FindingRow,
    pub is_unevaluated: bool,
    pub owner_name: Option<String>,
    pub citations: Vec<ReportCitation>,
    pub evidence_references: Vec<EvidenceReference>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditReportData {
    pub metadata: ReportMetadata,
    pub framework_summaries: Vec<FrameworkSummary>,
    pub overall_posture_score: f64,
    pub total_controls: usize,
    pub passing_controls: usize,
    pub rows: Vec<AuditReportRow>,
    pub evidence_appendix: Vec<EvidenceReference>,
}

struct ControlSnapshot {
    framework: String,
    framework_version: String,
    control_id: String,
    title: String,
    severity: String,
    remediation: String,
    citations: Vec<ReportCitation>,
}

pub fn neutralize_csv_cell(raw: &str) -> String {
    if let Some(first) = raw.chars().next()
        && matches!(first, '=' | '+' | '-' | '@' | '\t' | '\r')
    {
        return format!("'{raw}");
    }
    raw.to_string()
}

pub fn query_findings(
    conn: &Connection,
    scope: &TenantScope,
    status: Option<&str>,
    severity: Option<&str>,
    framework: Option<&str>,
    owner_user_id: Option<&str>,
    search: Option<&str>,
) -> Result<Vec<FindingRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, evidence_ids, details, owner_user_id, triage_note, first_seen, last_seen
             FROM findings
             WHERE org_id = ?1 AND entity_id = ?2
             ORDER BY
               CASE severity WHEN 'critical' THEN 1 WHEN 'high' THEN 2 WHEN 'medium' THEN 3 ELSE 4 END,
               control_id, resource_id",
        )
        .map_err(|e| format!("Failed preparing findings query: {e}"))?;

    let rows = stmt
        .query_map(params![&scope.org_id, &scope.entity_id], |r| {
            let ev_str: String = r.get(12)?;
            let det_str: String = r.get(13)?;
            Ok(FindingRow {
                id: r.get(0)?,
                org_id: r.get(1)?,
                entity_id: r.get(2)?,
                framework: r.get(3)?,
                framework_version: r.get(4)?,
                control_id: r.get(5)?,
                control_title: r.get(6)?,
                severity: r.get(7)?,
                resource_id: r.get(8)?,
                status: r.get(9)?,
                reason: r.get(10)?,
                remediation: r.get(11)?,
                evidence_ids: serde_json::from_str(&ev_str).unwrap_or_default(),
                details: serde_json::from_str(&det_str).unwrap_or_else(|_| json!({})),
                owner_user_id: r.get(14)?,
                triage_note: r.get(15)?,
                first_seen: parse_dt(&r.get::<_, String>(16)?),
                last_seen: parse_dt(&r.get::<_, String>(17)?),
            })
        })
        .map_err(|e| format!("Failed iterating findings: {e}"))?;

    let search_lower = search.map(|s| s.trim().to_ascii_lowercase());
    let mut filtered = Vec::new();
    for item in rows {
        let f = item.map_err(|e| format!("Finding row error: {e}"))?;
        if let Some(st) = status
            && !st.trim().is_empty()
            && f.status != st
        {
            continue;
        }
        if let Some(sev) = severity
            && !sev.trim().is_empty()
            && f.severity != sev
        {
            continue;
        }
        if let Some(fw) = framework
            && !fw.trim().is_empty()
            && f.framework != fw
        {
            continue;
        }
        if let Some(owner) = owner_user_id
            && !owner.trim().is_empty()
            && f.owner_user_id.as_deref() != Some(owner)
        {
            continue;
        }
        if let Some(ref q) = search_lower
            && !q.is_empty()
        {
            let hay = format!(
                "{} {} {} {} {}",
                f.control_id, f.control_title, f.resource_id, f.reason, f.framework
            )
            .to_ascii_lowercase();
            if !hay.contains(q) {
                continue;
            }
        }
        filtered.push(f);
    }
    Ok(filtered)
}

fn parse_citations(raw: &str) -> Vec<ReportCitation> {
    let vals: Vec<Value> = serde_json::from_str(raw).unwrap_or_default();
    vals.into_iter()
        .filter_map(|v| {
            let source = v.get("source")?.as_str()?.trim().to_string();
            let clause = v.get("clause")?.as_str()?.trim().to_string();
            if source.is_empty() && clause.is_empty() {
                return None;
            }
            let excerpt = v
                .get("excerpt")
                .and_then(|e| e.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            Some(ReportCitation {
                source,
                clause,
                excerpt,
            })
        })
        .collect()
}

fn load_controls_for_report(
    conn: &Connection,
    framework: Option<&str>,
) -> Result<Vec<ControlSnapshot>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT framework, framework_version, control_id, title, severity, remediation, citations
             FROM controls
             ORDER BY
               CASE severity WHEN 'critical' THEN 1 WHEN 'high' THEN 2 WHEN 'medium' THEN 3 ELSE 4 END,
               framework, control_id",
        )
        .map_err(|e| format!("Failed preparing controls query: {e}"))?;

    let rows = stmt
        .query_map([], |r| {
            let cite_raw: String = r.get(6)?;
            Ok(ControlSnapshot {
                framework: r.get(0)?,
                framework_version: r.get(1)?,
                control_id: r.get(2)?,
                title: r.get(3)?,
                severity: r.get(4)?,
                remediation: r.get(5)?,
                citations: parse_citations(&cite_raw),
            })
        })
        .map_err(|e| format!("Failed iterating controls: {e}"))?;

    let mut out = Vec::new();
    for item in rows {
        let ctrl = item.map_err(|e| format!("Control row error: {e}"))?;
        if let Some(fw) = framework
            && ctrl.framework != fw
        {
            continue;
        }
        out.push(ctrl);
    }
    Ok(out)
}

fn load_evaluated_control_keys(
    conn: &Connection,
    scope: &TenantScope,
) -> Result<HashSet<(String, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT framework, control_id FROM findings WHERE org_id = ?1 AND entity_id = ?2",
        )
        .map_err(|e| format!("Failed preparing evaluated controls query: {e}"))?;

    let rows = stmt
        .query_map(params![&scope.org_id, &scope.entity_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| format!("Failed iterating evaluated controls: {e}"))?;

    let mut set = HashSet::new();
    for item in rows {
        set.insert(item.map_err(|e| format!("Evaluated control decode error: {e}"))?);
    }
    Ok(set)
}

fn load_user_display_names(
    conn: &Connection,
    org_id: &str,
) -> Result<HashMap<String, String>, String> {
    let mut stmt = conn
        .prepare("SELECT id, full_name, email FROM users WHERE org_id = ?1")
        .map_err(|e| format!("Failed preparing users query: {e}"))?;

    let rows = stmt
        .query_map(params![org_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| format!("Failed iterating users: {e}"))?;

    let mut map = HashMap::new();
    for item in rows {
        let (id, full_name, email) = item.map_err(|e| format!("User row error: {e}"))?;
        let display = if !full_name.trim().is_empty() {
            full_name.trim().to_string()
        } else {
            email
        };
        map.insert(id, display);
    }
    Ok(map)
}

fn unresolved_evidence_ref(reference_id: &str) -> EvidenceReference {
    EvidenceReference {
        reference_id: reference_id.to_string(),
        kind: EvidenceReferenceKind::Unresolved,
        evidence_type: "unresolved".to_string(),
        source: String::new(),
        title: None,
        resource_id: None,
        resource_name: None,
        collection_status: "missing".to_string(),
        collected_at: None,
        expires_at: None,
        submitted_by: None,
        content_hash: None,
        expired: false,
    }
}

fn resolve_evidence_reference(
    conn: &Connection,
    scope: &TenantScope,
    reference_id: &str,
    now: DateTime<Utc>,
) -> Result<EvidenceReference, String> {
    if let Some(manual_id) = reference_id.strip_prefix("manual:") {
        let row = conn
            .query_row(
                "SELECT title, document_ref, content_hash, submitted_by, expires_at, original_filename, created_at
                 FROM manual_evidence_uploads
                 WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
                params![manual_id, &scope.org_id, &scope.entity_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        parse_opt_dt(r.get(4)?),
                        r.get::<_, Option<String>>(5)?,
                        parse_dt(&r.get::<_, String>(6)?),
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Failed resolving manual evidence '{reference_id}': {e}"))?;

        return match row {
            Some((title, doc_ref, hash, submitted_by, expires_at, orig_filename, created_at)) => {
                let expired = expires_at.is_some_and(|exp| exp <= now);
                Ok(EvidenceReference {
                    reference_id: reference_id.to_string(),
                    kind: EvidenceReferenceKind::Manual,
                    evidence_type: "manual".to_string(),
                    source: doc_ref,
                    title: Some(title),
                    resource_id: None,
                    resource_name: orig_filename,
                    collection_status: if expired {
                        "expired".to_string()
                    } else {
                        "valid".to_string()
                    },
                    collected_at: Some(created_at),
                    expires_at,
                    submitted_by: Some(submitted_by),
                    content_hash: Some(hash),
                    expired,
                })
            }
            None => Ok(unresolved_evidence_ref(reference_id)),
        };
    }

    let row = conn
        .query_row(
            "SELECT source_plugin_id, evidence_type, resource_id, resource_name, collection_status, content_hash, collected_at
             FROM evidence
             WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
            params![reference_id, &scope.org_id, &scope.entity_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    parse_dt(&r.get::<_, String>(6)?),
                ))
            },
        )
        .optional()
        .map_err(|e| format!("Failed resolving collected evidence '{reference_id}': {e}"))?;

    match row {
        Some((source_plugin, ev_type, res_id, res_name, col_status, hash, collected_at)) => {
            Ok(EvidenceReference {
                reference_id: reference_id.to_string(),
                kind: EvidenceReferenceKind::Collected,
                evidence_type: ev_type,
                source: source_plugin,
                title: None,
                resource_id: Some(res_id),
                resource_name: Some(res_name),
                collection_status: col_status,
                collected_at: Some(collected_at),
                expires_at: None,
                submitted_by: None,
                content_hash: Some(hash),
                expired: false,
            })
        }
        None => Ok(unresolved_evidence_ref(reference_id)),
    }
}

pub fn build_audit_report_data(
    conn: &Connection,
    scope: &TenantScope,
    actor: &str,
    framework: Option<&str>,
    status: Option<&str>,
) -> Result<AuditReportData, String> {
    let fw_filter = framework.map(str::trim).filter(|s| !s.is_empty());
    let status_filter = status.map(str::trim).filter(|s| !s.is_empty());
    let now = Utc::now();

    let org_name: String = conn
        .query_row(
            "SELECT name FROM organizations WHERE id = ?1",
            params![&scope.org_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("Failed querying organization: {e}"))?
        .unwrap_or_default();

    let (entity_name, entity_industry, entity_country): (String, String, String) = conn
        .query_row(
            "SELECT name, industry, country FROM entities WHERE id = ?1 AND org_id = ?2",
            params![&scope.entity_id, &scope.org_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| format!("Failed querying entity: {e}"))?
        .unwrap_or_else(|| (String::new(), String::new(), "IN".to_string()));

    let (all_summaries, _, _) = compute_frameworks_summary(conn, &scope.org_id, &scope.entity_id)?;
    let framework_summaries: Vec<FrameworkSummary> = match fw_filter {
        Some(fw) => all_summaries
            .into_iter()
            .filter(|s| s.framework == fw)
            .collect(),
        None => all_summaries,
    };

    let total_controls: usize = framework_summaries.iter().map(|s| s.control_count).sum();
    let passing_controls: usize = framework_summaries.iter().map(|s| s.pass_count).sum();
    let overall_posture_score = posture_score(passing_controls, total_controls);

    let controls = load_controls_for_report(conn, fw_filter)?;
    let mut citations_by_control: HashMap<(String, String, String), Vec<ReportCitation>> =
        HashMap::new();
    for c in &controls {
        citations_by_control
            .entry((
                c.framework.clone(),
                c.framework_version.clone(),
                c.control_id.clone(),
            ))
            .or_insert_with(|| c.citations.clone());
    }

    let evaluated_keys = load_evaluated_control_keys(conn, scope)?;
    let mut findings = query_findings(conn, scope, status_filter, None, fw_filter, None, None)?;

    let include_unevaluated = status_filter.is_none() || status_filter == Some("unknown");
    let mut unevaluated_ids: HashSet<String> = HashSet::new();
    if include_unevaluated {
        for ctrl in &controls {
            if !evaluated_keys.contains(&(ctrl.framework.clone(), ctrl.control_id.clone())) {
                let synth_id = format!("unevaluated:{}:{}", ctrl.framework, ctrl.control_id);
                unevaluated_ids.insert(synth_id.clone());
                findings.push(FindingRow {
                    id: synth_id,
                    org_id: scope.org_id.clone(),
                    entity_id: scope.entity_id.clone(),
                    framework: ctrl.framework.clone(),
                    framework_version: ctrl.framework_version.clone(),
                    control_id: ctrl.control_id.clone(),
                    control_title: ctrl.title.clone(),
                    severity: ctrl.severity.clone(),
                    resource_id: format!("org:{}", scope.entity_id),
                    status: "unknown".to_string(),
                    reason: "Control has not been evaluated yet; no evidence collected."
                        .to_string(),
                    remediation: ctrl.remediation.clone(),
                    evidence_ids: vec![],
                    details: json!({"unevaluated": true}),
                    owner_user_id: None,
                    triage_note: String::new(),
                    first_seen: now,
                    last_seen: now,
                });
            }
        }
    }

    let framework_version = fw_filter.and_then(|_| {
        framework_summaries
            .first()
            .map(|s| s.framework_version.clone())
            .or_else(|| findings.first().map(|f| f.framework_version.clone()))
    });

    let user_names = load_user_display_names(conn, &scope.org_id)?;
    let mut evidence_cache: HashMap<String, EvidenceReference> = HashMap::new();
    let mut appendix_seen: HashSet<String> = HashSet::new();
    let mut evidence_appendix: Vec<EvidenceReference> = Vec::new();
    let mut rows = Vec::with_capacity(findings.len());

    for f in findings {
        let is_unevaluated = unevaluated_ids.contains(&f.id);
        let owner_name = f
            .owner_user_id
            .as_deref()
            .and_then(|uid| user_names.get(uid).cloned());
        let citations = citations_by_control
            .get(&(
                f.framework.clone(),
                f.framework_version.clone(),
                f.control_id.clone(),
            ))
            .cloned()
            .unwrap_or_default();

        let mut ev_refs = Vec::with_capacity(f.evidence_ids.len());
        for ev_id in &f.evidence_ids {
            let resolved = if let Some(cached) = evidence_cache.get(ev_id) {
                cached.clone()
            } else {
                let item = resolve_evidence_reference(conn, scope, ev_id, now)?;
                evidence_cache.insert(ev_id.clone(), item.clone());
                item
            };
            if appendix_seen.insert(resolved.reference_id.clone()) {
                evidence_appendix.push(resolved.clone());
            }
            ev_refs.push(resolved);
        }

        rows.push(AuditReportRow {
            finding: f,
            is_unevaluated,
            owner_name,
            citations,
            evidence_references: ev_refs,
        });
    }

    Ok(AuditReportData {
        metadata: ReportMetadata {
            organization_name: org_name,
            entity_name,
            entity_industry,
            entity_country,
            org_id: scope.org_id.clone(),
            entity_id: scope.entity_id.clone(),
            framework: fw_filter.map(ToString::to_string),
            framework_version,
            status_filter: status_filter.map(ToString::to_string),
            generated_by: actor.to_string(),
            generated_at: now,
        },
        framework_summaries,
        overall_posture_score,
        total_controls,
        passing_controls,
        rows,
        evidence_appendix,
    })
}

fn format_citations_cell(citations: &[ReportCitation]) -> String {
    citations
        .iter()
        .map(|c| {
            if c.clause.is_empty() {
                c.source.clone()
            } else if c.source.is_empty() {
                c.clause.clone()
            } else {
                format!("{}: {}", c.source, c.clause)
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_evidence_hashes_cell(refs: &[EvidenceReference]) -> String {
    refs.iter()
        .map(|r| match &r.content_hash {
            Some(hash) => format!("{}={hash}", r.reference_id),
            None => format!("{}=missing", r.reference_id),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_evidence_refs_cell(refs: &[EvidenceReference]) -> String {
    refs.iter()
        .map(|r| match r.kind {
            EvidenceReferenceKind::Collected => {
                let res = r.resource_id.as_deref().unwrap_or("-");
                let at = r
                    .collected_at
                    .map(|dt| dt.to_rfc3339())
                    .unwrap_or_else(|| "-".to_string());
                format!(
                    "{} (collected:{} via {} resource={} status={} at={})",
                    r.reference_id, r.evidence_type, r.source, res, r.collection_status, at
                )
            }
            EvidenceReferenceKind::Manual => {
                let title = r.title.as_deref().unwrap_or("-");
                let exp = r
                    .expires_at
                    .map(|dt| format!(" expires={}", dt.to_rfc3339()))
                    .unwrap_or_default();
                format!(
                    "{} (manual:{} ref={} status={}{})",
                    r.reference_id, title, r.source, r.collection_status, exp
                )
            }
            EvidenceReferenceKind::Unresolved => {
                format!("{} (unresolved:missing)", r.reference_id)
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn render_csv_report(report: &AuditReportData) -> Result<String, String> {
    let mut wtr = csv::Writer::from_writer(Vec::new());
    wtr.write_record([
        "finding_id",
        "framework",
        "framework_version",
        "control_id",
        "control_title",
        "severity",
        "resource_id",
        "status",
        "reason",
        "remediation",
        "owner_user_id",
        "triage_note",
        "first_seen",
        "last_seen",
        "evidence_ids",
        "owner_name",
        "citations",
        "evidence_hashes",
        "evidence_refs",
    ])
    .map_err(|e| format!("CSV header error: {e}"))?;

    for row in &report.rows {
        let f = &row.finding;
        wtr.write_record([
            neutralize_csv_cell(&f.id),
            neutralize_csv_cell(&f.framework),
            neutralize_csv_cell(&f.framework_version),
            neutralize_csv_cell(&f.control_id),
            neutralize_csv_cell(&f.control_title),
            neutralize_csv_cell(&f.severity),
            neutralize_csv_cell(&f.resource_id),
            neutralize_csv_cell(&f.status),
            neutralize_csv_cell(&f.reason),
            neutralize_csv_cell(&f.remediation),
            neutralize_csv_cell(f.owner_user_id.as_deref().unwrap_or("")),
            neutralize_csv_cell(&f.triage_note),
            neutralize_csv_cell(&f.first_seen.to_rfc3339()),
            neutralize_csv_cell(&f.last_seen.to_rfc3339()),
            neutralize_csv_cell(&f.evidence_ids.join(",")),
            neutralize_csv_cell(row.owner_name.as_deref().unwrap_or("")),
            neutralize_csv_cell(&format_citations_cell(&row.citations)),
            neutralize_csv_cell(&format_evidence_hashes_cell(&row.evidence_references)),
            neutralize_csv_cell(&format_evidence_refs_cell(&row.evidence_references)),
        ])
        .map_err(|e| format!("CSV row write error: {e}"))?;
    }

    let bytes = wtr
        .into_inner()
        .map_err(|e| format!("CSV finalize error: {e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("CSV UTF-8 error: {e}"))
}

pub fn generate_export(
    conn: &Connection,
    scope: &TenantScope,
    actor: &str,
    format: &str,
    framework: Option<&str>,
    status: Option<&str>,
) -> Result<ExportRow, String> {
    let fmt = format.trim().to_ascii_lowercase();
    if fmt != "csv" && fmt != "json" && fmt != "pdf" {
        return Err(format!(
            "Unsupported export format '{format}', expected csv, json, or pdf"
        ));
    }

    let report = build_audit_report_data(conn, scope, actor, framework, status)?;
    let now = now_iso();
    let id = Uuid::new_v4().to_string();

    let (content, checksum, row_count) = if fmt == "csv" {
        let csv_str = render_csv_report(&report)?;
        let mut hasher = Sha256::new();
        hasher.update(csv_str.as_bytes());
        (
            csv_str,
            hex::encode(hasher.finalize()),
            report.rows.len() as i64,
        )
    } else if fmt == "pdf" {
        let pdf = render_pdf_report(&report, &id)?;
        let mut hasher = Sha256::new();
        hasher.update(&pdf.bytes);
        let raw_checksum = hex::encode(hasher.finalize());
        let encoded = BASE64_STANDARD.encode(&pdf.bytes);
        (encoded, raw_checksum, report.rows.len() as i64)
    } else {
        // Preserve backward-compatible JSON export containing evaluated findings only.
        let findings: Vec<&FindingRow> = report
            .rows
            .iter()
            .filter(|r| !r.is_unevaluated)
            .map(|r| &r.finding)
            .collect();
        let count = findings.len() as i64;
        let payload = json!({
            "exported_at": now,
            "org_id": scope.org_id,
            "entity_id": scope.entity_id,
            "count": count,
            "findings": findings,
        });
        let json_str = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("JSON serialize error: {e}"))?;
        let mut hasher = Sha256::new();
        hasher.update(json_str.as_bytes());
        (json_str, hex::encode(hasher.finalize()), count)
    };

    let scope_val = json!({
        "framework": framework,
        "status": status,
    });
    let scope_str = serde_json::to_string(&scope_val).unwrap_or_else(|_| "{}".to_string());

    conn.execute(
        "INSERT INTO exports (id, org_id, entity_id, scope, format, status, created_by, checksum, row_count, content, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'ready', ?6, ?7, ?8, ?9, ?10)",
        params![
            &id,
            &scope.org_id,
            &scope.entity_id,
            &scope_str,
            &fmt,
            actor,
            &checksum,
            row_count,
            &content,
            &now
        ],
    )
    .map_err(|e| format!("Failed saving export row: {e}"))?;

    append_audit_event(
        conn,
        &scope.org_id,
        Some(&scope.entity_id),
        actor,
        "export.create",
        &id,
        json!({"format": fmt, "row_count": row_count, "checksum": checksum}),
    )?;

    Ok(ExportRow {
        id,
        scope: Value::Object(scope_val.as_object().cloned().unwrap_or_default()),
        format: fmt,
        status: "ready".to_string(),
        created_by: actor.to_string(),
        checksum,
        row_count,
        content,
        created_at: parse_dt(&now),
    })
}
