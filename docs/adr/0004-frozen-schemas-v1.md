# ADR-0004: Frozen v1 Contracts — Manifest, Evidence, Control & Subprocess Schemas

- **Status:** Accepted (v1.0.0 frozen)
- **Date:** 2026-12-26
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

The Rust core engine and Next.js dashboard must never hard-code a platform or a regulatory framework. Stability of the plugin contracts allows external developers to build plugins independently in TypeScript/Node or Rust using only the MIT SDK.

## Decision

Freeze four canonical JSON Schemas in `sampati-sdk/schemas/` (synchronized with `sampati/backend/crates/sampati-core/schemas/`):

1. **`plugin-manifest.v1.schema.json`:** Declares `id`, `name`, `version`, `plugin_type` (`platform` | `compliance`), `sdk_version`, `runtime` (`node` | `binary` | `yaml`), `entrypoint`, optional `command` vector, `permissions`, evidence types, `config_schema` (driving dynamic dashboard forms), and `license`.
2. **`evidence-record.v1.schema.json`:** Declares `schema_version`, `evidence_type`, `resource_id`, `resource_name`, `source_plugin_id`, `collection_status` (`complete` | `partial` | `error`), `collected_at`, `raw`, `normalized`, and `content_hash`.
3. **`control-definition.v1.schema.json`:** Declares `control_id`, `framework`, `framework_version`, `severity`, `requires`, `max_evidence_age_hours`, `rule` (`yaml` | `manual` | `subprocess`), optional `manual_evidence`, `citations`, and `remediation`.
4. **`plugin-protocol.v1.schema.json`:** Declares the frozen stdin/stdout JSON envelope (`protocol_version: "1.0.0"`, `method: "manifest" | "health_check" | "collect" | "evaluate_check"`, `context`, `check_request`) and `{ ok, error, result }` response structure.

## Compatibility Rules

- Breaking changes require a major bump (`v2`) and a new ADR.
- CI runs `diff -u` between `sampati-sdk/schemas/*.v1.schema.json` and `sampati/backend/crates/sampati-core/schemas/*.v1.schema.json` to ensure zero schema drift.
