"""JobRun tracking and append-only AuditEvent routes."""

from __future__ import annotations

from fastapi import APIRouter, Depends, Query
from sqlalchemy import desc, select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.api.deps import AuthenticatedUser, get_current_user, get_tenant_session
from sampati_ce.api.schemas import AuditEventResponse, JobRunResponse
from sampati_ce.db.models import AuditEvent, JobRun

router = APIRouter(prefix="/v1", tags=["jobs-and-audit"])


@router.get("/jobs", response_model=list[JobRunResponse])
async def list_jobs(
    limit: int = Query(default=50, ge=1, le=200),
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[JobRunResponse]:
    rows = (
        (
            await session.execute(
                select(JobRun)
                .where(JobRun.org_id == user.org_id, JobRun.entity_id == user.entity_id)
                .order_by(desc(JobRun.created_at))
                .limit(limit)
            )
        )
        .scalars()
        .all()
    )
    return [JobRunResponse.model_validate(r) for r in rows]


@router.get("/audit-events", response_model=list[AuditEventResponse])
async def list_audit_events(
    action: str | None = Query(default=None),
    limit: int = Query(default=100, ge=1, le=500),
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[AuditEventResponse]:
    stmt = select(AuditEvent).where(AuditEvent.org_id == user.org_id)
    if action:
        stmt = stmt.where(AuditEvent.action == action)
    stmt = stmt.order_by(desc(AuditEvent.at)).limit(limit)
    rows = (await session.execute(stmt)).scalars().all()
    return [AuditEventResponse.model_validate(r) for r in rows]
