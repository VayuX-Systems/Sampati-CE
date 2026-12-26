"""Findings triage, history, evidence trail, and deterministic re-check routes."""

from __future__ import annotations

from fastapi import APIRouter, Depends, HTTPException, Query
from sqlalchemy import desc, select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.api.deps import (
    AuthenticatedUser,
    get_current_user,
    get_registry,
    get_tenant_session,
    require_role,
)
from sampati_ce.api.schemas import (
    EvidenceResponse,
    FindingDetailResponse,
    FindingHistoryResponse,
    FindingResponse,
    FindingUpdateRequest,
)
from sampati_ce.core.audit import record_audit_event
from sampati_ce.core.pipeline import run_entity_evaluation
from sampati_ce.core.plugin_loader import PluginRegistry
from sampati_ce.core.security import Role
from sampati_ce.db.models import Control, Evidence, Finding, FindingHistory

router = APIRouter(prefix="/v1/findings", tags=["findings"])


@router.get("", response_model=list[FindingResponse])
async def list_findings(
    status_filter: str | None = Query(default=None, alias="status"),
    severity: str | None = Query(default=None),
    framework: str | None = Query(default=None),
    owner_user_id: str | None = Query(default=None),
    search: str | None = Query(default=None),
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[FindingResponse]:
    stmt = select(Finding).where(
        Finding.org_id == user.org_id,
        Finding.entity_id == user.entity_id,
    )
    if status_filter:
        stmt = stmt.where(Finding.status == status_filter)
    if severity:
        stmt = stmt.where(Finding.severity == severity)
    if framework:
        stmt = stmt.where(Finding.framework == framework)
    if owner_user_id:
        stmt = stmt.where(Finding.owner_user_id == owner_user_id)
    stmt = stmt.order_by(Finding.framework, Finding.control_id, Finding.resource_id)
    rows = (await session.execute(stmt)).scalars().all()
    if search:
        needle = search.lower()
        rows = [
            r
            for r in rows
            if needle in r.control_id.lower()
            or needle in r.control_title.lower()
            or needle in r.resource_id.lower()
            or needle in r.reason.lower()
        ]
    return [FindingResponse.model_validate(r) for r in rows]


@router.post("/evaluate")
async def evaluate_all_controls(
    user: AuthenticatedUser = Depends(require_role(Role.EDITOR)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
) -> dict[str, object]:
    """Run deterministic control evaluation across all synced compliance controls."""
    return await run_entity_evaluation(
        session,
        registry,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
    )


@router.get("/{finding_id}", response_model=FindingDetailResponse)
async def get_finding_detail(
    finding_id: str,
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> FindingDetailResponse:
    finding = (
        await session.execute(
            select(Finding).where(
                Finding.id == finding_id,
                Finding.org_id == user.org_id,
                Finding.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if finding is None:
        raise HTTPException(status_code=404, detail="Finding not found")

    history_rows = (
        (
            await session.execute(
                select(FindingHistory)
                .where(
                    FindingHistory.org_id == user.org_id,
                    FindingHistory.entity_id == user.entity_id,
                    FindingHistory.finding_id == finding.id,
                )
                .order_by(desc(FindingHistory.created_at))
            )
        )
        .scalars()
        .all()
    )
    ev_rows: list[Evidence] = []
    if finding.evidence_ids:
        ev_rows = list(
            (
                await session.execute(
                    select(Evidence).where(
                        Evidence.org_id == user.org_id,
                        Evidence.entity_id == user.entity_id,
                        Evidence.id.in_(finding.evidence_ids),
                    )
                )
            )
            .scalars()
            .all()
        )
    ctrl = (
        await session.execute(
            select(Control).where(
                Control.framework == finding.framework,
                Control.framework_version == finding.framework_version,
                Control.control_id == finding.control_id,
            )
        )
    ).scalar_one_or_none()

    base = FindingResponse.model_validate(finding).model_dump()
    return FindingDetailResponse(
        **base,
        history=[FindingHistoryResponse.model_validate(h) for h in history_rows],
        evidence=[EvidenceResponse.model_validate(e) for e in ev_rows],
        citations=ctrl.citations if ctrl else [],
    )


@router.patch("/{finding_id}", response_model=FindingResponse)
async def update_finding(
    finding_id: str,
    body: FindingUpdateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.EDITOR)),
    session: AsyncSession = Depends(get_tenant_session),
) -> FindingResponse:
    finding = (
        await session.execute(
            select(Finding).where(
                Finding.id == finding_id,
                Finding.org_id == user.org_id,
                Finding.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if finding is None:
        raise HTTPException(status_code=404, detail="Finding not found")

    if body.owner_user_id is not None:
        finding.owner_user_id = body.owner_user_id or None
    if body.triage_note is not None:
        finding.triage_note = body.triage_note
    await session.flush()

    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="finding.updated",
        target=finding.id,
        metadata={"owner_user_id": finding.owner_user_id},
    )
    return FindingResponse.model_validate(finding)


@router.post("/{finding_id}/recheck", response_model=FindingDetailResponse)
async def recheck_finding(
    finding_id: str,
    user: AuthenticatedUser = Depends(require_role(Role.EDITOR)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
) -> FindingDetailResponse:
    finding = (
        await session.execute(
            select(Finding).where(
                Finding.id == finding_id,
                Finding.org_id == user.org_id,
                Finding.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if finding is None:
        raise HTTPException(status_code=404, detail="Finding not found")

    await run_entity_evaluation(
        session,
        registry,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        control_id_filter=finding.control_id,
    )
    return await get_finding_detail(finding_id=finding_id, user=user, session=session)
