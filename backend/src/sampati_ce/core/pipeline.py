"""End-to-end collection, normalization, and deterministic control evaluation pipeline."""

from __future__ import annotations

from datetime import UTC, datetime
from typing import Any

from sampati_sdk import (
    CollectContext,
    CollectionStatus,
    ControlDefinition,
    EvidenceRecord,
)
from sqlalchemy import desc, select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.core.audit import record_audit_event
from sampati_ce.core.crypto import CryptoService, load_secrets_map
from sampati_ce.core.normalizer import persist_normalized_evidence
from sampati_ce.core.plugin_loader import PluginRegistry
from sampati_ce.core.rule_evaluator import evaluate_control
from sampati_ce.db.models import (
    Control,
    Evidence,
    Finding,
    FindingHistory,
    ManualEvidenceUpload,
    PluginInstance,
)
from sampati_ce.logging import get_logger
from sampati_ce.telemetry import metrics

log = get_logger(__name__)


async def run_plugin_collection(
    session: AsyncSession,
    registry: PluginRegistry,
    crypto: CryptoService,
    *,
    org_id: str,
    entity_id: str,
    instance_id: str,
    actor: str = "system",
) -> dict[str, Any]:
    """Execute one platform plugin collection safely and persist immutable evidence."""
    stmt = select(PluginInstance).where(
        PluginInstance.id == instance_id,
        PluginInstance.org_id == org_id,
        PluginInstance.entity_id == entity_id,
    )
    instance = (await session.execute(stmt)).scalar_one_or_none()
    if instance is None:
        raise LookupError(f"PluginInstance '{instance_id}' not found")

    loaded = registry.get_platform(instance.plugin_id)
    if loaded is None:
        instance.status = "error"
        instance.last_error = f"Plugin '{instance.plugin_id}' is not installed"
        await session.flush()
        raise RuntimeError(instance.last_error)

    secrets_map = await load_secrets_map(
        session,
        crypto,
        org_id=org_id,
        entity_id=entity_id,
        secret_refs=instance.secret_refs or {},
    )
    ctx = CollectContext(
        instance_id=instance.id,
        org_id=org_id,
        entity_id=entity_id,
        config=instance.config or {},
        secrets=secrets_map,
    )

    now = datetime.now(UTC)
    try:
        batch = await loaded.plugin.collect(ctx)
    except Exception as exc:
        err_msg = str(exc)
        instance.status = "error"
        instance.last_error = err_msg
        await record_audit_event(
            session,
            org_id=org_id,
            entity_id=entity_id,
            actor=actor,
            action="plugin.collect.failed",
            target=instance.id,
            metadata={"plugin_id": instance.plugin_id, "error": err_msg},
        )
        metrics.inc("sampati_collection_runs_total", plugin_id=instance.plugin_id, status="error")
        await session.flush()
        raise

    persisted = await persist_normalized_evidence(
        session,
        org_id=org_id,
        entity_id=entity_id,
        plugin_instance_id=instance.id,
        records=batch.records,
        known_secrets=secrets_map.values(),
    )

    instance.last_collected_at = now
    if batch.status == CollectionStatus.COMPLETE and not batch.errors:
        instance.status = "healthy"
        instance.last_error = None
    elif batch.status == CollectionStatus.PARTIAL or batch.errors:
        instance.status = "degraded"
        instance.last_error = "; ".join(batch.errors)[:1000] if batch.errors else "Partial data"
    else:
        instance.status = "error"
        instance.last_error = "; ".join(batch.errors)[:1000] if batch.errors else "Collection error"

    await record_audit_event(
        session,
        org_id=org_id,
        entity_id=entity_id,
        actor=actor,
        action="plugin.collect.completed",
        target=instance.id,
        metadata={
            "plugin_id": instance.plugin_id,
            "status": batch.status.value,
            "records_collected": len(persisted),
            "errors": batch.errors,
        },
    )
    metrics.inc(
        "sampati_collection_runs_total",
        plugin_id=instance.plugin_id,
        status=batch.status.value,
    )
    await session.flush()
    return {
        "instance_id": instance.id,
        "plugin_id": instance.plugin_id,
        "status": batch.status.value,
        "records_collected": len(persisted),
        "errors": batch.errors,
    }


async def _load_latest_evidence_map(
    session: AsyncSession, *, org_id: str, entity_id: str
) -> dict[str, list[tuple[str, EvidenceRecord]]]:
    """Return latest immutable evidence row per (evidence_type, resource_id)."""
    stmt = (
        select(Evidence)
        .where(Evidence.org_id == org_id, Evidence.entity_id == entity_id)
        .order_by(desc(Evidence.collected_at), desc(Evidence.created_at))
    )
    rows = (await session.execute(stmt)).scalars().all()
    seen: set[tuple[str, str]] = set()
    grouped: dict[str, list[tuple[str, EvidenceRecord]]] = {}
    for row in rows:
        key = (row.evidence_type, row.resource_id)
        if key in seen:
            continue
        seen.add(key)
        rec = EvidenceRecord(
            schema_version=row.schema_version,
            evidence_type=row.evidence_type,
            resource_id=row.resource_id,
            resource_name=row.resource_name,
            source_plugin_id=row.source_plugin_id,
            collection_status=CollectionStatus(row.collection_status),
            collected_at=row.collected_at,
            raw=row.raw,
            normalized=row.normalized,
            collection_error=row.collection_error,
            content_hash=row.content_hash,
        )
        grouped.setdefault(row.evidence_type, []).append((row.id, rec))
    return grouped


async def _load_manual_uploads_map(
    session: AsyncSession, *, org_id: str, entity_id: str
) -> dict[str, list[tuple[str, datetime | None]]]:
    stmt = select(ManualEvidenceUpload).where(
        ManualEvidenceUpload.org_id == org_id,
        ManualEvidenceUpload.entity_id == entity_id,
    )
    grouped: dict[str, list[tuple[str, datetime | None]]] = {}
    for row in (await session.execute(stmt)).scalars().all():
        grouped.setdefault(row.control_id, []).append((row.id, row.expires_at))
    return grouped


async def run_entity_evaluation(
    session: AsyncSession,
    registry: PluginRegistry,
    *,
    org_id: str,
    entity_id: str,
    actor: str = "system",
    control_id_filter: str | None = None,
) -> dict[str, Any]:
    """Evaluate all synced compliance controls deterministically and persist findings/history."""
    stmt = select(Control)
    if control_id_filter:
        stmt = stmt.where(Control.control_id == control_id_filter)
    controls = (await session.execute(stmt)).scalars().all()

    evidence_map = await _load_latest_evidence_map(session, org_id=org_id, entity_id=entity_id)
    manual_map = await _load_manual_uploads_map(session, org_id=org_id, entity_id=entity_id)
    now = datetime.now(UTC)

    counts = {"pass": 0, "fail": 0, "partial": 0, "unknown": 0}
    evaluated_controls = 0

    for row in controls:
        ctrl_def = ControlDefinition.model_validate(
            {
                "schema_version": "1.0.0",
                "control_id": row.control_id,
                "framework": row.framework,
                "framework_version": row.framework_version,
                "title": row.title,
                "description": row.description,
                "category": row.category,
                "severity": row.severity,
                "requires": row.requires,
                "max_evidence_age_hours": row.max_evidence_age_hours,
                "rule": row.rule,
                "manual_evidence": row.manual_evidence,
                "citations": row.citations,
                "remediation": row.remediation,
                "owner_role_hint": row.owner_role_hint,
            }
        )
        comp = registry.get_compliance_for_framework(ctrl_def.framework)
        check_fns = comp.check_functions if comp else {}

        results = evaluate_control(
            ctrl_def,
            evidence_map,
            manual_uploads=manual_map.get(ctrl_def.control_id, []),
            check_functions=check_fns,
            now=now,
        )
        evaluated_controls += 1

        for res in results:
            status_val = res.status.value
            counts[status_val] = counts.get(status_val, 0) + 1

            f_stmt = select(Finding).where(
                Finding.org_id == org_id,
                Finding.entity_id == entity_id,
                Finding.framework == ctrl_def.framework,
                Finding.control_id == ctrl_def.control_id,
                Finding.resource_id == res.resource_id,
            )
            existing = (await session.execute(f_stmt)).scalar_one_or_none()
            if existing is None:
                finding = Finding(
                    org_id=org_id,
                    entity_id=entity_id,
                    framework=ctrl_def.framework,
                    framework_version=ctrl_def.framework_version,
                    control_id=ctrl_def.control_id,
                    control_title=ctrl_def.title,
                    severity=ctrl_def.severity.value,
                    resource_id=res.resource_id,
                    status=status_val,
                    reason=res.reason,
                    remediation=ctrl_def.remediation,
                    evidence_ids=res.evidence_ids,
                    details=res.details,
                    first_seen=now,
                    last_seen=now,
                )
                session.add(finding)
                await session.flush()
                session.add(
                    FindingHistory(
                        org_id=org_id,
                        entity_id=entity_id,
                        finding_id=finding.id,
                        previous_status=None,
                        new_status=status_val,
                        reason=res.reason,
                        evidence_ids=res.evidence_ids,
                        actor_id=actor,
                    )
                )
            else:
                prev_status = existing.status
                existing.framework_version = ctrl_def.framework_version
                existing.control_title = ctrl_def.title
                existing.severity = ctrl_def.severity.value
                existing.status = status_val
                existing.reason = res.reason
                existing.remediation = ctrl_def.remediation
                existing.evidence_ids = res.evidence_ids
                existing.details = res.details
                existing.last_seen = now
                if prev_status != status_val:
                    session.add(
                        FindingHistory(
                            org_id=org_id,
                            entity_id=entity_id,
                            finding_id=existing.id,
                            previous_status=prev_status,
                            new_status=status_val,
                            reason=res.reason,
                            evidence_ids=res.evidence_ids,
                            actor_id=actor,
                        )
                    )

    await record_audit_event(
        session,
        org_id=org_id,
        entity_id=entity_id,
        actor=actor,
        action="evaluation.completed",
        target=entity_id,
        metadata={
            "evaluated_controls": evaluated_controls,
            "control_filter": control_id_filter,
            "counts": counts,
        },
    )
    metrics.inc("sampati_evaluation_runs_total", status="completed")
    await session.flush()
    return {"evaluated_controls": evaluated_controls, "counts": counts}
