# ADR-0003: Rules Language — Declarative YAML + Python Check Functions

- **Status:** Accepted
- **Date:** 2026-12-19
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

Compliance plugins encode laws and frameworks (starting with India's DPDP Act 2023 in future pilot plugins). Slide 30 left **YAML + Python check functions vs OPA (Rego)** as an open decision.

## Decision

Use **declarative YAML rules** as the primary control definition language, paired with **Python check functions** as an explicit escape hatch for complex cross-record or algorithmic checks.

## Rationale

- **Reviewable by lawyers and GRC consultants:** YAML clauses (`equals`, `in`, `gte`, `all_of`, `any_of`, `none_of`, `array_all`, `len_gte`, `regex`, etc.) read plainly next to legal citations and version diffs in Git.
- **Zero extra runtime dependency for CE:** No OPA sidecar or Rego WASM toolchain required for self-hosters or plugin authors.
- **Deterministic and replayable:** Every rule evaluates purely over normalized `EvidenceRecord` snapshots and manual evidence records — **AI never decides `pass` or `fail`**.
- **Safe failure semantics:** Missing, stale, or `partial` evidence ALWAYS evaluates to `unknown` (never `pass` by default).
- **Future extensibility:** `RuleEvaluator` dispatches on `rule.engine` (`yaml` | `python` | `manual`), reserving room for an `opa` backend in a future major version if enterprise policies require Rego.

## Consequences

- Python check functions run in-process during Beta; per the security model, only first-party/reviewed compliance plugins should be installed until plugin signing and container isolation are implemented.
- Every control declares `requires` (evidence types), `severity`, `citations`, `remediation`, and `max_evidence_age_hours`.
