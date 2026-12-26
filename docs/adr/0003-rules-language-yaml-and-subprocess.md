# ADR-0003: Deterministic Hybrid Compliance Engine (YAML + Isolated Subprocess)

- **Status:** Accepted
- **Date:** 2026-12-26
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

Pure LLM evaluations are non-deterministic and unsuited for auditable compliance checks, while requiring bespoke compiled code for every simple threshold control slows down compliance pack authoring.

## Decision

Support three explicit control evaluation modes declared in `ControlDefinition.rule.engine`:

1. **`yaml` (default declarative rules):** Boolean `all_of`, `any_of`, and `none_of` clauses evaluated deterministically in Rust across 13 operators (`eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `in`, `not_in`, `contains`, `not_contains`, `exists`, `not_exists`, `regex`).
2. **`subprocess` (complex correlation):** Dispatches `CheckContext` over stdin/stdout JSON (`evaluate_check`) to the owning JS/TS or Rust compliance plugin subprocess inside `env_clear()` with a strict 30-second timeout.
3. **`manual` (human attestations/uploads):** Evaluates uploaded evidence in `manual_evidence_uploads` with expiry checks (`expires_at <= now -> unknown`).

## Invariant

Regardless of engine (`yaml`, `subprocess`, or `manual`), missing evidence, stale evidence (`collected_at` older than `max_evidence_age_hours`), or incomplete collection (`collection_status` of `partial` or `error`) **MUST always** produce `unknown` — never `pass`.
