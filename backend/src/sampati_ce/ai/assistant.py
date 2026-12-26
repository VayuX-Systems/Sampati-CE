"""Assistive AI services (finding explainer & control mapping suggestions).

Guardrails (non-negotiable):
- Never decide pass/fail/partial/unknown.
- Always redact Indian PII before calling external LLM providers.
- Always return explicit citations and require human confirmation for mappings.
"""

from __future__ import annotations

from typing import Any

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.ai.pii_redactor import detect_and_redact_pii
from sampati_ce.ai.providers import LLMProvider
from sampati_ce.ai.retrieval import retrieve_relevant_clauses
from sampati_ce.db.models import Control, Finding

EXPLAIN_SYSTEM_PROMPT = (
    "You are an assistive compliance explainer inside Sampati Community Edition. "
    "The compliance status is already determined deterministically by the rule engine; "
    "never change or override pass/fail status. Cite every referenced clause verbatim."
)

MAPPING_SYSTEM_PROMPT = (
    "You are an assistive control-mapping helper. Suggest which listed controls a redacted "
    "policy excerpt may relate to. Always state that human confirmation is required and cite "
    "clause identifiers only from the provided controls."
)


async def explain_finding(
    session: AsyncSession,
    provider: LLMProvider | None,
    *,
    finding: Finding,
    control: Control | None,
) -> dict[str, Any]:
    """Generate a plain-language, citation-backed explanation for a finding."""
    raw_context = (
        f"Control: {finding.control_id} - {finding.control_title}\n"
        f"Framework: {finding.framework} {finding.framework_version}\n"
        f"Resource: {finding.resource_id}\n"
        f"Deterministic status: {finding.status}\n"
        f"Reason: {finding.reason}\n"
        f"Remediation: {finding.remediation}"
    )
    redacted = detect_and_redact_pii(raw_context)
    clauses = await retrieve_relevant_clauses(
        session,
        f"{finding.control_title} {finding.reason}",
        framework=finding.framework,
        limit=3,
    )
    citations = [{"source": c.source, "clause": c.clause, "excerpt": c.text} for c in clauses] or (
        control.citations if control else []
    )

    if provider is None:
        return {
            "assistive_only": True,
            "mode": "deterministic_template",
            "provider": "none",
            "explanation": (
                f"[{finding.status.upper()}] {finding.control_id} ({finding.control_title}) "
                f"for resource '{finding.resource_id}': {finding.reason}\n\n"
                f"Recommended action: {finding.remediation}"
            ),
            "citations": citations,
            "pii_redacted_counts": redacted.counts,
        }

    citation_block = "\n".join(
        f"- {c.get('source', '')} {c.get('clause', '')}: {c.get('excerpt', '')}" for c in citations
    )
    prompt = f"{redacted.redacted_text}\n\nCitations:\n{citation_block}"
    llm_resp = await provider.generate(EXPLAIN_SYSTEM_PROMPT, prompt)
    return {
        "assistive_only": True,
        "mode": "llm",
        "provider": llm_resp.provider,
        "model": llm_resp.model,
        "explanation": llm_resp.content,
        "citations": citations,
        "pii_redacted_counts": redacted.counts,
    }


async def suggest_control_mappings(
    session: AsyncSession,
    provider: LLMProvider | None,
    *,
    policy_text: str,
    framework: str | None = None,
    limit: int = 5,
) -> dict[str, Any]:
    """Suggest candidate controls for a policy excerpt. Always requires human confirmation."""
    redacted = detect_and_redact_pii(policy_text)
    clauses = await retrieve_relevant_clauses(
        session, redacted.redacted_text, framework=framework, limit=limit
    )

    stmt = select(Control)
    if framework:
        stmt = stmt.where(Control.framework == framework)
    controls = (await session.execute(stmt)).scalars().all()

    q_words = set(redacted.redacted_text.lower().split())
    ranked: list[dict[str, Any]] = []
    for ctrl in controls:
        text_words = set(f"{ctrl.title} {ctrl.description} {ctrl.category}".lower().split())
        q_norm = {w.strip(".,;:()") for w in q_words}
        t_norm = {w.strip(".,;:()") for w in text_words}
        overlap = len(q_norm & t_norm)
        if overlap > 0:
            ranked.append(
                {
                    "control_id": ctrl.control_id,
                    "framework": ctrl.framework,
                    "title": ctrl.title,
                    "score": round(min(1.0, overlap / max(4, len(ctrl.title.split()))), 2),
                    "citations": ctrl.citations,
                    "requires_human_confirmation": True,
                }
            )
    ranked.sort(key=lambda item: item["score"], reverse=True)
    suggestions = ranked[:limit]

    note = "Suggestions are assistive only. A human reviewer must confirm every mapping."
    mode = "lexical_baseline"
    llm_model: str | None = None
    if provider is not None and suggestions:
        summary_lines = "\n".join(f"- {s['control_id']}: {s['title']}" for s in suggestions)
        llm_resp = await provider.generate(
            MAPPING_SYSTEM_PROMPT,
            f"Redacted policy excerpt:\n{redacted.redacted_text}\n\n"
            f"Candidate controls:\n{summary_lines}",
        )
        note = llm_resp.content
        mode = f"llm:{llm_resp.provider}"
        llm_model = llm_resp.model

    return {
        "assistive_only": True,
        "requires_human_confirmation": True,
        "mode": mode,
        "model": llm_model,
        "note": note,
        "suggestions": suggestions,
        "retrieved_clauses": [
            {"source": c.source, "clause": c.clause, "text": c.text, "score": c.score}
            for c in clauses
        ],
        "pii_redacted_counts": redacted.counts,
    }
