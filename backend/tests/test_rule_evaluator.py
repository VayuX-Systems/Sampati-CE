"""Tests for deterministic rule evaluator invariants (never pass on missing/stale/partial)."""

from __future__ import annotations

from datetime import UTC, datetime, timedelta

from sampati_sdk import (
    CollectionStatus,
    ControlDefinition,
    EvaluationStatus,
    EvidenceRecord,
    ManualEvidenceSpec,
    RuleClause,
    RuleEngine,
    RuleSpec,
)

from sampati_ce.core.rule_evaluator import evaluate_control


def _make_yaml_control(quantifier: str = "all", max_age_hours: int = 24) -> ControlDefinition:
    return ControlDefinition(
        control_id="TEST-001",
        framework="TEST",
        framework_version="1.0",
        title="MFA enforced",
        description="Check mfa_enabled=true and method in allowed list.",
        requires=["iam.mfa"],
        max_evidence_age_hours=max_age_hours,
        rule=RuleSpec(
            engine=RuleEngine.YAML,
            quantifier=quantifier,
            all_of=[
                RuleClause(field="mfa_enabled", op="equals", value=True),
                RuleClause(field="method", op="in", value=["totp", "webauthn"]),
            ],
        ),
        remediation="Enable MFA.",
    )


def test_missing_evidence_returns_unknown_never_pass() -> None:
    ctrl = _make_yaml_control()
    results = evaluate_control(ctrl, {})
    assert len(results) == 1
    assert results[0].status == EvaluationStatus.UNKNOWN


def test_partial_evidence_returns_unknown_never_pass() -> None:
    ctrl = _make_yaml_control()
    rec = EvidenceRecord(
        evidence_type="iam.mfa",
        resource_id="u1",
        resource_name="User 1",
        source_plugin_id="ref.mock_platform",
        collection_status=CollectionStatus.PARTIAL,
        collection_error="rate limited",
        normalized={"mfa_enabled": True, "method": "totp"},
    )
    results = evaluate_control(ctrl, {"iam.mfa": [("ev-1", rec)]})
    assert results[0].status == EvaluationStatus.UNKNOWN


def test_stale_evidence_returns_unknown_never_pass() -> None:
    ctrl = _make_yaml_control(max_age_hours=24)
    stale_time = datetime.now(UTC) - timedelta(hours=48)
    rec = EvidenceRecord(
        evidence_type="iam.mfa",
        resource_id="u1",
        resource_name="User 1",
        source_plugin_id="ref.mock_platform",
        collected_at=stale_time,
        normalized={"mfa_enabled": True, "method": "totp"},
    )
    results = evaluate_control(ctrl, {"iam.mfa": [("ev-stale", rec)]})
    assert results[0].status == EvaluationStatus.UNKNOWN
    assert "max_evidence_age_hours" in results[0].reason


def test_yaml_pass_and_fail_evaluation() -> None:
    ctrl = _make_yaml_control()
    rec_pass = EvidenceRecord(
        evidence_type="iam.mfa",
        resource_id="u-pass",
        resource_name="Pass User",
        source_plugin_id="ref.mock_platform",
        normalized={"mfa_enabled": True, "method": "totp"},
    )
    rec_fail = EvidenceRecord(
        evidence_type="iam.mfa",
        resource_id="u-fail",
        resource_name="Fail User",
        source_plugin_id="ref.mock_platform",
        normalized={"mfa_enabled": False, "method": "password"},
    )
    results = evaluate_control(ctrl, {"iam.mfa": [("ev-p", rec_pass), ("ev-f", rec_fail)]})
    by_res = {r.resource_id: r.status for r in results}
    assert by_res == {"u-pass": EvaluationStatus.PASS, "u-fail": EvaluationStatus.FAIL}


def test_manual_control_states() -> None:
    ctrl = ControlDefinition(
        control_id="MAN-001",
        framework="TEST",
        framework_version="1.0",
        title="Policy uploaded",
        description="Manual policy upload check.",
        rule=RuleSpec(engine=RuleEngine.MANUAL),
        manual_evidence=ManualEvidenceSpec(guidance="Upload signed policy."),
        remediation="Upload policy.",
    )
    assert evaluate_control(ctrl, {}, manual_uploads=[])[0].status == EvaluationStatus.UNKNOWN

    future = datetime.now(UTC) + timedelta(days=30)
    assert (
        evaluate_control(ctrl, {}, manual_uploads=[("m-1", future)])[0].status
        == EvaluationStatus.PASS
    )

    past = datetime.now(UTC) - timedelta(days=1)
    assert (
        evaluate_control(ctrl, {}, manual_uploads=[("m-2", past)])[0].status
        == EvaluationStatus.FAIL
    )
