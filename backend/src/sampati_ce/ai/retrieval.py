"""Clause-grounded retrieval over FrameworkChunk records (lexical baseline; pgvector-ready)."""

from __future__ import annotations

import re
from dataclasses import dataclass

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.db.models import FrameworkChunk

WORD_RE = re.compile(r"[a-z0-9]{3,}")


def _tokenize(text: str) -> set[str]:
    return set(WORD_RE.findall(text.lower()))


@dataclass(frozen=True)
class RetrievedClause:
    framework: str
    source: str
    clause: str
    text: str
    score: float


async def retrieve_relevant_clauses(
    session: AsyncSession,
    query: str,
    *,
    framework: str | None = None,
    limit: int = 3,
) -> list[RetrievedClause]:
    """Retrieve top matching public law/framework clauses for citation grounding."""
    stmt = select(FrameworkChunk)
    if framework:
        stmt = stmt.where(FrameworkChunk.framework == framework)
    rows = (await session.execute(stmt)).scalars().all()
    if not rows:
        return []

    q_tokens = _tokenize(query)
    if not q_tokens:
        return []

    scored: list[RetrievedClause] = []
    for row in rows:
        c_tokens = _tokenize(f"{row.clause} {row.text}")
        if not c_tokens:
            continue
        overlap = len(q_tokens & c_tokens)
        if overlap == 0:
            continue
        score = overlap / len(q_tokens)
        scored.append(
            RetrievedClause(
                framework=row.framework,
                source=row.source,
                clause=row.clause,
                text=row.text,
                score=round(score, 3),
            )
        )

    scored.sort(key=lambda c: c.score, reverse=True)
    return scored[:limit]
