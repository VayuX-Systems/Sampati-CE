"""Deterministic AI/PII evaluation harness measuring precision, recall, F1, and hit rate.

Used as a release gate before shipping prompt/redactor/retrieval changes (Slides 18–19).
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from sampati_ce.ai.pii_redactor import detect_and_redact_pii


@dataclass(frozen=True)
class PIIEvalReport:
    total_cases: int
    true_positives: int
    false_positives: int
    false_negatives: int
    precision: float
    recall: float
    f1: float


@dataclass(frozen=True)
class MappingEvalReport:
    total_cases: int
    top_k_hits: int
    citation_present: int
    hit_rate: float
    citation_rate: float


def evaluate_pii_dataset(dataset_path: Path) -> PIIEvalReport:
    """Measure precision, recall, and F1 of Indian PII redaction on a synthetic dataset."""
    cases: list[dict[str, Any]] = json.loads(dataset_path.read_text(encoding="utf-8"))
    tp = fp = fn = 0

    for case in cases:
        text = str(case["text"])
        expected: dict[str, int] = dict(case.get("expected_counts", {}))
        actual = detect_and_redact_pii(text, strict_aadhaar=True).counts

        for kind in set(expected) | set(actual):
            exp_n = expected.get(kind, 0)
            act_n = actual.get(kind, 0)
            tp += min(exp_n, act_n)
            if act_n > exp_n:
                fp += act_n - exp_n
            elif exp_n > act_n:
                fn += exp_n - act_n

    precision = round(tp / (tp + fp), 4) if (tp + fp) else 1.0
    recall = round(tp / (tp + fn), 4) if (tp + fn) else 1.0
    f1 = round((2 * precision * recall) / (precision + recall), 4) if (precision + recall) else 0.0
    return PIIEvalReport(
        total_cases=len(cases),
        true_positives=tp,
        false_positives=fp,
        false_negatives=fn,
        precision=precision,
        recall=recall,
        f1=f1,
    )


def evaluate_mapping_dataset(
    dataset_path: Path,
    controls: list[dict[str, Any]],
    *,
    top_k: int = 2,
) -> MappingEvalReport:
    """Evaluate baseline lexical control mapping hit@k and citation coverage."""
    cases: list[dict[str, Any]] = json.loads(dataset_path.read_text(encoding="utf-8"))
    hits = 0
    cited = 0

    for case in cases:
        redacted = detect_and_redact_pii(str(case["policy_text"])).redacted_text
        q_words = {w.strip(".,;:()") for w in redacted.lower().split()}
        ranked: list[tuple[float, dict[str, Any]]] = []
        for ctrl in controls:
            hay = f"{ctrl['title']} {ctrl['description']} {ctrl.get('category', '')}".lower()
            t_words = {w.strip(".,;:()") for w in hay.split()}
            overlap = len(q_words & t_words)
            if overlap > 0:
                ranked.append((overlap, ctrl))
        ranked.sort(key=lambda pair: pair[0], reverse=True)
        top = [ctrl for _, ctrl in ranked[:top_k]]
        top_ids = {ctrl["control_id"] for ctrl in top}
        if case["expected_control_id"] in top_ids:
            hits += 1
        if top and all(bool(ctrl.get("citations")) for ctrl in top):
            cited += 1

    total = len(cases)
    return MappingEvalReport(
        total_cases=total,
        top_k_hits=hits,
        citation_present=cited,
        hit_rate=round(hits / total, 4) if total else 0.0,
        citation_rate=round(cited / total, 4) if total else 0.0,
    )
