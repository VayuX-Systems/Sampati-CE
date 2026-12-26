"""CSV and JSON export routes with SHA-256 checksums."""

from __future__ import annotations

from fastapi import APIRouter, Depends, HTTPException, Response, status
from sqlalchemy import desc, select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.api.deps import (
    AuthenticatedUser,
    get_current_user,
    get_tenant_session,
    require_role,
)
from sampati_ce.api.schemas import ExportCreateRequest, ExportResponse
from sampati_ce.core.exporters import create_export
from sampati_ce.core.security import Role
from sampati_ce.db.models import Export

router = APIRouter(prefix="/v1/exports", tags=["exports"])


@router.get("", response_model=list[ExportResponse])
async def list_exports(
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[ExportResponse]:
    rows = (
        (
            await session.execute(
                select(Export)
                .where(Export.org_id == user.org_id, Export.entity_id == user.entity_id)
                .order_by(desc(Export.created_at))
                .limit(100)
            )
        )
        .scalars()
        .all()
    )
    return [ExportResponse.model_validate(r) for r in rows]


@router.post("", response_model=ExportResponse, status_code=status.HTTP_201_CREATED)
async def trigger_export(
    body: ExportCreateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.VIEWER)),
    session: AsyncSession = Depends(get_tenant_session),
) -> ExportResponse:
    row = await create_export(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        created_by=user.email,
        export_format=body.format,
        framework=body.framework,
        status_filter=body.status,
    )
    return ExportResponse.model_validate(row)


@router.get("/{export_id}/download")
async def download_export(
    export_id: str,
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> Response:
    row = (
        await session.execute(
            select(Export).where(
                Export.id == export_id,
                Export.org_id == user.org_id,
                Export.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if row is None:
        raise HTTPException(status_code=404, detail="Export not found")

    media_type = "text/csv; charset=utf-8" if row.format == "csv" else "application/json"
    filename = f"sampati-export-{row.id[:8]}.{row.format}"
    return Response(
        content=row.content,
        media_type=media_type,
        headers={
            "Content-Disposition": f'attachment; filename="{filename}"',
            "X-Sampati-Checksum-SHA256": row.checksum,
        },
    )
