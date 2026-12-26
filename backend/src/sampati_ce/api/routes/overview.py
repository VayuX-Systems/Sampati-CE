"""Overview posture score and summary endpoint."""

from __future__ import annotations

from collections import defaultdict

from fastapi import APIRouter, Depends
from sqlalchemy import desc, select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.api.deps import AuthenticatedUser, get_current_user, get_tenant_session
from sampati_ce.api.schemas import AuditEventResponse, FrameworkSummary, OverviewResponse
from sampati_ce.db.models import AuditEvent, Control, Entity, Finding, Organization, PluginInstance

router = APIRouter(prefix="/v1", tags=["overview"])


@router.get("/overview", response_model=OverviewResponse)
async def get_overview(
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> OverviewResponse:
    org = (
        await session.execute(select(Organization).where(Organization.id == user.org_id))
    ).scalar_one()
    entity = (
        await session.execute(
            select(Entity).where(Entity.id == user.entity_id, Entity.org_id == user.org_id)
        )
    ).scalar_one()

    controls = (await session.execute(select(Control))).scalars().all()
    findings = (
        (
            await session.execute(
                select(Finding).where(
                    Finding.org_id == user.org_id, Finding.entity_id == user.entity_id
                )
            )
        )
        .scalars()
        .all()
    )
    instances = (
        (
            await session.execute(
                select(PluginInstance).where(
                    PluginInstance.org_id == user.org_id,
                    PluginInstance.entity_id == user.entity_id,
                )
            )
        )
        .scalars()
        .all()
    )
    recent_audit = (
        (
            await session.execute(
                select(AuditEvent)
                .where(AuditEvent.org_id == user.org_id)
                .order_by(desc(AuditEvent.at))
                .limit(10)
            )
        )
        .scalars()
        .all()
    )

    status_counts = {"pass": 0, "fail": 0, "partial": 0, "unknown": 0}
    severity_counts = {"critical": 0, "high": 0, "medium": 0, "low": 0}
    for f in findings:
        status_counts[f.status] = status_counts.get(f.status, 0) + 1
        if f.status in ("fail", "partial", "unknown"):
            severity_counts[f.severity] = severity_counts.get(f.severity, 0) + 1

    # Compute posture score per framework: share of unique controls where ALL findings pass
    fw_controls: dict[str, set[str]] = defaultdict(set)
    fw_versions: dict[str, str] = {}
    for c in controls:
        fw_controls[c.framework].add(c.control_id)
        fw_versions[c.framework] = c.framework_version

    fw_ctrl_statuses: dict[str, dict[str, list[str]]] = defaultdict(lambda: defaultdict(list))
    for f in findings:
        fw_ctrl_statuses[f.framework][f.control_id].append(f.status)

    frameworks: list[FrameworkSummary] = []
    total_controls = 0
    total_passing_controls = 0
    for fw, ctrl_ids in sorted(fw_controls.items()):
        p = fl = pt = unk = 0
        for cid in ctrl_ids:
            statuses = fw_ctrl_statuses[fw].get(cid, [])
            if not statuses or "unknown" in statuses:
                unk += 1
            elif "fail" in statuses:
                fl += 1
            elif "partial" in statuses:
                pt += 1
            elif all(s == "pass" for s in statuses):
                p += 1
            else:
                unk += 1
        count = len(ctrl_ids)
        score = round((p / count) * 100.0, 1) if count else 0.0
        total_controls += count
        total_passing_controls += p
        frameworks.append(
            FrameworkSummary(
                framework=fw,
                framework_version=fw_versions[fw],
                control_count=count,
                pass_count=p,
                fail_count=fl,
                partial_count=pt,
                unknown_count=unk,
                posture_score=score,
            )
        )

    overall_score = (
        round((total_passing_controls / total_controls) * 100.0, 1) if total_controls else 0.0
    )

    plugin_counts = {"total": len(instances), "healthy": 0, "degraded": 0, "error": 0}
    for inst in instances:
        if inst.status in plugin_counts:
            plugin_counts[inst.status] += 1

    return OverviewResponse(
        organization_name=org.name,
        entity_name=entity.name,
        edition="community",
        overall_posture_score=overall_score,
        total_controls=total_controls,
        total_findings=len(findings),
        status_counts=status_counts,
        severity_counts=severity_counts,
        plugin_counts=plugin_counts,
        frameworks=frameworks,
        recent_audit_events=[AuditEventResponse.model_validate(a) for a in recent_audit],
    )
