# ADR-0001: Tech Stack, Repository Split, and Licensing

- **Status:** Accepted
- **Date:** 2026-12-19
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

Sampati is an India-first, open-core compliance automation platform built from scratch. Its core moat is modularity: platform plugins collect normalized evidence and compliance plugins define deterministic controls without changing the core engine or dashboard.

## Decision

1. **Three-repository open-core structure:**
   - `sampati-sdk` (`sampati-plugin-sdk`) — **MIT** license (`VayuX-Systems/sampati-sdk`). Public contract, schemas, base classes, CLI scaffold, and contract test harness. Anyone (including commercial/proprietary authors) can build plugins.
   - `sampati-ce` (`sampati`) — **AGPL-3.0** license (`VayuX-Systems/sampati`, this repository). Core engine, REST API, worker, Community Edition dashboard, basic local auth/roles, CSV/JSON exports, and BYOK AI assistant.
   - `sampati-enterprise` (separate private repository, not built in this phase) — **PCL** license. Granular RBAC, SSO (SAML/OIDC), auditor portal, multi-entity CA/CS console, signed audit packs, advanced AI/local models, Helm charts.

2. **Technology stack:**
   - **Backend API:** Python 3.12, FastAPI, Pydantic v2. Strongest cloud/SaaS SDK ecosystem (`boto3`, etc.), async I/O, and typed Pydantic schemas double as OpenAPI contracts.
   - **Plugin Runtime:** In-process Python packages discovered via `importlib.metadata` entry points (`sampati.platform_plugins`, `sampati.compliance_plugins`) for Beta. Container isolation and plugin signing are deferred until third-party untrusted plugins are supported.
   - **Database:** PostgreSQL 16 (with `pgvector` extension enabled in Compose for retrieval) and `JSONB` for flexible evidence payloads alongside normalized relational columns and Row-Level Security (RLS).
   - **Jobs & Cache:** Redis 7 with **ARQ** (see ADR-0002).
   - **Frontend:** Next.js (App Router), React, TypeScript, Tailwind CSS using VayuX design tokens (Navy `#1A3A6B`, Orange `#F2A33A`, `Carlito` font). Thin client consuming the `/v1` OpenAPI contract only.
   - **Rules Language:** Declarative YAML + Python check functions (see ADR-0003).
   - **Packaging & CI:** Docker Compose (CE one-command self-host), GitHub Actions (lint, typecheck, tests, secret scan, SBOM, container scan), `pytest`, `Playwright`.

3. **CE / EE Boundary (Slide 17):**
   - CE operates as a single organisation with local users and basic roles (`admin`, `editor`, `viewer`), CSV/JSON exports, and a bring-your-own-key (BYOK) assistive AI layer.
   - Multi-tenant columns (`org_id`, `entity_id`) and PostgreSQL RLS policies are built into the CE schema from day one so EE layers cleanly without destructive migrations.

## Consequences

- Contributors only need Python and TypeScript tooling.
- `sampati-ce` pins a compatible `sampati-sdk` version range (`>=0.1.0,<0.2.0`).
- No proprietary/EE code or cloud-vendor lock-in enters `sampati-ce`.
- Performance-critical or high-volume collection scales horizontally via queue workers rather than moving the core off Python prematurely.
