"""Assistive AI endpoints (runtime DB BYOK config, PII redaction, explainer, mappings)."""

from __future__ import annotations

from typing import Any

from fastapi import APIRouter, Depends, HTTPException
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.ai.assistant import explain_finding, suggest_control_mappings
from sampati_ce.ai.config_store import resolve_org_llm_provider
from sampati_ce.ai.pii_redactor import detect_and_redact_pii
from sampati_ce.api.deps import (
    AuthenticatedUser,
    get_crypto,
    get_current_user,
    get_tenant_session,
    require_role,
)
from sampati_ce.api.schemas import (
    AIConfigUpdateRequest,
    AIStatusResponse,
    RedactPreviewRequest,
    RedactPreviewResponse,
    SuggestMappingsRequest,
)
from sampati_ce.core.audit import record_audit_event
from sampati_ce.core.crypto import CryptoService, rotate_secret_value, store_secret
from sampati_ce.core.security import Role
from sampati_ce.db.models import AIProviderConfig, Control, Finding

router = APIRouter(prefix="/v1/ai", tags=["ai"])


@router.get("/status", response_model=AIStatusResponse)
async def ai_status(
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
    crypto: CryptoService = Depends(get_crypto),
) -> AIStatusResponse:
    provider, meta = await resolve_org_llm_provider(
        session, crypto, org_id=user.org_id, entity_id=user.entity_id
    )
    return AIStatusResponse(
        configured=provider is not None,
        source=str(meta["source"]),
        provider=str(meta["provider"]),
        model=str(meta["model"]),
        base_url=str(meta["base_url"]),
        has_api_key=bool(meta["has_api_key"]),
        enabled=bool(meta["enabled"]),
    )


@router.put("/config", response_model=AIStatusResponse)
async def update_ai_config(
    body: AIConfigUpdateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.ADMIN)),
    session: AsyncSession = Depends(get_tenant_session),
    crypto: CryptoService = Depends(get_crypto),
) -> AIStatusResponse:
    """Save org-level BYOK AI config in PostgreSQL (API key encrypted via MultiFernet)."""
    existing = (
        await session.execute(
            select(AIProviderConfig).where(AIProviderConfig.org_id == user.org_id)
        )
    ).scalar_one_or_none()

    if existing is None:
        secret_id: str | None = None
        if body.api_key:
            sec = await store_secret(
                session, crypto, org_id=user.org_id, entity_id=user.entity_id, value=body.api_key
            )
            secret_id = sec.id
        cfg = AIProviderConfig(
            org_id=user.org_id,
            provider=body.provider,
            model=body.model,
            base_url=body.base_url,
            api_key_secret_id=secret_id,
            enabled=body.enabled,
        )
        session.add(cfg)
    else:
        existing.provider = body.provider
        existing.model = body.model
        existing.base_url = body.base_url
        existing.enabled = body.enabled
        if body.api_key:
            if existing.api_key_secret_id:
                await rotate_secret_value(
                    session,
                    crypto,
                    org_id=user.org_id,
                    entity_id=user.entity_id,
                    secret_id=existing.api_key_secret_id,
                    new_value=body.api_key,
                )
            else:
                sec = await store_secret(
                    session,
                    crypto,
                    org_id=user.org_id,
                    entity_id=user.entity_id,
                    value=body.api_key,
                )
                existing.api_key_secret_id = sec.id
    await session.flush()

    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="ai.config.updated",
        target=user.org_id,
        metadata={"provider": body.provider, "model": body.model, "enabled": body.enabled},
    )
    provider, meta = await resolve_org_llm_provider(
        session, crypto, org_id=user.org_id, entity_id=user.entity_id
    )
    return AIStatusResponse(
        configured=provider is not None,
        source=str(meta["source"]),
        provider=str(meta["provider"]),
        model=str(meta["model"]),
        base_url=str(meta["base_url"]),
        has_api_key=bool(meta["has_api_key"]),
        enabled=bool(meta["enabled"]),
    )


@router.post("/redact-preview", response_model=RedactPreviewResponse)
async def redact_preview(
    body: RedactPreviewRequest,
    _user: AuthenticatedUser = Depends(get_current_user),
) -> RedactPreviewResponse:
    result = detect_and_redact_pii(body.text)
    return RedactPreviewResponse(redacted_text=result.redacted_text, counts=result.counts)


@router.post("/explain-finding/{finding_id}")
async def explain_finding_endpoint(
    finding_id: str,
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
    crypto: CryptoService = Depends(get_crypto),
) -> dict[str, Any]:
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

    control = (
        await session.execute(
            select(Control).where(
                Control.framework == finding.framework,
                Control.framework_version == finding.framework_version,
                Control.control_id == finding.control_id,
            )
        )
    ).scalar_one_or_none()

    provider, _ = await resolve_org_llm_provider(
        session, crypto, org_id=user.org_id, entity_id=user.entity_id
    )
    response = await explain_finding(session, provider, finding=finding, control=control)
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="ai.finding_explained",
        target=finding.id,
        metadata={"mode": response["mode"], "pii_redacted_counts": response["pii_redacted_counts"]},
    )
    return response


@router.post("/suggest-mappings")
async def suggest_mappings_endpoint(
    body: SuggestMappingsRequest,
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
    crypto: CryptoService = Depends(get_crypto),
) -> dict[str, Any]:
    provider, _ = await resolve_org_llm_provider(
        session, crypto, org_id=user.org_id, entity_id=user.entity_id
    )
    response = await suggest_control_mappings(
        session,
        provider,
        policy_text=body.policy_text,
        framework=body.framework,
        limit=body.limit,
    )
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="ai.mapping_suggested",
        target=body.framework or "all",
        metadata={"mode": response["mode"], "pii_redacted_counts": response["pii_redacted_counts"]},
    )
    return response
