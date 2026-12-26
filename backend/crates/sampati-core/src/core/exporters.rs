use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::core::audit::append_audit_event;
use crate::db::{ExportRow, FindingRow, TenantScope, now_iso, parse_dt};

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

pub fn generate_export(
    conn: &Connection,
    scope: &TenantScope,
    actor: &str,
    format: &str,
    framework: Option<&str>,
    status: Option<&str>,
) -> Result<ExportRow, String> {
    let fmt = format.trim().to_ascii_lowercase();
    if fmt != "csv" && fmt != "json" {
        return Err(format!(
            "Unsupported export format '{format}', expected csv or json"
        ));
    }

    let findings = query_findings(conn, scope, status, None, framework, None, None)?;
    let row_count = findings.len() as i64;
    let now = now_iso();

    let content = if fmt == "csv" {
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
        ])
        .map_err(|e| format!("CSV header error: {e}"))?;
        for f in &findings {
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
            ])
            .map_err(|e| format!("CSV row write error: {e}"))?;
        }
        let bytes = wtr
            .into_inner()
            .map_err(|e| format!("CSV finalize error: {e}"))?;
        String::from_utf8(bytes).map_err(|e| format!("CSV UTF-8 error: {e}"))?
    } else {
        let payload = json!({
            "exported_at": now,
            "org_id": scope.org_id,
            "entity_id": scope.entity_id,
            "count": row_count,
            "findings": findings,
        });
        serde_json::to_string_pretty(&payload).map_err(|e| format!("JSON serialize error: {e}"))?
    };

    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let checksum = hex::encode(hasher.finalize());

    let scope_val = json!({
        "framework": framework,
        "status": status,
    });
    let scope_str = serde_json::to_string(&scope_val).unwrap_or_else(|_| "{}".to_string());
    let id = Uuid::new_v4().to_string();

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
