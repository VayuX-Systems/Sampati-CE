"""Frameworks and synced compliance controls endpoints."""

from __future__ import annotations

from typing import Any

from fastapi import APIRouter, Depends, HTTPException, Query
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.api.deps import AuthenticatedUser, get_current_user, get_tenant_session
from sampati_ce.api.schemas import ControlResponse
from sampati_ce.db.models import Control

router = APIRouter(prefix="/v1", tags=["frameworks"])


@router.get("/frameworks")
async def list_frameworks(
    _user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[dict[str, object]]:
    controls = (await session.execute(select(Control))).scalars().all()
    grouped: dict[str, dict[str, Any]] = {}
    for c in controls:
        entry = grouped.setdefault(
            c.framework,
            {
                "framework": c.framework,
                "framework_version": c.framework_version,
                "plugin_id": c.plugin_id,
                "control_count": 0,
            },
        )
        entry["control_count"] = int(entry["control_count"]) + 1
    return list(grouped.values())


@router.get("/controls", response_model=list[ControlResponse])
async def list_controls(
    framework: str | None = Query(default=None),
    _user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[ControlResponse]:
    stmt = select(Control)
    if framework:
        stmt = stmt.where(Control.framework == framework)
    stmt = stmt.order_by(Control.framework, Control.control_id)
    rows = (await session.execute(stmt)).scalars().all()
    return [ControlResponse.model_validate(r) for r in rows]


@router.get("/controls/{control_id}", response_model=ControlResponse)
async def get_control(
    control_id: str,
    _user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> ControlResponse:
    row = (
        await session.execute(select(Control).where(Control.control_id == control_id))
    ).scalar_one_or_none()
    if row is None:
        raise HTTPException(status_code=404, detail="Control not found")
    return ControlResponse.model_validate(row)
