# Sampati Community Edition — Engineering Handbook

Welcome to **Sampati Community Edition** ([`sampati-ce`](../../)) by VayuX Systems LLP.

This handbook is the engineering guide for contributors working on the **Rust + JavaScript/TypeScript** architecture. Every file path, command, and invariant reflects the live codebase.

> **Core design principle:** *Plugins do the work. The core engine and dashboard never hard-code a platform (AWS, GitHub, Zoho…) or a law (DPDP, ISO 27001, SOC 2…).*

---

## Documentation Map

| Guide | What You Will Learn |
|---|---|
| [01 — Architecture & Repo Layout](01-architecture-and-repo-layout.md) | System diagram, open-core repo split (`MIT` / `AGPL-3.0-or-later` / `PCL`), Rust workspace + Next.js layout, EE extension hooks, ADRs |
| [02 — Local Dev, Env & Docker](02-local-dev-and-docker.md) | Prerequisites (Cargo + Node 22), `.env` reference, 2-container Docker Compose stack, `sampati-ce` CLI commands, Makefile |
| [03 — Embedded SQLite & Immutability](03-embedded-sqlite-and-immutability.md) | All 16 SQLite tables, WAL & FK pragmas, `TenantScope` isolation, immutability triggers, AES-256-GCM key rotation |
| [04 — Backend API, Worker, AI & Security](04-backend-api-and-security.md) | Axum router & security middleware, auth/CSRF/rate-limit, every `/v1` endpoint, Tokio worker, Verhoeff PII redactor, evals |
| [05 — Frontend Architecture](05-frontend-architecture.md) | Next.js 15 App Router, VayuX tokens, i18n, dynamic schema forms, pages & components, OpenAPI TypeScript client |
| [06 — Plugin SDK & Full Lifecycle](06-plugin-sdk-and-lifecycle.md) | Building, validating, installing, testing, collecting, and evaluating JS/TS (`@sampati/sdk`), Rust (`sampati-sdk`), and YAML plugins |
| [07 — Status, Verified Checks & Roadmap](07-status-tested-and-roadmap.md) | Current architectural status, verified checks across backend & frontend, security invariants, and roadmap |

---

## Canonical Governance & Reference Links

- **Repository Overview:** [`../../README.md`](../../README.md)
- **CLA, Contributing & Licenses:** [`../../CONTRIBUTOR_LICENSE_AGREEMENT.md`](../../CONTRIBUTOR_LICENSE_AGREEMENT.md), [`../../CONTRIBUTING.md`](../../CONTRIBUTING.md), [`../../LICENSES.md`](../../LICENSES.md)
- **Architecture Decision Records:** [`../adr/`](../adr/)
- **OpenAPI 3.1 Spec:** [`../openapi.json`](../openapi.json)
- **Threat Model & Security Policy:** [`../threat-model.md`](../threat-model.md), [`../../SECURITY.md`](../../SECURITY.md)
- **Companion SDK (`MIT`):** [`VayuX-Systems/sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk)
