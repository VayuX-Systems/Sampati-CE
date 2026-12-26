# Sampati Community Edition (`sampati-ce`)

India-first, open-core compliance automation platform (**GNU AGPL-3.0**) by [VayuX Systems LLP](https://vayuxsystems.com).

> **Modularity principle:** *Plugins do the work. The core engine and dashboard never hard-code a platform (AWS, GitHub, Zoho…) or a law (DPDP, ISO 27001, SOC 2…).*

---

## Companion Repositories (Open-Core Architecture)

| Repository | License | Purpose |
|---|---|---|
| **`sampati` / `sampati-ce`** *(this repo)* | **GNU AGPL-3.0** | Core engine, FastAPI `/v1` REST API, ARQ worker, PostgreSQL 16 + `FORCE RLS` schema, Next.js 15 dashboard, local auth (`admin`/`editor`/`viewer`), CSV/JSON exports with SHA-256 checksums, and assistive BYOK/Ollama AI layer. |
| [`sampati-sdk` (`sampati-plugin-sdk`)](https://github.com/VayuX-Systems/sampati-sdk) | **MIT** | Frozen v1 JSON Schemas, `PlatformPlugin` / `CompliancePlugin` base classes, resilience & secret-scrubbing utilities, contract test harness, and `sampati-sdk` CLI. |
| `sampati-enterprise` *(private repo)* | **PCL** | Multi-entity CA/CS console, scoped auditor portal, SAML/OIDC SSO, granular RBAC, signed evidence packs, and Helm charts extending CE via [`AppExtensionHooks`](backend/src/sampati_ce/core/extensions.py). |

---

## Architecture at a Glance

```mermaid
flowchart LR
    EXT["External Systems<br/>(AWS, GitHub, Zoho...)"] --> PP["Platform Plugins<br/>(entry_points: sampati.platform_plugins)"]
    PP --> CORE["Core Engine (FastAPI + ARQ Worker)<br/>loader · scheduler · normalizer · rule evaluator"]
    CP["Compliance Plugins<br/>(entry_points: sampati.compliance_plugins)"] --> CORE
    CORE --> DB["PostgreSQL 16 + pgvector<br/>JSONB · FORCE RLS · immutable triggers"]
    CORE --> REDIS["Redis 7<br/>ARQ job queue & cron"]
    CORE --> BLOB["Blob Storage<br/>LocalFilesystemStorage (CE)"]
    CORE --> AI["AI Layer (BYOK / Ollama)<br/>Indian PII redactor · assistive only"]
    UI["Next.js 15 Dashboard<br/>(OpenAPI client · dynamic forms)"] --> CORE
```

### What's Included in Community Edition

- **Core engine ([`backend/`](backend/)):** Python 3.12, FastAPI, Pydantic v2, SQLAlchemy 2.0 async, Alembic (`0001`–`0004`), PostgreSQL 16 (`JSONB` + `FORCE ROW LEVEL SECURITY` under non-superuser `sampati_app` + immutable `evidence` and `audit_events` triggers), Redis 7 + **ARQ** worker.
- **Deterministic rule evaluator:** Declarative YAML clauses + Python check functions + manual-evidence policy uploads. Missing, stale, `partial`, or `error` evidence **always** evaluates to `unknown` (never `pass`).
- **Credential security:** `MultiFernet` envelope encryption at rest in `encrypted_secrets`, zero-downtime key rotation (`sampati-ce rotate-encryption-keys`), and automatic secret redaction across logs and evidence.
- **Dashboard ([`frontend/`](frontend/)):** Next.js 15 App Router, React 19, TypeScript, Tailwind CSS with VayuX tokens (`#1A3A6B`, `#F2A33A`, `Carlito`), dynamic plugin config forms rendered from manifests, and externalized i18n strings.
- **Access control (CE):** Argon2id passwords, HS256 JWTs with `jti` revocation denylist, login rate limiting, CSRF `Origin` checks, and backend-enforced roles (`admin`, `editor`, `viewer`).
- **Exports (CE):** CSV and JSON exports carrying `evidence_ids`, citations, and SHA-256 checksums.
- **Assistive AI (BYOK / Ollama):** Provider-agnostic adapter (`openai`, `anthropic`, `ollama`, or offline template) with Verhoeff-checked Indian PII redaction (`GSTIN`, `PAN`, `AADHAAR`, `EMAIL`, `PHONE_IN`) before outbound prompts. AI never decides `pass` or `fail`.

---

## One-Command Self-Host (Docker Compose)

> **Note:** Until `sampati-sdk` is published on PyPI, push or ensure access to [`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk) (default `SAMPATI_SDK_SPEC` in [`backend/Dockerfile`](backend/Dockerfile)), or pass a custom wheel/package spec via `SAMPATI_SDK_SPEC`.

```bash
cp .env.example .env
# Generate and set POSTGRES_PASSWORD, POSTGRES_APP_PASSWORD,
# SAMPATI_ENCRYPTION_KEYS, and SAMPATI_JWT_SECRET in .env:
python3 -c "from cryptography.fernet import Fernet; print(Fernet.generate_key().decode())"
python3 -c "import secrets; print(secrets.token_urlsafe(48))"

docker compose up --build -d
```

Open `http://localhost:3000` to initialize your organization and first admin user (clean production boot — zero demo plugins or pre-filled secrets), and `http://localhost:8000/docs` for the interactive `/v1` OpenAPI spec.

---

## Local Development

```bash
# Backend (assuming sibling checkout ../sampati-plugin-sdk, or install from GitHub/PyPI)
cd backend
uv venv .venv --python 3.12
uv pip install --python .venv/bin/python \
  -e ../../sampati-plugin-sdk \
  -e ../../sampati-plugin-sdk/examples/reference-platform \
  -e ../../sampati-plugin-sdk/examples/reference-compliance \
  -e ".[dev]"
.venv/bin/ruff check src tests alembic
.venv/bin/mypy src
.venv/bin/pytest --cov=sampati_ce --cov-fail-under=75
.venv/bin/sampati-ce run-ai-evals --eval-dir evals

# Export OpenAPI spec & regenerate typed frontend definitions
cd .. && make gen-api

# Frontend
cd frontend
npm install
npm run lint
npm run typecheck
npm run build
npm run dev
```

Or run `make check-all` from the repository root.

---

## Documentation Index

- **[Engineering Handbook (`docs/README.md`)](docs/README.md)** — Full developer guides (`01`–`07`)
- **[Architecture Decision Records (`docs/adr/`)](docs/adr/)** — `ADR-0001` through `ADR-0005`
- **[OpenAPI 3.1 Spec (`docs/openapi.json`)](docs/openapi.json)** — Generated FastAPI schema
- **[Threat Model (`docs/threat-model.md`)](docs/threat-model.md)** — OWASP ASVS Level 2 security mitigations
- **[Contributor & Open-Core Licensing Guide](docs/contributor-licensing.md)**

---

## Governance, Licensing & Contributing

- **License:** [GNU AGPL-3.0](LICENSE) — see [LICENSES.md](LICENSES.md) and [NOTICE](NOTICE)
- **Contributor License Agreement (CLA):** [CONTRIBUTOR_LICENSE_AGREEMENT.md](CONTRIBUTOR_LICENSE_AGREEMENT.md) (one-way grant; contributors receive no licensing rights; DCO `git commit -s` required)
- **Contributing Guide:** [CONTRIBUTING.md](CONTRIBUTING.md)
- **Code of Conduct:** [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- **Security Policy:** [SECURITY.md](SECURITY.md) (`contact@vayuxsystems.com`)
- **Changelog:** [CHANGELOG.md](CHANGELOG.md)
