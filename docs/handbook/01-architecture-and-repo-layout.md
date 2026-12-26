# 01 — Architecture & Repository Layout

## Open-Core Three-Repository Model

| Component | Repository | License | Scope |
|---|---|---|---|
| **Plugin SDK** | [`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk) | **MIT** | Frozen v1 schemas, `PlatformPlugin` / `CompliancePlugin` base classes, resilience & secret-redaction helpers, contract test harness, scaffold CLI. External and proprietary vendors may build plugins against it freely. |
| **Community Edition (CE)** | `VayuX-Systems/sampati` *(this repo)* | **GNU AGPL-3.0** | Core engine, FastAPI `/v1` API, ARQ worker, PostgreSQL + RLS schema, Next.js dashboard, local auth (`admin`/`editor`/`viewer`), CSV/JSON exports with SHA-256 checksums, runtime BYOK AI assistant (assistive only). Single-org UX; multi-tenant schema (`org_id`, `entity_id`, `FORCE RLS`) built in from day one. |
| **Enterprise Edition (EE)** *(separate private repo)* | `sampati-enterprise` *(private)* | **PCL** | Will depend on CE via clean extension hooks (`AppExtensionHooks`) and add multi-entity CA/CS console (30–50 MSMEs), scoped time-boxed auditor portal, SSO (SAML/OIDC), granular RBAC, signed evidence packs, Helm chart, and advanced AI/local models. |

> `sampati-sdk` (MIT) and `sampati-ce` (AGPL-3.0) are maintained as two independent GitHub repositories to preserve crisp open-core licensing and ecosystem independence.

---

## High-Level System Architecture

```mermaid
flowchart LR
    EXT["External Systems<br/>(AWS, GitHub, Zoho...)"] --> PP["Platform Plugins<br/>(entry_points: sampati.platform_plugins)"]
    PP --> CORE["Core Engine (FastAPI + ARQ Worker)<br/>loader · scheduler · normalizer · rule evaluator"]
    CP["Compliance Plugins<br/>(entry_points: sampati.compliance_plugins)"] --> CORE
    CORE --> DB["PostgreSQL 16 + pgvector<br/>JSONB · FORCE RLS · immutable triggers"]
    CORE --> REDIS["Redis 7<br/>ARQ job queue & cron"]
    CORE --> BLOB["Blob Storage<br/>LocalFilesystemStorage (CE)"]
    CORE --> AI["AI Layer (BYOK / Ollama)<br/>Indian PII redactor · assistive only"]
    UI["Next.js 15 Dashboard<br/>(VayuX tokens · OpenAPI client)"] --> CORE
```

Supporting services (PostgreSQL, Redis, blob storage, AI providers) talk **only** to the core engine — never directly to each other or to the frontend.

---

## End-to-End Compliance Pipeline

1. **Connect** — Admin selects an installed platform plugin; UI renders its form dynamically from `manifest.config_schema`. Non-secret config goes to `plugin_instances.config`; secret fields go to `encrypted_secrets` (`MultiFernet`), referenced by ID only.
2. **Collect** — Triggered on demand (`POST /v1/plugins/instances/{id}/collect`) or by ARQ cron (`0 */6 * * *`). Plugin uses read-only credentials, scrubs secrets via `context.sanitize()`, and emits `EvidenceBatch`.
3. **Normalize** — Core (`core/normalizer.py`) runs a second secret-redaction pass, computes a deterministic SHA-256 `content_hash`, links `supersedes_id` to the prior snapshot for the same `(entity, evidence_type, resource_id)`, and appends immutable rows to `evidence`.
4. **Evaluate** — Core (`core/rule_evaluator.py`) runs every synced compliance control deterministically using YAML clauses, Python check functions, or manual-evidence uploads. **Invariant:** missing, stale (`max_evidence_age_hours`), `partial`, or `error` evidence **always** evaluates to `unknown` — never `pass`. AI never decides status.
5. **Report** — Results upsert into `findings` and append transitions to `finding_history`. Overview computes posture score per framework (share of controls where **all** findings pass).
6. **Act & Export** — Users assign owners, add triage notes, upload policy files, re-check controls, request assistive PII-redacted AI explanations/mappings, and export CSV/JSON reports containing `evidence_ids`, citations, and SHA-256 checksums. Every mutation writes to append-only `audit_events`.

---

## Directory Tree (`sampati-ce`)

```text
sampati-ce/                        # AGPL-3.0 Community Edition repository
├── .dockerignore                  # Clean build context ignore list
├── .env.example                   # Template (no demo org defaults, no real secrets)
├── .github/                       # CI (Backend + Postgres RLS + AI evals + Frontend + Docker + Security) & DCO check
├── README.md                      # Repository overview & quickstart
├── LICENSE                        # GNU AGPL-3.0
├── LICENSES.md                    # Open-core boundary explanation
├── NOTICE                         # Copyright & attribution notice
├── CONTRIBUTOR_LICENSE_AGREEMENT.md # One-way CLA (with DCO compatibility)
├── CONTRIBUTING.md                # Contributor guide & quality gates
├── CODE_OF_CONDUCT.md             # Contributor Covenant v2.1
├── SECURITY.md                    # Vulnerability disclosure policy
├── CHANGELOG.md                   # Release history
├── Makefile                       # Common dev & verification shortcuts (`make check-all`)
├── docker-compose.yml             # postgres, redis, migrate, api, worker, frontend
├── infra/postgres/
│   └── init-app-role.sh           # Creates NOSUPERUSER NOBYPASSRLS `sampati_app` role
├── docs/
│   ├── README.md                  # Docs index
│   ├── handbook/                  # This engineering handbook (`01`–`07`)
│   ├── adr/                       # ADR-0001..0005
│   ├── openapi.json               # Generated FastAPI OpenAPI spec
│   ├── threat-model.md            # OWASP ASVS L2-aligned threat model
│   └── contributor-licensing.md
├── backend/
│   ├── Dockerfile                 # Production default: zero fixture/demo plugins
│   ├── alembic.ini
│   ├── alembic/versions/          # 0001 (schema+RLS), 0002 (hardening), 0003 (auth defs), 0004 (ev FK)
│   ├── evals/                     # Synthetic CI eval sets (never loaded into DB)
│   ├── src/sampati_ce/
│   │   ├── config.py              # Pydantic Settings (`SAMPATI_*`) + prod secret guards
│   │   ├── logging.py             # Structured JSON structlog + secret redaction processor
│   │   ├── telemetry.py           # In-memory Prometheus/OpenMetrics counter registry
│   │   ├── cli.py                 # bootstrap, sync-plugins, export-openapi, rotate-encryption-keys, run-ai-evals
│   │   ├── db/                    # SQLAlchemy 2.0 async base, 16 models, tenant RLS session
│   │   ├── core/                  # crypto, security, audit, plugin_loader, normalizer,
│   │   │                          # rule_evaluator, pipeline, exporters, storage, rate_limit, extensions
│   │   ├── worker/                # ARQ WorkerSettings + durable tasks & cron dispatch
│   │   ├── ai/                    # pii_redactor, providers, config_store, retrieval, assistant, evals
│   │   └── api/                   # app factory, deps, schemas, routes/ (10 routers)
│   └── tests/                     # 22+ tests (unit, vertical slice, isolation, worker, lifecycle, RLS)
└── frontend/
    ├── Dockerfile                 # Multi-stage Next.js standalone, non-root UID 1001
    ├── next.config.ts             # standalone output + security headers
    ├── eslint.config.mjs          # ESLint 9 flat config + typescript-eslint
    ├── tailwind.config.ts         # VayuX design tokens (#1A3A6B, #F2A33A, Carlito)
    ├── src/i18n/                  # Externalized strings (en.json)
    ├── src/lib/                   # api-client.ts, auth-context.tsx, openapi.types.ts, openapi.generated.d.ts
    ├── src/components/            # AppShell, SchemaConfigForm, FindingDrawer, PostureRing, badges
    ├── src/app/                   # /, /login, /findings, /controls, /plugins, /evidence, /exports, /settings
    └── tests/e2e/                 # Playwright E2E vertical slice spec
```

Companion SDK repository ([`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk), MIT):

```text
sampati-plugin-sdk/
├── pyproject.toml                 # Package metadata, ruff/mypy/pytest/coverage config
├── schemas/                       # Frozen v1 JSON Schemas (zero-drift checked in CI)
├── src/sampati_sdk/               # Base classes, CLI (`init`, `validate`, `export-schemas`), schemas, resilience, security, testing
├── examples/                      # Contract-test fixtures ONLY (NOT installed in prod!)
└── tests/                         # 15 pytest tests (81.94% coverage)
```

---

## Enterprise Extension Hook (`AppExtensionHooks`)

To keep AGPL-3.0 CE completely free of proprietary code while letting a private PCL Enterprise package extend it cleanly, [`backend/src/sampati_ce/core/extensions.py`](../../backend/src/sampati_ce/core/extensions.py) exposes:

```python
from sampati_ce.api.app import create_app
from sampati_ce.core.extensions import AppExtensionHooks

app = create_app(
    hooks=AppExtensionHooks(
        extra_routers=[ee_sso_router, ee_auditor_portal_router],
        startup_callbacks=[ee_init_license],
    )
)
```

---

## Architecture Decision Records (ADRs)

1. [ADR-0001 — Tech Stack & Open-Core Licensing](../adr/0001-tech-stack-and-licensing.md)
2. [ADR-0002 — Job Queue: ARQ over Celery](../adr/0002-job-queue-arq.md)
3. [ADR-0003 — Rules Language: Declarative YAML + Python Check Functions](../adr/0003-rules-language-yaml-python.md)
4. [ADR-0004 — Frozen v1 Contracts (Manifest, Evidence, Control)](../adr/0004-frozen-schemas-v1.md)
5. [ADR-0005 — Security, Credential Handling, Auditability & Multi-Tenancy](../adr/0005-security-and-multi-tenancy.md)
