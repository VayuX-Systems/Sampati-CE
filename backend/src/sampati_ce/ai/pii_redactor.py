"""Deterministic Indian PII detection and redaction (regex-first, Verhoeff-checked Aadhaar).

Runs before any prompt or snippet leaves Sampati to an external LLM provider.
"""

from __future__ import annotations

import re
from dataclasses import dataclass

# Verhoeff checksum tables (used by UIDAI Aadhaar numbers)
_VERHOEFF_D = (
    (0, 1, 2, 3, 4, 5, 6, 7, 8, 9),
    (1, 2, 3, 4, 0, 6, 7, 8, 9, 5),
    (2, 3, 4, 0, 1, 7, 8, 9, 5, 6),
    (3, 4, 0, 1, 2, 8, 9, 5, 6, 7),
    (4, 0, 1, 2, 3, 9, 5, 6, 7, 8),
    (5, 9, 8, 7, 6, 0, 4, 3, 2, 1),
    (6, 5, 9, 8, 7, 1, 0, 4, 3, 2),
    (7, 6, 5, 9, 8, 2, 1, 0, 4, 3),
    (8, 7, 6, 5, 9, 3, 2, 1, 0, 4),
    (9, 8, 7, 6, 5, 4, 3, 2, 1, 0),
)
_VERHOEFF_P = (
    (0, 1, 2, 3, 4, 5, 6, 7, 8, 9),
    (1, 5, 7, 6, 2, 8, 3, 0, 9, 4),
    (5, 8, 0, 3, 7, 9, 6, 1, 4, 2),
    (8, 9, 1, 6, 0, 4, 3, 5, 2, 7),
    (9, 4, 5, 3, 1, 2, 6, 8, 7, 0),
    (4, 2, 8, 6, 5, 7, 3, 9, 0, 1),
    (2, 7, 9, 3, 8, 0, 6, 4, 1, 5),
    (7, 0, 4, 6, 9, 1, 3, 2, 5, 8),
)


def is_valid_verhoeff(digits: str) -> bool:
    """Validate digit string using the Verhoeff check-digit algorithm."""
    if not digits.isdigit():
        return False
    c = 0
    for i, ch in enumerate(reversed(digits)):
        c = _VERHOEFF_D[c][_VERHOEFF_P[i % 8][int(ch)]]
    return c == 0


# Indian identifiers & common PII patterns
AADHAAR_RE = re.compile(r"\b([2-9]\d{3})[\s-]?(\d{4})[\s-]?(\d{4})\b")
PAN_RE = re.compile(r"\b[A-Z]{5}\d{4}[A-Z]\b")
GSTIN_RE = re.compile(r"\b\d{2}[A-Z]{5}\d{4}[A-Z][1-9A-Z]Z[0-9A-Z]\b")
EMAIL_RE = re.compile(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")
IN_PHONE_RE = re.compile(r"(?:\+91[\s-]?|0)?\b[6-9]\d{9}\b")


@dataclass(frozen=True)
class PIIMatch:
    kind: str
    start: int
    end: int
    placeholder: str


@dataclass(frozen=True)
class RedactionResult:
    redacted_text: str
    findings: list[PIIMatch]
    counts: dict[str, int]


def detect_and_redact_pii(text: str, *, strict_aadhaar: bool = True) -> RedactionResult:
    """Detect and replace Indian PII (GSTIN, PAN, Aadhaar, Email, Phone) with placeholders."""
    candidates: list[PIIMatch] = []

    # Check GSTIN first (contains PAN substring!)
    for m in GSTIN_RE.finditer(text):
        candidates.append(PIIMatch("GSTIN", m.start(), m.end(), "[REDACTED_GSTIN]"))

    for m in PAN_RE.finditer(text):
        if any(c.start <= m.start() and m.end() <= c.end for c in candidates):
            continue
        candidates.append(PIIMatch("PAN", m.start(), m.end(), "[REDACTED_PAN]"))

    for m in AADHAAR_RE.finditer(text):
        compact = "".join(m.groups())
        if strict_aadhaar and not is_valid_verhoeff(compact):
            continue
        candidates.append(PIIMatch("AADHAAR", m.start(), m.end(), "[REDACTED_AADHAAR]"))

    for m in EMAIL_RE.finditer(text):
        candidates.append(PIIMatch("EMAIL", m.start(), m.end(), "[REDACTED_EMAIL]"))

    for m in IN_PHONE_RE.finditer(text):
        if any(not (m.end() <= c.start or m.start() >= c.end) for c in candidates):
            continue
        candidates.append(PIIMatch("PHONE_IN", m.start(), m.end(), "[REDACTED_PHONE]"))

    candidates.sort(key=lambda c: c.start)
    # Remove any overlaps deterministically (first-start wins)
    non_overlapping: list[PIIMatch] = []
    last_end = -1
    for item in candidates:
        if item.start >= last_end:
            non_overlapping.append(item)
            last_end = item.end

    parts: list[str] = []
    cursor = 0
    counts: dict[str, int] = {}
    for item in non_overlapping:
        parts.append(text[cursor : item.start])
        parts.append(item.placeholder)
        cursor = item.end
        counts[item.kind] = counts.get(item.kind, 0) + 1
    parts.append(text[cursor:])

    return RedactionResult(redacted_text="".join(parts), findings=non_overlapping, counts=counts)
