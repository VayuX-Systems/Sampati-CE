// SPDX-License-Identifier: AGPL-3.0-or-later
//! Per-framework posture summaries and their daily history.
//!
//! A snapshot is one row per tenant, framework and UTC day. Re-evaluating on
//! the same day overwrites that day's row, so the table grows by at most
//! `frameworks x days` and a trend line never has two points for one date.

use std::collections::{BTreeMap, HashMap};

use crate::db::compat::{Connection, params};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::db::TenantScope;

#[derive(Debug, Clone, Serialize)]
pub struct FrameworkSummary {
    pub framework: String,
    pub framework_version: String,
    pub control_count: usize,
    pub pass_count: usize,
    pub fail_count: usize,
    pub partial_count: usize,
    pub unknown_count: usize,
    pub posture_score: f64,
}

/// One framework's posture on one UTC day.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PostureHistoryPoint {
    pub date: String,
    pub framework: String,
    pub framework_version: String,
    pub control_count: usize,
    pub pass_count: usize,
    pub fail_count: usize,
    pub partial_count: usize,
    pub unknown_count: usize,
    pub posture_score: f64,
}

/// All frameworks combined on one UTC day.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OverallPosturePoint {
    pub date: String,
    pub control_count: usize,
    pub pass_count: usize,
    pub posture_score: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PostureHistory {
    pub from: String,
    pub to: String,
    pub frameworks: Vec<String>,
    pub points: Vec<PostureHistoryPoint>,
    pub overall: Vec<OverallPosturePoint>,
}

/// Share of passing controls as a percentage rounded to one decimal place.
pub fn posture_score(pass: usize, total: usize) -> f64 {
    if total == 0 {
        return 0.0;
    }
    ((pass as f64) * 100.0 / (total as f64) * 10.0).round() / 10.0
}

fn merge_control_status(current: Option<&str>, next: &str) -> &'static str {
    let cur = match current {
        Some(s) => s,
        None => {
            return match next {
                "fail" => "fail",
                "partial" => "partial",
                "pass" => "pass",
                _ => "unknown",
            };
        }
    };
    if cur == "fail" || next == "fail" {
        "fail"
    } else if cur == "partial" || next == "partial" {
        "partial"
    } else if cur == "unknown" || next == "unknown" {
        "unknown"
    } else {
        "pass"
    }
}

#[derive(Default)]
struct FrameworkTallies {
    total: usize,
    pass: usize,
    fail: usize,
    partial: usize,
    unknown: usize,
}

/// Current posture per framework for a tenant. A control with no finding, or
/// with any unknown finding and no failing one, counts as unknown, never pass.
///
/// Returns the summaries plus total controls and total passing controls.
pub fn compute_frameworks_summary(
    conn: &Connection,
    org_id: &str,
    entity_id: &str,
) -> Result<(Vec<FrameworkSummary>, usize, usize), String> {
    compute_frameworks_summary_filtered(conn, org_id, entity_id, None)
}

/// As above, restricted to `framework_filter` when present
/// (Enterprise per-client framework assignment). Controls and
/// findings outside the client's assigned frameworks are not that
/// client's posture and are excluded entirely.
pub fn compute_frameworks_summary_filtered(
    conn: &Connection,
    org_id: &str,
    entity_id: &str,
    framework_filter: Option<&[String]>,
) -> Result<(Vec<FrameworkSummary>, usize, usize), String> {
    let mut ctrl_stmt = conn
        .prepare("SELECT framework, framework_version, control_id FROM controls ORDER BY framework, control_id")
        .map_err(|e| format!("Failed querying framework controls: {e}"))?;

    let ctrl_rows: Vec<(String, String, String)> = ctrl_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| format!("Failed mapping framework controls: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting framework controls: {e}"))?;
    drop(ctrl_stmt);

    let mut finding_stmt = conn
        .prepare("SELECT framework, control_id, status FROM findings WHERE org_id = ?1 AND entity_id = ?2")
        .map_err(|e| format!("Failed querying framework findings: {e}"))?;
    let f_rows: Vec<(String, String, String)> = finding_stmt
        .query_map(params![org_id, entity_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(|e| format!("Failed mapping framework findings: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting framework findings: {e}"))?;

    let mut control_status: HashMap<(String, String), &'static str> = HashMap::new();
    for (fw, cid, st) in f_rows {
        let prev = control_status.get(&(fw.clone(), cid.clone())).copied();
        control_status.insert((fw, cid), merge_control_status(prev, &st));
    }

    let mut by_fw: BTreeMap<(String, String), FrameworkTallies> = BTreeMap::new();
    for (fw, fw_ver, cid) in ctrl_rows {
        if let Some(allowed) = framework_filter
            && !allowed.iter().any(|a| a == &fw)
        {
            continue;
        }
        let st = control_status
            .get(&(fw.clone(), cid))
            .copied()
            .unwrap_or("unknown");
        let entry = by_fw.entry((fw, fw_ver)).or_default();
        entry.total += 1;
        match st {
            "pass" => entry.pass += 1,
            "fail" => entry.fail += 1,
            "partial" => entry.partial += 1,
            _ => entry.unknown += 1,
        }
    }

    let mut total_controls = 0usize;
    let mut total_pass_controls = 0usize;
    let mut out = Vec::new();
    for ((fw, fw_ver), t) in by_fw {
        total_controls += t.total;
        total_pass_controls += t.pass;
        out.push(FrameworkSummary {
            framework: fw,
            framework_version: fw_ver,
            control_count: t.total,
            pass_count: t.pass,
            fail_count: t.fail,
            partial_count: t.partial,
            unknown_count: t.unknown,
            posture_score: posture_score(t.pass, t.total),
        });
    }
    Ok((out, total_controls, total_pass_controls))
}

/// Stores today's posture for every framework the tenant has controls for.
/// Returns how many framework rows were written.
pub fn record_posture_snapshot(
    conn: &Connection,
    scope: &TenantScope,
    at: DateTime<Utc>,
) -> Result<usize, String> {
    record_posture_snapshot_filtered(conn, scope, at, None)
}

pub fn record_posture_snapshot_filtered(
    conn: &Connection,
    scope: &TenantScope,
    at: DateTime<Utc>,
    framework_filter: Option<&[String]>,
) -> Result<usize, String> {
    let (frameworks, _, _) = compute_frameworks_summary_filtered(
        conn,
        &scope.org_id,
        &scope.entity_id,
        framework_filter,
    )?;
    let date = at.date_naive().format("%Y-%m-%d").to_string();
    let recorded_at = at.to_rfc3339();

    for fw in &frameworks {
        conn.execute(
            "INSERT INTO posture_snapshots (
                id, org_id, entity_id, snapshot_date, framework, framework_version,
                control_count, pass_count, fail_count, partial_count, unknown_count,
                posture_score, recorded_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(org_id, entity_id, framework, framework_version, snapshot_date) DO UPDATE SET
                control_count = excluded.control_count,
                pass_count = excluded.pass_count,
                fail_count = excluded.fail_count,
                partial_count = excluded.partial_count,
                unknown_count = excluded.unknown_count,
                posture_score = excluded.posture_score,
                recorded_at = excluded.recorded_at",
            params![
                Uuid::new_v4().to_string(),
                &scope.org_id,
                &scope.entity_id,
                &date,
                &fw.framework,
                &fw.framework_version,
                fw.control_count as i64,
                fw.pass_count as i64,
                fw.fail_count as i64,
                fw.partial_count as i64,
                fw.unknown_count as i64,
                fw.posture_score,
                &recorded_at,
            ],
        )
        .map_err(|e| format!("Failed storing posture snapshot: {e}"))?;
    }

    // A framework that was removed (pack uninstalled) or re-versioned earlier
    // today must not linger in today's row set.
    let mut stale_stmt = conn
        .prepare(
            "SELECT id, framework, framework_version FROM posture_snapshots
             WHERE org_id = ?1 AND entity_id = ?2 AND snapshot_date = ?3",
        )
        .map_err(|e| format!("Failed reading today's posture snapshots: {e}"))?;
    let todays: Vec<(String, String, String)> = stale_stmt
        .query_map(params![&scope.org_id, &scope.entity_id, &date], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(|e| format!("Failed mapping today's posture snapshots: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting today's posture snapshots: {e}"))?;
    drop(stale_stmt);
    for (id, framework, version) in todays {
        let still_present = frameworks
            .iter()
            .any(|f| f.framework == framework && f.framework_version == version);
        if !still_present {
            conn.execute("DELETE FROM posture_snapshots WHERE id = ?1", params![&id])
                .map_err(|e| format!("Failed pruning stale posture snapshot: {e}"))?;
        }
    }

    Ok(frameworks.len())
}

/// Snapshots between two dates, both inclusive, oldest first. `framework`
/// narrows the result to one framework; `overall` is then that framework only.
pub fn load_posture_history(
    conn: &Connection,
    scope: &TenantScope,
    from: NaiveDate,
    to: NaiveDate,
    framework: Option<&str>,
) -> Result<PostureHistory, String> {
    let from_s = from.format("%Y-%m-%d").to_string();
    let to_s = to.format("%Y-%m-%d").to_string();

    let mut stmt = conn
        .prepare(
            "SELECT snapshot_date, framework, framework_version, control_count, pass_count,
                    fail_count, partial_count, unknown_count, posture_score
             FROM posture_snapshots
             WHERE org_id = ?1 AND entity_id = ?2 AND snapshot_date >= ?3 AND snapshot_date <= ?4
             ORDER BY snapshot_date, framework, framework_version",
        )
        .map_err(|e| format!("Failed querying posture history: {e}"))?;
    let rows: Vec<PostureHistoryPoint> = stmt
        .query_map(
            params![&scope.org_id, &scope.entity_id, &from_s, &to_s],
            |r| {
                Ok(PostureHistoryPoint {
                    date: r.get(0)?,
                    framework: r.get(1)?,
                    framework_version: r.get(2)?,
                    control_count: r.get::<_, i64>(3)?.max(0) as usize,
                    pass_count: r.get::<_, i64>(4)?.max(0) as usize,
                    fail_count: r.get::<_, i64>(5)?.max(0) as usize,
                    partial_count: r.get::<_, i64>(6)?.max(0) as usize,
                    unknown_count: r.get::<_, i64>(7)?.max(0) as usize,
                    posture_score: r.get(8)?,
                })
            },
        )
        .map_err(|e| format!("Failed mapping posture history: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting posture history: {e}"))?;

    let wanted = framework.map(str::trim).filter(|f| !f.is_empty());
    let points: Vec<PostureHistoryPoint> = rows
        .into_iter()
        .filter(|p| wanted.is_none_or(|w| p.framework == w))
        .collect();

    let mut frameworks: Vec<String> = points.iter().map(|p| p.framework.clone()).collect();
    frameworks.sort();
    frameworks.dedup();

    let mut by_date: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for p in &points {
        let entry = by_date.entry(p.date.clone()).or_insert((0, 0));
        entry.0 += p.control_count;
        entry.1 += p.pass_count;
    }
    let overall = by_date
        .into_iter()
        .map(|(date, (total, pass))| OverallPosturePoint {
            date,
            control_count: total,
            pass_count: pass,
            posture_score: posture_score(pass, total),
        })
        .collect();

    Ok(PostureHistory {
        from: from_s,
        to: to_s,
        frameworks,
        points,
        overall,
    })
}
