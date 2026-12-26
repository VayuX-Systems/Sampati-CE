"""ARQ WorkerSettings configuration."""

from __future__ import annotations

from typing import Any

from arq.connections import RedisSettings
from arq.cron import cron

from sampati_ce.config import get_settings
from sampati_ce.core.crypto import CryptoService
from sampati_ce.core.plugin_loader import PluginRegistry, sync_compliance_plugins_to_db
from sampati_ce.db.session import get_session_factory
from sampati_ce.logging import configure_logging, get_logger
from sampati_ce.worker.tasks import (
    collect_plugin_task,
    evaluate_entity_task,
    generate_export_task,
    scheduled_dispatch_task,
)

log = get_logger(__name__)


async def startup(ctx: dict[str, Any]) -> None:
    settings = get_settings()
    configure_logging(settings.log_level)
    registry = PluginRegistry()
    registry.discover_entry_points()
    crypto = CryptoService()
    factory = get_session_factory()
    async with factory() as session, session.begin():
        await sync_compliance_plugins_to_db(session, registry)
    ctx["registry"] = registry
    ctx["crypto"] = crypto
    log.info(
        "arq_worker_started",
        platform_plugins=list(registry.platform_plugins.keys()),
        compliance_plugins=list(registry.compliance_plugins.keys()),
    )


async def shutdown(_ctx: dict[str, Any]) -> None:
    log.info("arq_worker_stopped")


class WorkerSettings:
    functions = [collect_plugin_task, evaluate_entity_task, generate_export_task]
    cron_jobs = [cron(scheduled_dispatch_task, hour={0, 6, 12, 18}, minute=0)]
    on_startup = startup
    on_shutdown = shutdown
    redis_settings = RedisSettings.from_dsn(get_settings().redis_url)
    max_tries = 3
    retry_jobs = True
    job_timeout = 300
