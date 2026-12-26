"""Immutable evidence explorer, manual-evidence attestations, and real blob uploads."""

from __future__ import annotations

import hashlib
from datetime import datetime

from fastapi import (
    APIRouter,
    Depends,
    File,
    Form,
    HTTPException,
    Query,
    Response,
    UploadFile,
    status,
)
from sqlalchemy import desc, select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.api.deps import (
    AuthenticatedUser,
    get_current_user,
    get_registry,
    get_storage,
    get_tenant_session,
    require_role,
)
from sampati_ce.api.schemas import (
    EvidenceResponse,
    ManualEvidenceCreateRequest,
    ManualEvidenceResponse,
)
from sampati_ce.config import get_settings
from sampati_ce.core.audit import record_audit_event
from sampati_ce.core.pipeline import run_entity_evaluation
from sampati_ce.core.plugin_loader import PluginRegistry
from sampati_ce.core.security import Role
from sampati_ce.core.storage import StorageBackend, StorageError
from sampati_ce.db.models import Control, Evidence, ManualEvidenceUpload

router = APIRouter(prefix="/v1/evidence", tags=["evidence"])


@router.get("", response_model=list[EvidenceResponse])
async def list_evidence(
    evidence_type: str | None = Query(default=None),
    resource_id: str | None = Query(default=None),
    limit: int = Query(default=100, ge=1, le=500),
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[EvidenceResponse]:
    stmt = select(Evidence).where(
        Evidence.org_id == user.org_id,
        Evidence.entity_id == user.entity_id,
    )
    if evidence_type:
        stmt = stmt.where(Evidence.evidence_type == evidence_type)
    if resource_id:
        stmt = stmt.where(Evidence.resource_id == resource_id)
    stmt = stmt.order_by(desc(Evidence.collected_at)).limit(limit)
    rows = (await session.execute(stmt)).scalars().all()
    return [EvidenceResponse.model_validate(r) for r in rows]


@router.get("/manual", response_model=list[ManualEvidenceResponse])
async def list_manual_evidence(
    control_id: str | None = Query(default=None),
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[ManualEvidenceResponse]:
    stmt = select(ManualEvidenceUpload).where(
        ManualEvidenceUpload.org_id == user.org_id,
        ManualEvidenceUpload.entity_id == user.entity_id,
    )
    if control_id:
        stmt = stmt.where(ManualEvidenceUpload.control_id == control_id)
    stmt = stmt.order_by(desc(ManualEvidenceUpload.created_at))
    rows = (await session.execute(stmt)).scalars().all()
    return [ManualEvidenceResponse.model_validate(r) for r in rows]


@router.post(
    "/manual",
    response_model=ManualEvidenceResponse,
    status_code=status.HTTP_201_CREATED,
)
async def create_manual_evidence(
    body: ManualEvidenceCreateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.EDITOR)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
) -> ManualEvidenceResponse:
    ctrl = (
        await session.execute(select(Control).where(Control.control_id == body.control_id))
    ).scalar_one_or_none()
    if ctrl is None:
        raise HTTPException(status_code=404, detail=f"Control '{body.control_id}' not found")

    digest = hashlib.sha256(
        f"{body.control_id}|{body.title}|{body.document_ref}|{body.summary}".encode()
    ).hexdigest()
    upload = ManualEvidenceUpload(
        org_id=user.org_id,
        entity_id=user.entity_id,
        control_id=body.control_id,
        title=body.title,
        document_ref=body.document_ref,
        file_type=body.file_type.lower(),
        summary=body.summary,
        content_hash=digest,
        submitted_by=user.id,
        expires_at=body.expires_at,
    )
    session.add(upload)
    await session.flush()

    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="evidence.manual.created",
        target=upload.id,
        metadata={"control_id": body.control_id, "content_hash": digest},
    )
    await run_entity_evaluation(
        session,
        registry,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        control_id_filter=body.control_id,
    )
    return ManualEvidenceResponse.model_validate(upload)


@router.post(
    "/manual/upload",
    response_model=ManualEvidenceResponse,
    status_code=status.HTTP_201_CREATED,
)
async def upload_manual_evidence_file(
    control_id: str = Form(..., min_length=2, max_length=64),
    title: str = Form(..., min_length=3, max_length=200),
    summary: str = Form(default="", max_length=2000),
    expires_at: str | None = Form(default=None),
    file: UploadFile = File(...),
    user: AuthenticatedUser = Depends(require_role(Role.EDITOR)),
    session: AsyncSession = Depends(get_tenant_session),
    registry: PluginRegistry = Depends(get_registry),
    storage: StorageBackend = Depends(get_storage),
) -> ManualEvidenceResponse:
    """Upload an immutable policy/evidence document for a compliance control."""
    ctrl = (
        await session.execute(select(Control).where(Control.control_id == control_id))
    ).scalar_one_or_none()
    if ctrl is None:
        raise HTTPException(status_code=404, detail=f"Control '{control_id}' not found")

    parsed_exp: datetime | None = None
    if expires_at and expires_at.strip():
        try:
            parsed_exp = datetime.fromisoformat(expires_at.strip())
        except ValueError as exc:
            raise HTTPException(
                status_code=400, detail="expires_at must be valid ISO-8601 datetime"
            ) from exc

    settings = get_settings()
    data = await file.read(settings.max_upload_bytes + 1)
    try:
        stored = await storage.put_object(
            org_id=user.org_id,
            entity_id=user.entity_id,
            filename=file.filename or "evidence.txt",
            data=data,
            max_bytes=settings.max_upload_bytes,
        )
    except StorageError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc

    upload = ManualEvidenceUpload(
        org_id=user.org_id,
        entity_id=user.entity_id,
        control_id=control_id,
        title=title,
        document_ref=f"blob://{stored.storage_key}",
        file_type=stored.file_type,
        summary=summary,
        content_hash=stored.content_hash,
        submitted_by=user.id,
        expires_at=parsed_exp,
        storage_key=stored.storage_key,
        original_filename=stored.original_filename,
        mime_type=stored.mime_type,
        size_bytes=stored.size_bytes,
    )
    session.add(upload)
    await session.flush()

    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="evidence.manual.uploaded",
        target=upload.id,
        metadata={
            "control_id": control_id,
            "filename": stored.original_filename,
            "size_bytes": stored.size_bytes,
            "content_hash": stored.content_hash,
        },
    )
    await run_entity_evaluation(
        session,
        registry,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        control_id_filter=control_id,
    )
    return ManualEvidenceResponse.model_validate(upload)


@router.get("/manual/{upload_id}/download")
async def download_manual_evidence_file(
    upload_id: str,
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
    storage: StorageBackend = Depends(get_storage),
) -> Response:
    upload = (
        await session.execute(
            select(ManualEvidenceUpload).where(
                ManualEvidenceUpload.id == upload_id,
                ManualEvidenceUpload.org_id == user.org_id,
                ManualEvidenceUpload.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if upload is None or not upload.storage_key:
        raise HTTPException(status_code=404, detail="Uploaded file not found")
    try:
        blob = await storage.get_object(upload.storage_key)
    except FileNotFoundError as exc:
        raise HTTPException(status_code=404, detail="Stored file blob missing") from exc
    filename = upload.original_filename or f"manual-evidence.{upload.file_type}"
    return Response(
        content=blob,
        media_type=upload.mime_type or "application/octet-stream",
        headers={
            "Content-Disposition": f'attachment; filename="{filename}"',
            "X-Content-Type-Options": "nosniff",
            "X-Sampati-Checksum-SHA256": upload.content_hash,
        },
    )


@router.get("/{evidence_id}", response_model=EvidenceResponse)
async def get_evidence(
    evidence_id: str,
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> EvidenceResponse:
    row = (
        await session.execute(
            select(Evidence).where(
                Evidence.id == evidence_id,
                Evidence.org_id == user.org_id,
                Evidence.entity_id == user.entity_id,
            )
        )
    ).scalar_one_or_none()
    if row is None:
        raise HTTPException(status_code=404, detail="Evidence record not found")
    return EvidenceResponse.model_validate(row)
