"""Plugin catalog, instance configuration, health checks, secret rotation, and collection."""

from __future__ import annotations

import uuid
from datetime import UTC, datetime
from typing import Any

from arq import create_pool
from arq.connections import RedisSettings
from fastapi import APIRouter, Depends, HTTPException, Query, status
from sampati_sdk import CollectContext, PluginManifest
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.api.deps import (
    AuthenticatedUser,
    get_crypto,
    get_current_user,
    get_registry,
    get_tenant_session,
    require_role,
)
from sampati_ce.api.schemas import (
    CollectTriggerResponse,
    HealthTestResponse,
    PluginInstanceCreateRequest,
    PluginInstanceResponse,
    PluginInstanceUpdateRequest,
    SecretRotateRequest,
)
from sampati_ce.config import get_settings
from sampati_ce.core.audit import record_audit_event
from sampati_ce.core.crypto import (
    CryptoService,
    load_secrets_map,
    rotate_secret_value,
    store_secret,
)
from sampati_ce.core.pipeline import run_entity_evaluation, run_plugin_collection
from sampati_ce.core.plugin_loader import PluginRegistry, reconcile_compliance_plugins
from sampati_ce.core.security import Role
from sampati_ce.db.models import EncryptedSecret, JobRun, PluginInstance

router = APIRouter(prefix="/v1/plugins", tags=["plugins"])


def _to_response(row: PluginInstance) -> PluginInstanceResponse:
    return PluginInstanceResponse(
        id=row.id,
        org_id=row.org_id,
        entity_id=row.entity_id,
        plugin_id=row.plugin_id,
        plugin_version=row.plugin_version,
        display_name=row.display_name,
        config=row.config or {},
        configured_secret_fields=sorted((row.secret_refs or {}).keys()),
        schedule_cron=row.schedule_cron,
        status=row.status,
        last_error=row.last_error,
        last_health_check_at=row.last_health_check_at,
        last_collected_at=row.last_collected_at,
        enabled=row.enabled,
        created_at=row.created_at,
        updated_at=row.updated_at,
    )


def _split_and_validate_config(
    manifest: PluginManifest,
    config: dict[str, Any],
    secrets_in: dict[str, str],
    *,
    require_secrets: bool,
) -> tuple[dict[str, Any], dict[str, str]]:
    """Validate provided fields against manifest.config_schema and separate secret fields."""
    schema_by_name = {f.name: f for f in manifest.config_schema}
    clean_config: dict[str, Any] = {}
    clean_secrets: dict[str, str] = {}

    for k, v in config.items():
        field_spec = schema_by_name.get(k)
        if field_spec is None:
            raise HTTPException(
                status_code=400, detail=f"Unknown config field '{k}' for plugin '{manifest.id}'"
            )
        if field_spec.secret:
            # Never store secret fields inside plain config JSON
            if v not in (None, ""):
                clean_secrets[k] = str(v)
        else:
            clean_config[k] = v

    for k, v in secrets_in.items():
        field_spec = schema_by_name.get(k)
        if field_spec is None or not field_spec.secret:
            raise HTTPException(
                status_code=400,
                detail=f"Field '{k}' is not declared as secret in manifest '{manifest.id}'",
            )
        if v:
            clean_secrets[k] = str(v)

    for f in manifest.config_schema:
        if f.secret:
            if require_secrets and f.required and f.name not in clean_secrets:
                raise HTTPException(
                    status_code=400,
                    detail=f"Missing required secret field '{f.name}'",
                )
        else:
            if f.name not in clean_config and f.default is not None:
                clean_config[f.name] = f.default
            if f.required and f.name not in clean_config:
                raise HTTPException(
                    status_code=400,
                    detail=f"Missing required config field '{f.name}'",
                )
            if f.name in clean_config and f.options and str(clean_config[f.name]) not in f.options:
                raise HTTPException(
                    status_code=400,
                    detail=f"Invalid value for '{f.name}'; allowed: {f.options}",
                )

    return clean_config, clean_secrets


@router.get("/catalog")
async def get_catalog(
    _user: AuthenticatedUser = Depends(get_current_user),
    registry: PluginRegistry = Depends(get_registry),
) -> dict[str, Any]:
    return {
        "plugins": registry.catalog(),
        "load_errors": registry.load_errors,
    }


@router.post("/sync")
async def sync_plugins_endpoint(
    user: AuthenticatedUser = Depends(require_role(Role.ADMIN)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
) -> dict[str, Any]:
    """Re-scan installed plugin entry points and reconcile/prune compliance controls."""
    registry.discover_entry_points()
    summary = await reconcile_compliance_plugins(session, registry, prune_removed=True)
    result: dict[str, Any] = {
        **summary,
        "platform_plugins": sorted(registry.platform_plugins.keys()),
        "compliance_plugins": sorted(registry.compliance_plugins.keys()),
        "load_errors": registry.load_errors,
    }
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="plugins.reconciled",
        target="registry",
        metadata={
            "synced_controls": summary["synced_controls"],
            "pruned_controls": summary["pruned_controls"],
            "pruned_chunks": summary["pruned_chunks"],
            "platform_count": len(registry.platform_plugins),
            "compliance_count": len(registry.compliance_plugins),
        },
    )
    return result


@router.get("/instances", response_model=list[PluginInstanceResponse])
async def list_instances(
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[PluginInstanceResponse]:
    rows = (
        (
            await session.execute(
                select(PluginInstance)
                .where(
                    PluginInstance.org_id == user.org_id,
                    PluginInstance.entity_id == user.entity_id,
                )
                .order_by(PluginInstance.created_at)
            )
        )
        .scalars()
        .all()
    )
    return [_to_response(r) for r in rows]


@router.post(
    "/instances",
    response_model=PluginInstanceResponse,
    status_code=status.HTTP_201_CREATED,
)
async def create_instance(
    body: PluginInstanceCreateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.ADMIN)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
    crypto: CryptoService = Depends(get_crypto),
) -> PluginInstanceResponse:
    loaded = registry.get_platform(body.plugin_id)
    if loaded is None:
        raise HTTPException(
            status_code=404, detail=f"Platform plugin '{body.plugin_id}' is not installed"
        )
    clean_config, clean_secrets = _split_and_validate_config(
        loaded.manifest, body.config, body.secrets, require_secrets=True
    )

    secret_refs: dict[str, str] = {}
    for field_name, value in clean_secrets.items():
        secret_row = await store_secret(
            session, crypto, org_id=user.org_id, entity_id=user.entity_id, value=value
        )
        secret_refs[field_name] = secret_row.id

    instance = PluginInstance(
        org_id=user.org_id,
        entity_id=user.entity_id,
        plugin_id=loaded.manifest.id,
        plugin_version=loaded.manifest.version,
        display_name=body.display_name,
        config=clean_config,
        secret_refs=secret_refs,
        schedule_cron=body.schedule_cron,
        status="configured",
        enabled=body.enabled,
    )
    session.add(instance)
    await session.flush()

    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="plugin.instance.created",
        target=instance.id,
        metadata={
            "plugin_id": instance.plugin_id,
            "display_name": instance.display_name,
            "secret_fields": sorted(secret_refs.keys()),
        },
    )
    return _to_response(instance)


@router.patch("/instances/{instance_id}", response_model=PluginInstanceResponse)
async def update_instance(
    instance_id: str,
    body: PluginInstanceUpdateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.ADMIN)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
) -> PluginInstanceResponse:
    instance = (
        await session.execute(
            select(PluginInstance).where(
                PluginInstance.id == instance_id,
                PluginInstance.org_id == user.org_id,
                PluginInstance.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if instance is None:
        raise HTTPException(status_code=404, detail="Plugin instance not found")

    if body.display_name is not None:
        instance.display_name = body.display_name
    if body.schedule_cron is not None:
        instance.schedule_cron = body.schedule_cron
    if body.enabled is not None:
        instance.enabled = body.enabled
    if body.config is not None:
        loaded = registry.get_platform(instance.plugin_id)
        if loaded is None:
            raise HTTPException(status_code=400, detail="Plugin no longer installed")
        clean_config, _ = _split_and_validate_config(
            loaded.manifest, body.config, {}, require_secrets=False
        )
        instance.config = clean_config

    await session.flush()
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="plugin.instance.updated",
        target=instance.id,
        metadata={"plugin_id": instance.plugin_id},
    )
    return _to_response(instance)


@router.delete("/instances/{instance_id}", status_code=status.HTTP_204_NO_CONTENT)
async def delete_instance(
    instance_id: str,
    user: AuthenticatedUser = Depends(require_role(Role.ADMIN)),
    session: AsyncSession = Depends(get_tenant_session),
) -> None:
    instance = (
        await session.execute(
            select(PluginInstance).where(
                PluginInstance.id == instance_id,
                PluginInstance.org_id == user.org_id,
                PluginInstance.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if instance is None:
        raise HTTPException(status_code=404, detail="Plugin instance not found")

    secret_ids = list((instance.secret_refs or {}).values())
    deleted_secrets = 0
    if secret_ids:
        secret_rows = (
            (
                await session.execute(
                    select(EncryptedSecret).where(
                        EncryptedSecret.org_id == user.org_id,
                        EncryptedSecret.entity_id == user.entity_id,
                        EncryptedSecret.id.in_(secret_ids),
                    )
                )
            )
            .scalars()
            .all()
        )
        for sec_row in secret_rows:
            await session.delete(sec_row)
            deleted_secrets += 1

    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="plugin.instance.deleted",
        target=instance.id,
        metadata={
            "plugin_id": instance.plugin_id,
            "deleted_secret_count": deleted_secrets,
        },
    )
    await session.delete(instance)


@router.post("/instances/{instance_id}/rotate-secret", response_model=PluginInstanceResponse)
async def rotate_instance_secret(
    instance_id: str,
    body: SecretRotateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.ADMIN)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
    crypto: CryptoService = Depends(get_crypto),
) -> PluginInstanceResponse:
    instance = (
        await session.execute(
            select(PluginInstance).where(
                PluginInstance.id == instance_id,
                PluginInstance.org_id == user.org_id,
                PluginInstance.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if instance is None:
        raise HTTPException(status_code=404, detail="Plugin instance not found")
    loaded = registry.get_platform(instance.plugin_id)
    if loaded is None:
        raise HTTPException(status_code=400, detail="Plugin not installed")

    declared_secret = any(
        f.name == body.field_name and f.secret for f in loaded.manifest.config_schema
    )
    if not declared_secret:
        raise HTTPException(status_code=400, detail=f"'{body.field_name}' is not a secret field")

    refs = dict(instance.secret_refs or {})
    if body.field_name in refs:
        await rotate_secret_value(
            session,
            crypto,
            org_id=user.org_id,
            entity_id=user.entity_id,
            secret_id=refs[body.field_name],
            new_value=body.new_value,
        )
    else:
        row = await store_secret(
            session, crypto, org_id=user.org_id, entity_id=user.entity_id, value=body.new_value
        )
        refs[body.field_name] = row.id
        instance.secret_refs = refs

    await session.flush()
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="plugin.secret.rotated",
        target=instance.id,
        metadata={"field_name": body.field_name},
    )
    return _to_response(instance)


@router.post("/instances/{instance_id}/test", response_model=HealthTestResponse)
async def test_instance_health(
    instance_id: str,
    user: AuthenticatedUser = Depends(require_role(Role.EDITOR)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
    crypto: CryptoService = Depends(get_crypto),
) -> HealthTestResponse:
    instance = (
        await session.execute(
            select(PluginInstance).where(
                PluginInstance.id == instance_id,
                PluginInstance.org_id == user.org_id,
                PluginInstance.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if instance is None:
        raise HTTPException(status_code=404, detail="Plugin instance not found")
    loaded = registry.get_platform(instance.plugin_id)
    if loaded is None:
        raise HTTPException(status_code=400, detail="Plugin not installed")

    secrets_map = await load_secrets_map(
        session,
        crypto,
        org_id=user.org_id,
        entity_id=user.entity_id,
        secret_refs=instance.secret_refs or {},
    )
    ctx = CollectContext(
        instance_id=instance.id,
        org_id=user.org_id,
        entity_id=user.entity_id,
        config=instance.config or {},
        secrets=secrets_map,
    )
    result = await loaded.plugin.health_check(ctx)
    instance.last_health_check_at = datetime.now(UTC)
    instance.status = "healthy" if result.ok else "error"
    instance.last_error = None if result.ok else result.message
    await session.flush()

    return HealthTestResponse(ok=result.ok, message=result.message, details=result.details)


@router.post("/instances/{instance_id}/collect", response_model=CollectTriggerResponse)
async def trigger_collection(
    instance_id: str,
    mode: str = Query(default="auto", pattern="^(auto|sync|queue)$"),
    user: AuthenticatedUser = Depends(require_role(Role.EDITOR)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
    crypto: CryptoService = Depends(get_crypto),
) -> CollectTriggerResponse:
    instance = (
        await session.execute(
            select(PluginInstance).where(
                PluginInstance.id == instance_id,
                PluginInstance.org_id == user.org_id,
                PluginInstance.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if instance is None:
        raise HTTPException(status_code=404, detail="Plugin instance not found")

    settings = get_settings()
    idem_key = f"collect:{instance.id}:{uuid.uuid4().hex[:12]}"
    job = JobRun(
        org_id=user.org_id,
        entity_id=user.entity_id,
        job_type="collect_and_evaluate",
        target_id=instance.id,
        idempotency_key=idem_key,
        status="queued",
    )
    session.add(job)
    await session.flush()

    use_queue = mode == "queue" or (mode == "auto" and settings.queue_enabled)
    if use_queue:
        pool = await create_pool(RedisSettings.from_dsn(settings.redis_url))
        try:
            await pool.enqueue_job(
                "collect_plugin_task",
                org_id=user.org_id,
                entity_id=user.entity_id,
                instance_id=instance.id,
                job_run_id=job.id,
                actor=user.email,
                trigger_evaluation=True,
                _job_id=idem_key,
            )
        finally:
            await pool.aclose()
        return CollectTriggerResponse(job_run_id=job.id, status="queued", mode="queue", summary={})

    job.status = "running"
    job.attempts = 1
    job.started_at = datetime.now(UTC)
    await session.flush()

    collect_summary = await run_plugin_collection(
        session,
        registry,
        crypto,
        org_id=user.org_id,
        entity_id=user.entity_id,
        instance_id=instance.id,
        actor=user.email,
    )
    eval_summary = await run_entity_evaluation(
        session,
        registry,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
    )
    summary = {"collection": collect_summary, "evaluation": eval_summary}
    job.status = "succeeded" if collect_summary["status"] == "complete" else "partial"
    job.result_summary = summary
    job.finished_at = datetime.now(UTC)
    await session.flush()

    return CollectTriggerResponse(
        job_run_id=job.id, status=job.status, mode="sync", summary=summary
    )
