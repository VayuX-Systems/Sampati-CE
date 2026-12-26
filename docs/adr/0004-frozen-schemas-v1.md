# ADR-0004: Frozen v1 Contracts — Manifest, Evidence, and Control Schemas

- **Status:** Accepted (v1.0.0 frozen)
- **Date:** 2026-12-19
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

The core engine and dashboard must NEVER hard-code a platform or a law. Stability of the plugin contract enables an ecosystem where external developers can ship plugins using the MIT SDK alone.

## Decision

Freeze three canonical JSON Schemas in `sampati-plugin-sdk/schemas/` (version `1.0.0`), generated deterministically from Pydantic v2 models:

1. **`plugin-manifest.v1.schema.json`:** Declares `id`, `name`, `version` (SemVer), `plugin_type` (`platform` | `compliance`), `sdk_version`, `entrypoint`, `description`, `permissions` (read-only least-privilege scopes), `evidence_types` (provided or required), `config_schema` (typed field specs driving dynamic UI forms without per-plugin frontend code), and `license`.
2. **`evidence-record.v1.schema.json`:** Declares `schema_version`, `evidence_type`, `resource_id`, `resource_name`, `source_plugin_id`, `collection_status` (`complete` | `partial` | `error`), `collected_at` (UTC ISO-8601), `raw` (redacted JSON payload), `normalized` (typed common-shape dict), and `content_hash` (SHA-256 computed by the core normalizer).
3. **`control-definition.v1.schema.json`:** Declares `schema_version`, `control_id`, `framework`, `framework_version`, `title`, `description`, `severity` (`critical` | `high` | `medium` | `low`), `requires` (evidence types), `max_evidence_age_hours`, `rule` (`yaml` | `python` | `manual`), `manual_evidence` (optional policy upload specification), `citations` (clause references, source URL, reviewer metadata), and `remediation`.

## Compatibility Rules

- Breaking changes require a major version bump (`v2`) and a new ADR.
- Additive optional fields are allowed in minor versions with defaults.
- CI checks that exported JSON Schemas match the Pydantic models with zero drift.
