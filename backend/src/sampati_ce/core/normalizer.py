"""Evidence normalizer: secret scrubbing, schema validation, SHA-256 hash, immutability."""

from __future__ import annotations

from collections.abc import Iterable

from sampati_sdk import EvidenceRecord, compute_evidence_hash
from sampati_sdk.security import redact_secrets
from sqlalchemy import desc, select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.db.models import Evidence


async def persist_normalized_evidence(
    session: AsyncSession,
    *,
    org_id: str,
    entity_id: str,
    plugin_instance_id: str | None,
    records: Iterable[EvidenceRecord],
    known_secrets: Iterable[str] = (),
) -> list[Evidence]:
    """Validate, redact secrets, hash deterministically, and append immutable evidence rows."""
    secret_tuple = tuple(known_secrets)
    persisted: list[Evidence] = []

    for rec in records:
        clean_raw = redact_secrets(rec.raw, known_secrets=secret_tuple)
        clean_norm = redact_secrets(rec.normalized, known_secrets=secret_tuple)
        content_hash = compute_evidence_hash(
            evidence_type=rec.evidence_type,
            resource_id=rec.resource_id,
            source_plugin_id=rec.source_plugin_id,
            collection_status=rec.collection_status.value,
            raw=clean_raw,
            normalized=clean_norm,
        )

        # Link supersession chain to latest prior record for same (entity, type, resource)
        prior_stmt = (
            select(Evidence.id)
            .where(
                Evidence.org_id == org_id,
                Evidence.entity_id == entity_id,
                Evidence.evidence_type == rec.evidence_type,
                Evidence.resource_id == rec.resource_id,
            )
            .order_by(desc(Evidence.collected_at), desc(Evidence.created_at))
            .limit(1)
        )
        prior_id = (await session.execute(prior_stmt)).scalar_one_or_none()

        row = Evidence(
            org_id=org_id,
            entity_id=entity_id,
            plugin_instance_id=plugin_instance_id,
            schema_version=rec.schema_version,
            source_plugin_id=rec.source_plugin_id,
            evidence_type=rec.evidence_type,
            resource_id=rec.resource_id,
            resource_name=rec.resource_name,
            collection_status=rec.collection_status.value,
            collection_error=rec.collection_error,
            raw=clean_raw,
            normalized=clean_norm,
            content_hash=content_hash,
            supersedes_id=prior_id,
            collected_at=rec.collected_at,
        )
        session.add(row)
        await session.flush()
        persisted.append(row)

    return persisted
