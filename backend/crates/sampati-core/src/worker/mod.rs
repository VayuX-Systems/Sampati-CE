use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{Timelike, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tracing::{info, warn};
use uuid::Uuid;

use crate::core::crypto::KeyRing;
use crate::core::extensions::AppExtensionHooks;
use crate::core::pipeline::collect_for_instance;
use crate::core::plugin_loader::{PluginExecutor, PluginRegistry};
use crate::db::{Database, JobRunRow, TenantScope, now_iso, parse_dt, parse_opt_dt};

pub fn enqueue_collect_job(
    conn: &Connection,
    scope: &TenantScope,
    instance_id: &str,
    idempotency_key: &str,
) -> Result<(JobRunRow, bool), String> {
    let existing: Option<JobRunRow> = conn
        .query_row(
            "SELECT id, job_type, target_id, idempotency_key, status, attempts, result_summary, error_message, started_at, finished_at, created_at
             FROM job_runs WHERE idempotency_key = ?1",
            params![idempotency_key],
            |r| {
                let sum_str: String = r.get(6)?;
                Ok(JobRunRow {
                    id: r.get(0)?,
                    job_type: r.get(1)?,
                    target_id: r.get(2)?,
                    idempotency_key: r.get(3)?,
                    status: r.get(4)?,
                    attempts: r.get(5)?,
                    result_summary: serde_json::from_str(&sum_str).unwrap_or_else(|_| json!({})),
                    error_message: r.get(7)?,
                    started_at: parse_opt_dt(r.get(8)?),
                    finished_at: parse_opt_dt(r.get(9)?),
                    created_at: parse_dt(&r.get::<_, String>(10)?),
                })
            },
        )
        .optional()
        .map_err(|e| format!("Failed checking existing job run: {e}"))?;

    if let Some(row) = existing {
        return Ok((row, false));
    }

    let id = Uuid::new_v4().to_string();
    let now = now_iso();
    conn.execute(
        "INSERT INTO job_runs (id, org_id, entity_id, job_type, target_id, idempotency_key, status, attempts, result_summary, error_message, started_at, finished_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'collect_instance', ?4, ?5, 'queued', 0, '{}', NULL, NULL, NULL, ?6, ?6)",
        params![
            &id,
            &scope.org_id,
            &scope.entity_id,
            instance_id,
            idempotency_key,
            &now
        ],
    )
    .map_err(|e| format!("Failed enqueuing job run: {e}"))?;

    Ok((
        JobRunRow {
            id,
            job_type: "collect_instance".to_string(),
            target_id: Some(instance_id.to_string()),
            idempotency_key: idempotency_key.to_string(),
            status: "queued".to_string(),
            attempts: 0,
            result_summary: json!({}),
            error_message: None,
            started_at: None,
            finished_at: None,
            created_at: parse_dt(&now),
        },
        true,
    ))
}

#[derive(Clone)]
pub struct WorkerContext {
    pub db: Database,
    pub keyring: KeyRing,
    pub registry: Arc<RwLock<PluginRegistry>>,
    pub executor: Arc<dyn PluginExecutor>,
    pub extensions: Arc<dyn AppExtensionHooks>,
    pub notify: Arc<Notify>,
    pub scheduler_enabled: bool,
}

async fn process_next_queued_job(ctx: &WorkerContext) -> bool {
    let claimed: Option<(String, String, String, String)> = {
        let conn = ctx.db.lock();
        let next = conn
            .query_row(
                "SELECT id, org_id, entity_id, target_id FROM job_runs WHERE status = 'queued' ORDER BY created_at ASC LIMIT 1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?)),
            )
            .optional()
            .ok()
            .flatten();

        if let Some((job_id, org_id, entity_id, Some(target_id))) = next {
            let now = now_iso();
            let updated = conn
                .execute(
                    "UPDATE job_runs SET status = 'running', attempts = attempts + 1, started_at = ?1, updated_at = ?1 WHERE id = ?2 AND status = 'queued'",
                    params![&now, &job_id],
                )
                .unwrap_or(0);
            if updated > 0 {
                Some((job_id, org_id, entity_id, target_id))
            } else {
                None
            }
        } else {
            None
        }
    };

    let Some((job_id, org_id, entity_id, target_id)) = claimed else {
        return false;
    };

    let registry_snapshot = crate::sync_util::read_recovering(&ctx.registry).clone();
    let scope = TenantScope { org_id, entity_id };
    let outcome = collect_for_instance(
        &ctx.db,
        &scope,
        &ctx.keyring,
        &registry_snapshot,
        ctx.executor.as_ref(),
        ctx.extensions.as_ref(),
        &target_id,
        "system:worker",
        true,
    )
    .await;

    let now = now_iso();
    let conn = ctx.db.lock();
    match outcome {
        Ok(res) => {
            let summary = serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string());
            let _ = conn.execute(
                "UPDATE job_runs SET status = 'succeeded', result_summary = ?1, finished_at = ?2, updated_at = ?2 WHERE id = ?3",
                params![&summary, &now, &job_id],
            );
            info!(job_id = %job_id, target_id = %target_id, "Background collection job succeeded");
        }
        Err(err) => {
            let _ = conn.execute(
                "UPDATE job_runs SET status = 'failed', error_message = ?1, finished_at = ?2, updated_at = ?2 WHERE id = ?3",
                params![&err, &now, &job_id],
            );
            warn!(job_id = %job_id, target_id = %target_id, error = %err, "Background collection job failed");
        }
    }
    true
}

fn enqueue_scheduled_jobs(ctx: &WorkerContext) {
    let now = Utc::now();
    // 6-hourly UTC schedule aligned slot: hours 0, 6, 12, 18 within first 5 minutes
    if !now.hour().is_multiple_of(6) || now.minute() >= 5 {
        return;
    }
    let slot = now.format("%Y-%m-%d-%H").to_string();
    let conn = ctx.db.lock();
    let mut stmt = match conn.prepare(
        "SELECT id, org_id, entity_id FROM plugin_instances WHERE enabled = 1 AND schedule_cron IS NOT NULL AND schedule_cron != ''",
    ) {
        Ok(s) => s,
        Err(_) => return,
    };
    let rows: Vec<(String, String, String)> =
        match stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))) {
            Ok(iter) => iter.filter_map(Result::ok).collect(),
            Err(_) => return,
        };
    drop(stmt);

    for (instance_id, org_id, entity_id) in rows {
        let key = format!("sched:{instance_id}:{slot}");
        let scope = TenantScope { org_id, entity_id };
        if let Ok((_, created)) = enqueue_collect_job(&conn, &scope, &instance_id, &key)
            && created
        {
            ctx.notify.notify_one();
        }
    }
}

fn prune_expired_revoked_tokens(ctx: &WorkerContext) {
    let conn = ctx.db.lock();
    let now = now_iso();
    let _ = conn.execute(
        "DELETE FROM revoked_tokens WHERE expires_at < ?1",
        params![&now],
    );
    let _ = conn.execute(
        "DELETE FROM user_sessions WHERE expires_at < ?1",
        params![&now],
    );
}

pub fn spawn_background_worker(ctx: WorkerContext) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut sched_interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            while process_next_queued_job(&ctx).await {}
            tokio::select! {
                _ = ctx.notify.notified() => {},
                _ = sched_interval.tick() => {
                    prune_expired_revoked_tokens(&ctx);
                    if ctx.scheduler_enabled {
                        enqueue_scheduled_jobs(&ctx);
                    }
                }
            }
        }
    })
}

pub fn list_job_runs(
    conn: &Connection,
    scope: &TenantScope,
    limit: i64,
) -> Result<Vec<JobRunRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, job_type, target_id, idempotency_key, status, attempts, result_summary, error_message, started_at, finished_at, created_at
             FROM job_runs
             WHERE org_id = ?1 AND entity_id = ?2
             ORDER BY created_at DESC LIMIT ?3",
        )
        .map_err(|e| format!("Failed preparing job runs query: {e}"))?;

    let rows = stmt
        .query_map(
            params![&scope.org_id, &scope.entity_id, limit.clamp(1, 200)],
            |r| {
                let sum_str: String = r.get(6)?;
                Ok(JobRunRow {
                    id: r.get(0)?,
                    job_type: r.get(1)?,
                    target_id: r.get(2)?,
                    idempotency_key: r.get(3)?,
                    status: r.get(4)?,
                    attempts: r.get(5)?,
                    result_summary: serde_json::from_str::<Value>(&sum_str)
                        .unwrap_or_else(|_| json!({})),
                    error_message: r.get(7)?,
                    started_at: parse_opt_dt(r.get(8)?),
                    finished_at: parse_opt_dt(r.get(9)?),
                    created_at: parse_dt(&r.get::<_, String>(10)?),
                })
            },
        )
        .map_err(|e| format!("Failed reading job runs: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed collecting job runs: {e}"))?;
    Ok(rows)
}
