"""Tests for Indian PII detection and redaction (Verhoeff Aadhaar, PAN, GSTIN, email, phone)."""

from __future__ import annotations

from sampati_ce.ai.pii_redactor import detect_and_redact_pii, is_valid_verhoeff


def _make_valid_aadhaar(prefix11: str) -> str:
    """Append valid Verhoeff check digit for testing without using a real person's Aadhaar."""
    for d in "0123456789":
        candidate = prefix11 + d
        if is_valid_verhoeff(candidate):
            return candidate
    raise AssertionError("No valid check digit found")


def test_redacts_pan_gstin_aadhaar_email_and_phone() -> None:
    synthetic_aadhaar = _make_valid_aadhaar("23456789012")
    spaced_aadhaar = f"{synthetic_aadhaar[:4]} {synthetic_aadhaar[4:8]} {synthetic_aadhaar[8:]}"
    text = (
        f"GSTIN 27ABCDE1234F1Z5, PAN ABCDE1234F, Aadhaar {spaced_aadhaar}, "
        "contact compliance@example.in or +91 9876543210."
    )
    res = detect_and_redact_pii(text)
    assert "27ABCDE1234F1Z5" not in res.redacted_text
    assert "ABCDE1234F" not in res.redacted_text
    assert spaced_aadhaar not in res.redacted_text
    assert "compliance@example.in" not in res.redacted_text
    assert "9876543210" not in res.redacted_text
    assert res.counts["GSTIN"] == 1
    assert res.counts["PAN"] == 1
    assert res.counts["AADHAAR"] == 1
    assert res.counts["EMAIL"] == 1
    assert res.counts["PHONE_IN"] == 1


def test_invalid_aadhaar_checksum_is_not_flagged_in_strict_mode() -> None:
    valid = _make_valid_aadhaar("34567890123")
    wrong_last = str((int(valid[-1]) + 1) % 10)
    invalid = valid[:-1] + wrong_last
    res = detect_and_redact_pii(f"Order reference {invalid}", strict_aadhaar=True)
    assert invalid in res.redacted_text
    assert res.counts.get("AADHAAR", 0) == 0
