# Sampati Community Edition — Engineering Handbook

Welcome to **Sampati Community Edition** ([`sampati-ce`](../../)) by VayuX Systems LLP.

This handbook is the engineering front door for contributors joining the project. Every detail reflects the actual code and verified runtime state — no wishful stubs.

> **Core design principle:** *Plugins do the work. The core engine and dashboard never hard-code a platform (AWS, GitHub, Zoho…) or a law (DPDP, ISO 27001, SOC 2…).*

---

## Documentation Map

| Guide | What You Will Learn |
|---|---|
| [01 — Architecture & Repo Layout](01-architecture-and-repo-layout.md) | System diagram, three-repo open-core licensing split (`MIT` / `AGPL-3.0` / `PCL`), folder tree, data flow, EE extension hooks, ADRs |
| [02 — Local Dev, Env & Docker](02-local-dev-and-docker.md) | Prerequisites, every `.env` variable, Docker Compose stack, production vs dev builds, CLI commands, Makefile, troubleshooting |
| [03 — Database, RLS & Migrations](03-database-rls-and-migrations.md) | All 16 tables, Alembic `0001`–`0004`, `sampati_app` (`NOBYPASSRLS`), `FORCE RLS`, `SECURITY DEFINER` helpers, immutability triggers, key rotation |
| [04 — Backend API, Worker, AI & Security](04-backend-api-and-security.md) | FastAPI middleware, auth/CSRF/rate-limit/revocation, every `/v1` endpoint, crypto, storage, ARQ worker, PII redactor, BYOK AI, eval harness |
| [05 — Frontend Architecture](05-frontend-architecture.md) | Next.js 15 App Router, VayuX tokens, i18n, dynamic manifest forms, every page/component, OpenAPI types, ESLint, Playwright E2E |
| [06 — Plugin SDK & Full Lifecycle](06-plugin-sdk-and-lifecycle.md) | Building, packaging (`force-include`!), validating, installing, running, updating, and removing **both** platform and compliance plugins |
| [07 — Built, Tested & What's Up Next](07-status-tested-and-roadmap.md) | Complete status inventory, exact test & live Docker results, bugs already found & fixed, honest gaps, and prioritized roadmap |

---

## Quick Reading Order by Role

- **New Full-Stack Engineer (Day 1):** `01` → `02` → `06` → `07`
- **Backend / Database Engineer:** `01` → `03` → `04` → `06`
- **Frontend Engineer:** `01` → `05` → `04` (API table) → `07`
- **AI / ML Engineer:** `01` → `04` (AI & Eval section) → `06` (compliance `law_corpus`) → `07`
- **DevOps / Security Engineer:** `02` → `03` (RLS & keys) → `04` (security) → `07`
- **Plugin Author (External or Internal):** `06` + [`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk)

## Canonical Source Artifacts & Governance (Cross-Links)

- **Repository Overview:** [`../../README.md`](../../README.md)
- **Contributor License Agreement (CLA) & Contributing Guide:** [`../../CONTRIBUTOR_LICENSE_AGREEMENT.md`](../../CONTRIBUTOR_LICENSE_AGREEMENT.md), [`../../CONTRIBUTING.md`](../../CONTRIBUTING.md), [`../../LICENSES.md`](../../LICENSES.md)
- **Architecture Decision Records (ADRs):** [`../adr/`](../adr/)
- **OpenAPI 3.1 Spec (generated from FastAPI):** [`../openapi.json`](../openapi.json)
- **Threat Model & Security Policy:** [`../threat-model.md`](../threat-model.md), [`../../SECURITY.md`](../../SECURITY.md)
- **Licensing Guide & DCO:** [`../contributor-licensing.md`](../contributor-licensing.md)
- **Plugin SDK Repository (`MIT`):** [`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk)

## Day-1 Onboarding Checklist

1. Read `01-architecture-and-repo-layout.md` and the 5 ADRs.
2. Review [`../../CONTRIBUTOR_LICENSE_AGREEMENT.md`](../../CONTRIBUTOR_LICENSE_AGREEMENT.md) and [`../../CONTRIBUTING.md`](../../CONTRIBUTING.md) (`git commit -s` DCO sign-off).
3. Follow `02-local-dev-and-docker.md` to boot the clean Docker stack on `http://localhost:3000` and `http://localhost:8000/docs`.
4. Run the backend & frontend test suites locally (`make check-all` from repo root).
5. Scaffold one throwaway platform plugin and one compliance plugin using `sampati-sdk init` following `06-plugin-sdk-and-lifecycle.md`.
6. Check `07-status-tested-and-roadmap.md` to pick your first ticket.
