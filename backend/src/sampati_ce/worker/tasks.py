"""ARQ background worker tasks with durable PostgreSQL JobRun tracking."""

from __future__ import annotations

from datetime import UTC, datetime
from typing import Any

from sqlalchemy import select

from sampati_ce.config import get_settings
from sampati_ce.core.crypto import CryptoService
from sampati_ce.core.exporters import create_export
from sampati_ce.core.pipeline import run_entity_evaluation, run_plugin_collection
from sampati_ce.core.plugin_loader import PluginRegistry
from sampati_ce.db.models import JobRun, PluginInstance
from sampati_ce.db.session import tenant_session
from sampati_ce.logging import get_logger

log = get_logger(__name__)


async def _mark_job(
    org_id: str,
    entity_id: str,
    job_run_id: str | None,
    *,
    status: str,
    summary: dict[str, Any] | None = None,
    error: str | None = None,
) -> None:
    if not job_run_id:
        return
    async with tenant_session(org_id=org_id, entity_id=entity_id) as session:
        job = (
            await session.execute(select(JobRun).where(JobRun.id == job_run_id))
        ).scalar_one_or_none()
        if job is None:
            return
        now = datetime.now(UTC)
        job.status = status
        if status == "running":
            job.attempts += 1
            job.started_at = now
        elif status in ("succeeded", "partial", "failed"):
            job.finished_at = now
        if summary is not None:
            job.result_summary = summary
        if error is not None:
            job.error_message = error


async def collect_plugin_task(
    ctx: dict[str, Any],
    *,
    org_id: str,
    entity_id: str,
    instance_id: str,
    job_run_id: str | None = None,
    actor: str = "worker",
    trigger_evaluation: bool = True,
) -> dict[str, Any]:
    """ARQ task: collect evidence from one PluginInstance and optionally re-evaluate entity."""
    registry: PluginRegistry = ctx["registry"]
    crypto: CryptoService = ctx["crypto"]

    await _mark_job(org_id, entity_id, job_run_id, status="running")
    try:
        async with tenant_session(org_id=org_id, entity_id=entity_id) as session:
            collect_result = await run_plugin_collection(
                session,
                registry,
                crypto,
                org_id=org_id,
                entity_id=entity_id,
                instance_id=instance_id,
                actor=actor,
            )
            eval_result: dict[str, Any] | None = None
            if trigger_evaluation:
                eval_result = await run_entity_evaluation(
                    session,
                    registry,
                    org_id=org_id,
                    entity_id=entity_id,
                    actor=actor,
                )
        summary = {"collection": collect_result, "evaluation": eval_result}
        final_status = "succeeded" if collect_result["status"] == "complete" else "partial"
        await _mark_job(org_id, entity_id, job_run_id, status=final_status, summary=summary)
        return summary
    except Exception as exc:
        log.error("collect_plugin_task_failed", instance_id=instance_id, error=str(exc))
        await _mark_job(org_id, entity_id, job_run_id, status="failed", error=str(exc))
        raise


async def evaluate_entity_task(
    ctx: dict[str, Any],
    *,
    org_id: str,
    entity_id: str,
    job_run_id: str | None = None,
    actor: str = "worker",
    control_id_filter: str | None = None,
) -> dict[str, Any]:
    """ARQ task: evaluate compliance controls deterministically for an entity."""
    registry: PluginRegistry = ctx["registry"]
    await _mark_job(org_id, entity_id, job_run_id, status="running")
    try:
        async with tenant_session(org_id=org_id, entity_id=entity_id) as session:
            summary = await run_entity_evaluation(
                session,
                registry,
                org_id=org_id,
                entity_id=entity_id,
                actor=actor,
                control_id_filter=control_id_filter,
            )
        await _mark_job(org_id, entity_id, job_run_id, status="succeeded", summary=summary)
        return summary
    except Exception as exc:
        log.error("evaluate_entity_task_failed", entity_id=entity_id, error=str(exc))
        await _mark_job(org_id, entity_id, job_run_id, status="failed", error=str(exc))
        raise


async def generate_export_task(
    ctx: dict[str, Any],
    *,
    org_id: str,
    entity_id: str,
    created_by: str,
    export_format: str,
    framework: str | None = None,
    status_filter: str | None = None,
    job_run_id: str | None = None,
) -> dict[str, Any]:
    """ARQ task: generate a CSV/JSON export with SHA-256 checksum."""
    await _mark_job(org_id, entity_id, job_run_id, status="running")
    try:
        async with tenant_session(org_id=org_id, entity_id=entity_id) as session:
            exp = await create_export(
                session,
                org_id=org_id,
                entity_id=entity_id,
                created_by=created_by,
                export_format=export_format,
                framework=framework,
                status_filter=status_filter,
            )
            summary = {"export_id": exp.id, "checksum": exp.checksum, "row_count": exp.row_count}
        await _mark_job(org_id, entity_id, job_run_id, status="succeeded", summary=summary)
        return summary
    except Exception as exc:
        await _mark_job(org_id, entity_id, job_run_id, status="failed", error=str(exc))
        raise


async def scheduled_dispatch_task(ctx: dict[str, Any]) -> dict[str, Any]:
    """Cron entrypoint: enqueue collection for all enabled plugin instances."""
    redis = ctx.get("redis")
    if redis is None:
        return {"enqueued": 0}
    from sqlalchemy import text

    from sampati_ce.db.models import Entity
    from sampati_ce.db.session import get_session_factory

    settings = get_settings()
    enqueued = 0
    factory = get_session_factory()
    async with factory() as session:
        if session.get_bind().dialect.name == "postgresql":
            entity_pairs = [
                (str(r[0]), str(r[1]))
                for r in (
                    await session.execute(
                        text("SELECT org_id, entity_id FROM sampati_list_active_entities()")
                    )
                ).all()
            ]
        else:
            entity_pairs = [
                (ent.org_id, ent.id)
                for ent in (await session.execute(select(Entity))).scalars().all()
            ]

    for org_id, ent_id in entity_pairs:
        async with tenant_session(org_id=org_id, entity_id=ent_id) as t_session:
            instances = (
                (
                    await t_session.execute(
                        select(PluginInstance).where(
                            PluginInstance.enabled.is_(True),
                            PluginInstance.org_id == org_id,
                            PluginInstance.entity_id == ent_id,
                        )
                    )
                )
                .scalars()
                .all()
            )
            for inst in instances:
                bucket = datetime.now(UTC).strftime("%Y%m%d%H")
                await redis.enqueue_job(
                    "collect_plugin_task",
                    org_id=inst.org_id,
                    entity_id=inst.entity_id,
                    instance_id=inst.id,
                    actor="scheduler",
                    trigger_evaluation=True,
                    _job_id=f"sched:{inst.id}:{bucket}",
                )
                enqueued += 1
    log.info("scheduled_dispatch_done", enqueued=enqueued, cron=settings.default_schedule_cron)
    return {"enqueued": enqueued}
