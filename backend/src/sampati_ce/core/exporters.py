"""Deterministic CSV and JSON exports carrying evidence references and SHA-256 checksums."""

from __future__ import annotations

import csv
import hashlib
import io
import json
from datetime import UTC, datetime
from typing import Any

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.core.audit import record_audit_event
from sampati_ce.db.models import Control, Export, Finding


async def create_export(
    session: AsyncSession,
    *,
    org_id: str,
    entity_id: str,
    created_by: str,
    export_format: str,
    framework: str | None = None,
    status_filter: str | None = None,
) -> Export:
    """Generate a CE CSV or JSON export with full evidence_ids and SHA-256 checksum."""
    if export_format not in ("csv", "json"):
        raise ValueError("Community Edition supports 'csv' and 'json' export formats only")

    stmt = select(Finding).where(Finding.org_id == org_id, Finding.entity_id == entity_id)
    if framework:
        stmt = stmt.where(Finding.framework == framework)
    if status_filter:
        stmt = stmt.where(Finding.status == status_filter)
    stmt = stmt.order_by(Finding.framework, Finding.control_id, Finding.resource_id)
    findings = (await session.execute(stmt)).scalars().all()

    ctrl_stmt = select(Control)
    if framework:
        ctrl_stmt = ctrl_stmt.where(Control.framework == framework)
    citations_map: dict[tuple[str, str, str], list[dict[str, Any]]] = {
        (c.framework, c.framework_version, c.control_id): c.citations
        for c in (await session.execute(ctrl_stmt)).scalars().all()
    }

    records: list[dict[str, Any]] = [
        {
            "finding_id": f.id,
            "framework": f.framework,
            "framework_version": f.framework_version,
            "control_id": f.control_id,
            "control_title": f.control_title,
            "severity": f.severity,
            "resource_id": f.resource_id,
            "status": f.status,
            "reason": f.reason,
            "remediation": f.remediation,
            "evidence_ids": f.evidence_ids,
            "citations": citations_map.get((f.framework, f.framework_version, f.control_id), []),
            "owner_user_id": f.owner_user_id,
            "triage_note": f.triage_note,
            "first_seen": f.first_seen.isoformat(),
            "last_seen": f.last_seen.isoformat(),
        }
        for f in findings
    ]

    scope = {"framework": framework, "status": status_filter}
    if export_format == "json":
        payload = {
            "generated_at": datetime.now(UTC).isoformat(),
            "edition": "community",
            "org_id": org_id,
            "entity_id": entity_id,
            "scope": scope,
            "row_count": len(records),
            "findings": records,
        }
        rendered = json.dumps(payload, indent=2, sort_keys=True) + "\n"
    else:
        buf = io.StringIO()
        fieldnames = [
            "finding_id",
            "framework",
            "framework_version",
            "control_id",
            "control_title",
            "severity",
            "resource_id",
            "status",
            "reason",
            "evidence_ids",
            "citations",
            "owner_user_id",
            "triage_note",
            "first_seen",
            "last_seen",
        ]
        writer = csv.DictWriter(buf, fieldnames=fieldnames)
        writer.writeheader()
        for r in records:
            writer.writerow(
                {
                    **{k: r[k] for k in fieldnames if k not in ("evidence_ids", "citations")},
                    "evidence_ids": ";".join(r["evidence_ids"]),
                    "citations": "; ".join(
                        f"{c.get('source', '')} {c.get('clause', '')}".strip()
                        for c in r["citations"]
                    ),
                }
            )
        rendered = buf.getvalue()

    checksum = hashlib.sha256(rendered.encode("utf-8")).hexdigest()
    export_row = Export(
        org_id=org_id,
        entity_id=entity_id,
        scope=scope,
        format=export_format,
        status="ready",
        created_by=created_by,
        checksum=checksum,
        row_count=len(records),
        content=rendered,
    )
    session.add(export_row)
    await session.flush()

    await record_audit_event(
        session,
        org_id=org_id,
        entity_id=entity_id,
        actor=created_by,
        action="export.created",
        target=export_row.id,
        metadata={"format": export_format, "row_count": len(records), "checksum": checksum},
    )
    return export_row
