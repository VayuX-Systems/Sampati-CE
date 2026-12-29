# 01 — Architecture & Repository Layout

## Open-Core Separation

| Repository | License | Scope |
|---|---|---|
| [`sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk) | `MIT` | Dual SDK (`packages/js-sdk` + `crates/sampati-sdk`), frozen v1 JSON schemas, `sampati-sdk` CLI (`init`, `validate`, `marketplace audit`, `marketplace submit`), and community marketplace registry. |
| `sampati` (`sampati-ce`) *(this repo)* | `GNU AGPL-3.0-or-later` | Rust core engine (`backend/`), Next.js dashboard (`frontend/`), embedded local-first SQLite schema, Tokio worker, BYOK/Ollama AI layer. |
| `sampati-enterprise` *(private)* | `PCL` | Commercial SSO/SCIM, multi-entity CA/CS console, external auditor portal, S3 WORM/Postgres HA, SIEM streaming, and Helm deployments hooking into `AppExtensionHooks` ([ADR-0006](../adr/0006-community-vs-enterprise-scope.md)). |

## Repository Structure

```text
sampati/
├── backend/
│   ├── Cargo.toml                  # Workspace: sampati-core + sampati-ce
│   ├── Cargo.lock
│   ├── Dockerfile                  # Multi-stage Rust builder -> Node 22 slim runtime
│   ├── evals/                      # PII & policy-mapping eval datasets
│   └── crates/
│       ├── sampati-ce/src/main.rs  # CLI binary (serve, bootstrap, sync-plugins, run-ai-evals, ...)
│       └── sampati-core/
│           ├── schemas/            # Frozen v1 schemas mirrored from sampati-sdk
│           ├── src/
│           │   ├── contracts.rs    # Frozen v1 DTOs, schema validators, SHA-256 hash & secret scrubbing
│           │   ├── config.rs       # Environment settings loader
│           │   ├── db/             # schema.sql + SQLite WAL wrapper + TenantScope
│           │   ├── core/           # crypto, security, audit, storage, plugin_loader, rule_evaluator, pipeline, exporters
│           │   ├── ai/             # pii_redactor (Verhoeff), retrieval, providers, assistant, evals
│           │   ├── worker/         # Tokio background queue & 6-hourly cron scheduler
│           │   └── api/            # Axum router, middleware, OpenAPI generator, /v1 handlers
│           └── tests/              # Security, evaluator, subprocess plugin, AI eval & API tests
├── frontend/                       # Next.js 15 + React 19 + TypeScript UI
├── docs/                           # OpenAPI 3.1 JSON, threat model, ADRs, handbook
├── docker-compose.yml              # 2-service local-first deployment (core + frontend)
└── Makefile
```

## Runtime Data Flow

1. **Plugin Discovery:** On startup (`AppState::initialize`) or `POST /v1/plugins/sync`, `plugin_loader::discover_plugins` scans `SAMPATI_PLUGINS_DIR` for subdirectories with `manifest.yaml`, validates manifests/controls against frozen v1 JSON schemas, and reconciles `controls` and `framework_chunks` into SQLite.
2. **Evidence Collection:** Platform plugins run as OS child processes (`env_clear()`, 30s timeout; same OS user privileges until OS sandboxing ships) returning normalized records scrubbed of secrets and hashed via SHA-256 (`content_hash`) into the immutable `evidence` table.
3. **Deterministic Evaluation:** `rule_evaluator` evaluates YAML rules, subprocess `check_function` hooks (host OS user privileges — no OS sandbox), and manual uploads, persisting findings and `finding_history` deltas cleanly within `TenantScope`. Missing, stale, partial, or error evidence always yields `unknown`.
4. **Assistive AI:** Before prompting external LLMs (`openai`, `anthropic`) or local Ollama, `pii_redactor` masks GSTIN, PAN, Verhoeff-validated Aadhaar, emails, and Indian phone numbers.
