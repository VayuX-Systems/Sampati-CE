"""Tests for ARQ worker task functions and durable JobRun state tracking."""

from __future__ import annotations

import pytest
from sqlalchemy import select

from sampati_ce.config import get_settings
from sampati_ce.core.crypto import CryptoService, store_secret
from sampati_ce.core.plugin_loader import PluginRegistry
from sampati_ce.db.models import Entity, JobRun, Organization, PluginInstance
from sampati_ce.db.session import get_session_factory
from sampati_ce.worker.tasks import (
    collect_plugin_task,
    evaluate_entity_task,
    generate_export_task,
)


async def test_worker_tasks_update_job_runs_durably(
    db_ready: str, test_registry: PluginRegistry
) -> None:
    crypto = CryptoService(get_settings().encryption_key_list)
    factory = get_session_factory()

    async with factory() as session, session.begin():
        org = Organization(name="Worker Org", slug="worker-org")
        session.add(org)
        await session.flush()
        ent = Entity(org_id=org.id, name="Worker Ent", slug="worker-ent")
        session.add(ent)
        await session.flush()
        sec = await store_secret(
            session, crypto, org_id=org.id, entity_id=ent.id, value="tok_worker_secret"
        )
        inst = PluginInstance(
            org_id=org.id,
            entity_id=ent.id,
            plugin_id="ref.mock_platform",
            plugin_version="0.1.0",
            display_name="Worker Fixture",
            config={"org_slug": "worker-co", "api_mode": "mixed"},
            secret_refs={"api_token": sec.id},
        )
        session.add(inst)
        await session.flush()
        j_col = JobRun(
            org_id=org.id,
            entity_id=ent.id,
            job_type="collect",
            target_id=inst.id,
            idempotency_key="w-col-1",
        )
        j_eval = JobRun(
            org_id=org.id,
            entity_id=ent.id,
            job_type="evaluate",
            idempotency_key="w-eval-1",
        )
        j_exp = JobRun(
            org_id=org.id,
            entity_id=ent.id,
            job_type="export",
            idempotency_key="w-exp-1",
        )
        session.add_all([j_col, j_eval, j_exp])
        await session.flush()
        org_id, ent_id, inst_id = org.id, ent.id, inst.id
        j_col_id, j_eval_id, j_exp_id = j_col.id, j_eval.id, j_exp.id

    ctx = {"registry": test_registry, "crypto": crypto}

    col_res = await collect_plugin_task(
        ctx, org_id=org_id, entity_id=ent_id, instance_id=inst_id, job_run_id=j_col_id
    )
    assert col_res["collection"]["records_collected"] == 5

    eval_res = await evaluate_entity_task(
        ctx, org_id=org_id, entity_id=ent_id, job_run_id=j_eval_id
    )
    assert eval_res["evaluated_controls"] == 4

    exp_res = await generate_export_task(
        ctx,
        org_id=org_id,
        entity_id=ent_id,
        created_by="worker@test.in",
        export_format="csv",
        job_run_id=j_exp_id,
    )
    assert len(exp_res["checksum"]) == 64

    # Failure path marks JobRun failed explicitly
    with pytest.raises(LookupError):
        await collect_plugin_task(
            ctx,
            org_id=org_id,
            entity_id=ent_id,
            instance_id="missing-id",
            job_run_id=j_col_id,
        )

    async with factory() as session:
        rows = {r.id: r.status for r in (await session.execute(select(JobRun))).scalars().all()}
    assert rows[j_eval_id] == "succeeded"
    assert rows[j_exp_id] == "succeeded"
    assert rows[j_col_id] == "failed"
