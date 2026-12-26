# Sampati Community Edition (`sampati-ce`)

India-first, local-first open-core compliance automation platform (**GNU AGPL-3.0**) built with **Rust + JavaScript/TypeScript** by [VayuX Systems LLP](https://vayuxsystems.com).

> **Modularity principle:** *Plugins do the work. The core engine and dashboard never hard-code a platform (AWS, GitHub, Zoho…) or a law (DPDP, ISO 27001, SOC 2…).*

---

## Companion Repositories (Open-Core Architecture)

| Repository | License | Purpose |
|---|---|---|
| **`sampati` / `sampati-ce`** *(this repo)* | **GNU AGPL-3.0** | Rust (`axum` + embedded SQLite + Tokio worker) core engine, `/v1` REST API, deterministic rule evaluator, Next.js 15 TypeScript dashboard, local RBAC auth (`admin`/`editor`/`viewer`), CSV/JSON exports with SHA-256 checksums, and assistive BYOK/Ollama AI layer. |
| [`sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk) | **MIT** | Dual SDK (`@sampati/sdk` TypeScript/Node + `sampati-sdk` Rust crate), frozen v1 JSON schemas (`manifest`, `evidence`, `control`, `plugin-protocol`, `marketplace-listing`), secret redaction & resilience utilities, CLI scaffolding, and the curated commit/SHA-256 verified Plugin Marketplace. |
| `sampati-enterprise` *(private repo)* | **PCL** | Multi-entity CA/CS console, scoped auditor portal, SAML/OIDC SSO, granular RBAC, signed evidence packs, and Helm charts extending CE via [`AppExtensionHooks`](backend/crates/sampati-core/src/core/extensions.rs). |

---

## Architecture at a Glance

```mermaid
flowchart LR
    EXT["External Systems<br/>(AWS, GitHub, Zoho...)"] --> PP["Platform Plugins (JS/TS or Rust)<br/>(isolated child processes)"]
    PP -->|"stdin/stdout JSON v1"| CORE["Rust Core Engine (Axum + Tokio)<br/>loader · scheduler · normalizer · rule evaluator"]
    CP["Compliance Plugins (YAML + JS/TS or Rust)<br/>controls/*.yaml + evaluate_check"] --> CORE
    CORE --> DB["Embedded SQLite (WAL)<br/>immutable triggers · TenantScope"]
    CORE --> BLOB["LocalFilesystemStorage<br/>manual evidence blobs"]
    CORE --> AI["AI Layer (BYOK / Ollama)<br/>Verhoeff PII redactor · assistive only"]
    UI["Next.js 15 Dashboard (TypeScript)<br/>OpenAPI client · schema forms"] --> CORE
```

### What's Included in Community Edition

- **Fast, lightweight Rust core engine ([`backend/`](backend/)):** `axum` REST server, `tokio` async background worker & 6-hourly UTC cron scheduler, `rusqlite` bundled SQLite (WAL mode, zero external database server or external DB network calls), `BEFORE UPDATE`/`BEFORE DELETE` immutability triggers on `evidence` and `audit_events`, and typed `TenantScope { org_id, entity_id }` isolation.
- **Isolated JS/TS & Rust plugin host:** Platform and compliance plugins run in isolated child processes (`env_clear()`, 30s timeout, zero direct DB or key access) over the frozen v1 stdin/stdout JSON protocol defined in [`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk).
- **Deterministic rule evaluator:** Declarative YAML clauses (`eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `in`, `not_in`, `contains`, `not_contains`, `exists`, `not_exists`, `regex`) + subprocess `check_function` hooks + manual-evidence policy uploads. Missing, stale, `partial`, or `error` evidence **always** evaluates to `unknown` (never `pass`).
- **Credential security:** AES-256-GCM envelope encryption via `KeyRing` in `encrypted_secrets`, zero-downtime key rotation (`sampati-ce rotate-encryption-keys`), and automatic secret redaction across evidence and audit logs.
- **Dashboard ([`frontend/`](frontend/)):** Next.js 15 App Router, React 19, TypeScript, Tailwind CSS with VayuX tokens (`#1A3A6B`, `#F2A33A`, `Carlito`), dynamic plugin config forms rendered from manifests, and externalized i18n strings.
- **Access control (CE):** Argon2id passwords, HS256 JWTs with `jti` revocation denylist, login rate limiting, CSRF `Origin` checks, and backend-enforced roles (`admin`, `editor`, `viewer`).
- **Exports (CE):** Neutralized CSV (formula-injection safe) and JSON exports carrying `evidence_ids`, citations, and SHA-256 checksums.
- **Assistive AI (BYOK / Ollama):** Provider-agnostic adapter (`openai`, `anthropic`, `ollama`, or offline deterministic retrieval) with Verhoeff-checked Indian PII redaction (`GSTIN`, `PAN`, `AADHAAR`, `EMAIL`, `PHONE_IN`) before outbound prompts. AI never sets `pass` or `fail`.

---

## One-Command Self-Host (Docker or Direct Native Install)

Install interactively with automatic **AES-256-GCM & JWT secret generation**, terminal `.env` configuration, and choice of **Docker** (prebuilt GHCR images or local build, plus optional Caddy automatic HTTPS) or **Direct Native Build** (`sampati-ce` + Next.js + `sampati-ctl`):

```bash
curl -fsSL https://raw.githubusercontent.com/VayuX-Systems/sampati/main/scripts/install.sh | bash
```

Or from a cloned repository:

```bash
./scripts/install.sh
# Non-interactive flags are also supported, e.g.:
# ./scripts/install.sh --mode docker --source pull --yes
# ./scripts/install.sh --mode native --dir /opt/sampati --yes
```

<details>
<summary>Manual Docker Compose Setup (without installer)</summary>

```bash
cp .env.example .env
# Set SAMPATI_ENV=production and replace SAMPATI_ENCRYPTION_KEYS & SAMPATI_JWT_SECRET:
openssl rand -base64 32
openssl rand -base64 48

docker compose up --build -d
```

</details>

Open `http://localhost:3000` (or your configured HTTPS domain) to complete **First-Run Setup** (initialize your organization and admin account on a completely clean production database — zero preloaded demo plugins or fake data), then install platform or compliance plugins directly from the **Plugins** page via the Marketplace, `.tar.gz`/`.zip` package upload, or declarative YAML pack upload (persisted in `sampati_plugins:/app/plugins` or `<install_dir>/plugins`).

> **Maintainer Release Note:** CI test workflows ([`ci.yml`](.github/workflows/ci.yml), [`dco.yml`](.github/workflows/dco.yml)) run manually via **workflow_dispatch**, while [`docker.yml`](.github/workflows/docker.yml) automatically builds and publishes multi-arch `ghcr.io` images only when pushing a release tag (`git tag v0.1.0 && git push origin v0.1.0`) or running manually. After the very first push, set both GHCR packages (`sampati-ce` and `sampati-web`) to **Public** in GitHub package settings so pilot hosts can `docker pull` without credentials.

---

## Local Development

```bash
# Companion SDK & Marketplace validator (optional sibling checkout)
cd ../sampati-sdk && npm ci && npm run build && npm test && npm run validate && cd ../sampati

# Backend (Rust core engine + CLI)
cd backend
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run --bin sampati-ce -- run-ai-evals --evals-dir evals

# Export OpenAPI spec & regenerate typed frontend definitions
cd .. && make gen-api

# Frontend (Next.js 15 + TypeScript)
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

- **[Engineering Handbook (`docs/handbook/`)](docs/handbook/README.md)** — Developer guides (`01`–`07`)
- **[Architecture Decision Records (`docs/adr/`)](docs/adr/)** — `ADR-0001` through `ADR-0005`
- **[OpenAPI 3.1 Spec (`docs/openapi.json`)](docs/openapi.json)** — Generated REST API contract
- **[Threat Model (`docs/threat-model.md`)](docs/threat-model.md)** — Security mitigations & local-first invariants
- **[Contributing (`CONTRIBUTING.md`)](CONTRIBUTING.md) & [CLA (`CONTRIBUTOR_LICENSE_AGREEMENT.md`)](CONTRIBUTOR_LICENSE_AGREEMENT.md)** — DCO + one-way CLA (zero licensing rights granted to contributors)
