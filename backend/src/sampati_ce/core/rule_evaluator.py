"""Deterministic rule evaluator (YAML clauses, Python check functions, manual evidence).

Non-negotiable invariant:
- AI NEVER decides pass/fail/partial/unknown.
- Missing, stale, partial, or errored evidence ALWAYS returns `unknown` — never `pass`.
"""

from __future__ import annotations

import re
from collections.abc import Mapping
from datetime import UTC, datetime, timedelta
from typing import Any

from sampati_sdk import (
    CheckContext,
    CheckFunction,
    CheckResult,
    CollectionStatus,
    ControlDefinition,
    EvaluationStatus,
    EvidenceRecord,
    RuleClause,
    RuleEngine,
)


def _extract_field(payload: Mapping[str, Any], field_path: str) -> tuple[bool, Any]:
    """Resolve dot-separated field path from normalized evidence JSON."""
    current: Any = payload
    for part in field_path.split("."):
        if isinstance(current, Mapping) and part in current:
            current = current[part]
        else:
            return False, None
    return True, current


def evaluate_clause(clause: RuleClause, payload: Mapping[str, Any]) -> tuple[bool, str]:
    """Evaluate a single declarative YAML RuleClause deterministically."""
    found, actual = _extract_field(payload, clause.field)
    op = clause.op
    expected = clause.value

    if op == "exists":
        want = bool(expected) if expected is not None else True
        ok = found is want and (actual is not None if want else True)
        return ok, f"{clause.field} exists={found} (expected {want})"

    if not found:
        return False, f"{clause.field} missing from normalized evidence"

    if op == "equals":
        return actual == expected, f"{clause.field}={actual!r} (expected == {expected!r})"
    if op == "not_equals":
        return actual != expected, f"{clause.field}={actual!r} (expected != {expected!r})"
    if op == "in":
        ok = isinstance(expected, (list, tuple, set)) and actual in expected
        return ok, f"{clause.field}={actual!r} in {expected!r}"
    if op == "not_in":
        ok = isinstance(expected, (list, tuple, set)) and actual not in expected
        return ok, f"{clause.field}={actual!r} not in {expected!r}"
    if op == "gt":
        return actual > expected, f"{clause.field}={actual!r} > {expected!r}"
    if op == "gte":
        return actual >= expected, f"{clause.field}={actual!r} >= {expected!r}"
    if op == "lt":
        return actual < expected, f"{clause.field}={actual!r} < {expected!r}"
    if op == "lte":
        return actual <= expected, f"{clause.field}={actual!r} <= {expected!r}"
    if op == "regex":
        ok = isinstance(actual, str) and re.search(str(expected), actual) is not None
        return ok, f"{clause.field} regex match {expected!r}: {ok}"
    if op == "contains":
        ok = isinstance(actual, (str, list, tuple, set, Mapping)) and expected in actual
        return ok, f"{clause.field} contains {expected!r}: {ok}"
    if op == "len_gte":
        ok = isinstance(actual, (str, list, tuple, set, Mapping)) and len(actual) >= int(expected)
        return ok, f"len({clause.field}) >= {expected}: {ok}"
    if op == "len_lte":
        ok = isinstance(actual, (str, list, tuple, set, Mapping)) and len(actual) <= int(expected)
        return ok, f"len({clause.field}) <= {expected}: {ok}"

    return False, f"Unsupported operator '{op}'"


def _is_stale(record: EvidenceRecord, max_age_hours: int, now: datetime) -> bool:
    cutoff = now - timedelta(hours=max_age_hours)
    collected = record.collected_at
    if collected.tzinfo is None:
        collected = collected.replace(tzinfo=UTC)
    return collected < cutoff


def evaluate_yaml_control(
    control: ControlDefinition,
    evidence_by_type: Mapping[str, list[tuple[str, EvidenceRecord]]],
    *,
    now: datetime | None = None,
) -> list[CheckResult]:
    """Evaluate a declarative YAML control across all required evidence records."""
    ref_now = now or datetime.now(UTC)
    rule = control.rule

    missing_types = [t for t in control.requires if not evidence_by_type.get(t)]
    if missing_types:
        return [
            CheckResult(
                control_id=control.control_id,
                resource_id="entity",
                status=EvaluationStatus.UNKNOWN,
                reason=f"Missing required evidence: {', '.join(missing_types)}",
                evidence_ids=[],
            )
        ]

    # Flatten required evidence records (preserving DB IDs for full audit trace)
    candidates: list[tuple[str, EvidenceRecord]] = []
    for req_type in control.requires:
        candidates.extend(evidence_by_type[req_type])

    results: list[CheckResult] = []
    for db_id, rec in candidates:
        if rec.collection_status != CollectionStatus.COMPLETE:
            err = f" ({rec.collection_error})" if rec.collection_error else ""
            results.append(
                CheckResult(
                    control_id=control.control_id,
                    resource_id=rec.resource_id,
                    status=EvaluationStatus.UNKNOWN,
                    reason=f"Evidence collection status is '{rec.collection_status.value}'{err}.",
                    evidence_ids=[db_id],
                )
            )
            continue

        if _is_stale(rec, control.max_evidence_age_hours, ref_now):
            results.append(
                CheckResult(
                    control_id=control.control_id,
                    resource_id=rec.resource_id,
                    status=EvaluationStatus.UNKNOWN,
                    reason=(
                        f"Evidence older than max_evidence_age_hours "
                        f"({control.max_evidence_age_hours}h)."
                    ),
                    evidence_ids=[db_id],
                )
            )
            continue

        all_checks = [evaluate_clause(c, rec.normalized) for c in rule.all_of]
        any_checks = [evaluate_clause(c, rec.normalized) for c in rule.any_of]
        none_checks = [evaluate_clause(c, rec.normalized) for c in rule.none_of]

        all_ok = all(ok for ok, _ in all_checks) if all_checks else True
        any_ok = any(ok for ok, _ in any_checks) if any_checks else True
        none_ok = all(not ok for ok, _ in none_checks) if none_checks else True

        reasons: list[str] = []
        for ok, msg in all_checks:
            if not ok:
                reasons.append(f"FAILED: {msg}")
        if any_checks and not any_ok:
            reasons.append("FAILED any_of: " + "; ".join(msg for _, msg in any_checks))
        for ok, msg in none_checks:
            if ok:
                reasons.append(f"FAILED none_of (matched forbidden): {msg}")

        if all_ok and any_ok and none_ok:
            status = EvaluationStatus.PASS
            reason = "All declarative rule clauses satisfied."
        else:
            status = EvaluationStatus.FAIL
            reason = " | ".join(reasons)

        results.append(
            CheckResult(
                control_id=control.control_id,
                resource_id=rec.resource_id,
                status=status,
                reason=reason,
                evidence_ids=[db_id],
            )
        )

    if rule.quantifier == "any" and len(results) > 1:
        if any(r.status == EvaluationStatus.PASS for r in results):
            ev_ids = [eid for r in results for eid in r.evidence_ids]
            return [
                CheckResult(
                    control_id=control.control_id,
                    resource_id="entity",
                    status=EvaluationStatus.PASS,
                    reason="At least one resource satisfies the control (quantifier=any).",
                    evidence_ids=ev_ids,
                )
            ]
        if any(r.status == EvaluationStatus.UNKNOWN for r in results):
            ev_ids = [eid for r in results for eid in r.evidence_ids]
            return [
                CheckResult(
                    control_id=control.control_id,
                    resource_id="entity",
                    status=EvaluationStatus.UNKNOWN,
                    reason="No passing resource and at least one evidence record is unknown.",
                    evidence_ids=ev_ids,
                )
            ]

    return results


def evaluate_manual_control(
    control: ControlDefinition,
    manual_uploads: list[tuple[str, datetime | None]],
    *,
    now: datetime | None = None,
) -> list[CheckResult]:
    """Evaluate a manual-evidence control against uploaded policy attestations."""
    ref_now = now or datetime.now(UTC)
    if not manual_uploads:
        return [
            CheckResult(
                control_id=control.control_id,
                resource_id="entity",
                status=EvaluationStatus.UNKNOWN,
                reason="Awaiting manual policy evidence upload.",
                evidence_ids=[],
            )
        ]

    active_ids: list[str] = []
    for upload_id, expires_at in manual_uploads:
        if expires_at is None:
            active_ids.append(upload_id)
        else:
            exp = expires_at if expires_at.tzinfo else expires_at.replace(tzinfo=UTC)
            if exp >= ref_now:
                active_ids.append(upload_id)

    if active_ids:
        return [
            CheckResult(
                control_id=control.control_id,
                resource_id="entity",
                status=EvaluationStatus.PASS,
                reason=f"Valid manual evidence attached ({len(active_ids)} active record(s)).",
                evidence_ids=active_ids,
            )
        ]

    return [
        CheckResult(
            control_id=control.control_id,
            resource_id="entity",
            status=EvaluationStatus.FAIL,
            reason="All uploaded manual evidence records have expired.",
            evidence_ids=[uid for uid, _ in manual_uploads],
        )
    ]


def evaluate_control(
    control: ControlDefinition,
    evidence_by_type: Mapping[str, list[tuple[str, EvidenceRecord]]],
    *,
    manual_uploads: list[tuple[str, datetime | None]] | None = None,
    check_functions: Mapping[str, CheckFunction] | None = None,
    now: datetime | None = None,
) -> list[CheckResult]:
    """Dispatch control evaluation cleanly across YAML, Python, and manual engines."""
    ref_now = now or datetime.now(UTC)
    engine = control.rule.engine

    if engine == RuleEngine.MANUAL:
        return evaluate_manual_control(control, manual_uploads or [], now=ref_now)

    if engine == RuleEngine.YAML:
        return evaluate_yaml_control(control, evidence_by_type, now=ref_now)

    if engine == RuleEngine.PYTHON:
        fn_name = control.rule.check_function or ""
        fn = (check_functions or {}).get(fn_name)
        if fn is None:
            return [
                CheckResult(
                    control_id=control.control_id,
                    resource_id="entity",
                    status=EvaluationStatus.UNKNOWN,
                    reason=f"Python check function '{fn_name}' is not registered.",
                    evidence_ids=[],
                )
            ]

        # Enforce staleness & map content hashes back to DB IDs for full audit trace
        hash_to_db_id: dict[str, str] = {}
        sdk_evidence: dict[str, list[EvidenceRecord]] = {}
        for ev_type in control.requires:
            items = evidence_by_type.get(ev_type, [])
            for db_id, rec in items:
                if rec.content_hash:
                    hash_to_db_id[rec.content_hash] = db_id
                if _is_stale(rec, control.max_evidence_age_hours, ref_now):
                    # Mark stale explicitly as partial so checks never falsely pass
                    rec = rec.model_copy(
                        update={
                            "collection_status": CollectionStatus.PARTIAL,
                            "collection_error": (
                                f"Evidence older than max_evidence_age_hours "
                                f"({control.max_evidence_age_hours}h)."
                            ),
                        }
                    )
                sdk_evidence.setdefault(ev_type, []).append(rec)

        ctx = CheckContext(
            control=control,
            evidence_by_type=sdk_evidence,
            params=control.rule.params,
        )
        raw_results = fn(ctx)
        normalized_results: list[CheckResult] = []
        for res in raw_results:
            mapped_ids = [hash_to_db_id.get(eid, eid) for eid in res.evidence_ids]
            normalized_results.append(res.model_copy(update={"evidence_ids": mapped_ids}))
        return normalized_results

    return [
        CheckResult(
            control_id=control.control_id,
            resource_id="entity",
            status=EvaluationStatus.UNKNOWN,
            reason=f"Unsupported rule engine '{engine}'.",
            evidence_ids=[],
        )
    ]
