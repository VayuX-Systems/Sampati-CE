"""Append-only AuditEvent recording service."""

from __future__ import annotations

from datetime import UTC, datetime
from typing import Any

from sampati_sdk.security import redact_secrets
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.db.models import AuditEvent


async def record_audit_event(
    session: AsyncSession,
    *,
    org_id: str,
    actor: str,
    action: str,
    target: str,
    entity_id: str | None = None,
    metadata: dict[str, Any] | None = None,
) -> AuditEvent:
    """Persist an append-only audit event with secrets redacted from metadata."""
    clean_meta = redact_secrets(metadata or {})
    event = AuditEvent(
        org_id=org_id,
        entity_id=entity_id,
        actor=actor,
        action=action,
        target=target,
        metadata_json=clean_meta,
        at=datetime.now(UTC),
    )
    session.add(event)
    await session.flush()
    return event
