<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/brand/logo-lockup-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="./docs/brand/logo-lockup-light.svg">
    <img src="./docs/brand/logo-lockup-light.svg" alt="Sampati — Compliance, Proven" width="340">
  </picture>
</p>

# Sampati Community Edition (`sampati-ce`)

[![CI](https://github.com/VayuX-Systems/Sampati-CE/actions/workflows/ci.yml/badge.svg)](https://github.com/VayuX-Systems/Sampati-CE/actions/workflows/ci.yml)
[![Docker](https://github.com/VayuX-Systems/Sampati-CE/actions/workflows/docker.yml/badge.svg)](https://github.com/VayuX-Systems/Sampati-CE/actions/workflows/docker.yml)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/License-AGPL--3.0--or--later-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-core%20engine-orange.svg)](backend/)
[![GitHub stars](https://img.shields.io/github/stars/VayuX-Systems/Sampati-CE?style=social)](https://github.com/VayuX-Systems/Sampati-CE/stargazers)
[![GitHub issues](https://img.shields.io/github/issues/VayuX-Systems/Sampati-CE)](https://github.com/VayuX-Systems/Sampati-CE/issues)
[![Setup manual](https://gitmanual.com/VayuX-Systems/Sampati-CE/badge.svg)](https://gitmanual.com/VayuX-Systems/Sampati-CE)

**Sampati** is an open-source compliance tool by **VayuX Systems** — an India-first, local-first, open-core compliance automation platform (**`AGPL-3.0-or-later`**) built with **Rust + JavaScript/TypeScript** by [VayuX Systems LLP](https://vayuxsystems.com).

## Pre-installed CE Compliance Packs

Eight Community Edition compliance packs ship pre-installed and are discovered on startup:

| Pack | Framework |
|---|---|
| DPDP | India's Digital Personal Data Protection Act |
| CERT-In | CERT-In Directions |
| ISO 27001 | ISO/IEC 27001 |
| NIST CSF | NIST Cybersecurity Framework |
| CIS | CIS Controls |
| GDPR | EU General Data Protection Regulation |
| Essential Eight | ASD Essential Eight |
| IT SPDI | India's IT (SPDI) Rules |

Controls are mapped to official sources. Sampati helps you organise controls, evidence and evaluations — it is not legal advice, an audit, or a certification, and it does not by itself make an organisation compliant. Always confirm obligations against the official source text and qualified legal/compliance advice.

## Screenshots

Captured from the built-in Demo workspace with fictional sample data.

![Sampati Compliance Overview dashboard with the Monolith mark in the ink sidebar](docs/images/dashboard-overview.png)
*Compliance Overview — Monolith mark in the ink sidebar, common-control and framework-row posture, control counts by status and the 30-day posture trend.*

![Sampati Plugins page showing the bundled compliance packs](docs/images/compliance-plugins.png)
*Plugins — Platform Plugins and Compliance Controls tabs with the eight bundled compliance packs in the installed catalog.*

![Sampati Findings page with status and severity badges](docs/images/findings.png)
*Findings — evaluated controls with status, severity, resource, owner and last-seen time, filterable by status, severity, framework and remediation state.*

![Sampati Exports page with PDF, CSV and JSON report preview and history](docs/images/exports.png)
*Exports — framework and status scope selection, live pre-export preview, one-click PDF/CSV/JSON downloads and checksum-verified export history.*

## 55+ verified plugins

**55+ verified plugins** — the official plugins maintained in the [Sampati-Plugins](https://github.com/Sampati-Plugins) organisation. Plugins published outside that organisation are unverified until maintainer review. "Verified" means official and maintained by VayuX Systems; it does not mean every plugin has been tested against a live vendor account. They cover cloud and infrastructure, identity and access, developer tools and CI/CD, security, observability, CRM and support, payments and billing, productivity, communications, and accounting — including India tools such as Tally, Razorpay, MSG91, and Zoho. Every verified plugin is read-only: it collects evidence from a platform and never changes settings on it. Browse the full list by category in the [Sampati-Plugins organisation](https://github.com/Sampati-Plugins).

> **Modularity principle:** *Plugins do the work. The core engine and dashboard never hard-code a platform (AWS, GitHub, Zoho…) or a law (DPDP, ISO 27001, SOC 2…).*

---

## Companion Repositories (Open-Core Architecture)

| Repository | License | Purpose |
|---|---|---|
| **`Sampati-CE` (`sampati-ce`)** *(this repo)* | **`AGPL-3.0-or-later`** | Rust (`axum` + embedded SQLite + Tokio worker) core engine, `/v1` REST API, deterministic rule evaluator, Next.js 15 TypeScript dashboard, single local admin auth (multi-user roles are Enterprise Edition), PDF/CSV/JSON audit exports with SHA-256 checksums, and assistive BYOK/Ollama AI layer. |
| [`Sampati-Plugins`](https://github.com/Sampati-Plugins) | **MIT** | 55+ verified plugins — the official read-only evidence collectors for Sampati, from AWS, GitHub, Google Workspace, and Microsoft 365 to Tally, Razorpay, MSG91, and Zoho. Plugins published outside that organisation are unverified until maintainer review. |
| [`sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk) | **MIT** | Dual SDK (`@sampati/sdk` TypeScript/Node + `sampati-sdk` Rust crate), frozen v1 JSON schemas (`manifest`, `evidence`, `control`, `plugin-protocol`, `marketplace-listing`), secret redaction & resilience utilities, CLI scaffolding, and the curated commit/SHA-256 verified Plugin Marketplace. |
| `Sampati-EE` *(private repo)* | **PCL** | Multi-entity CA/CS console, scoped auditor portal, SAML/OIDC SSO, granular RBAC, signed evidence packs, and Helm charts extending CE via [`AppExtensionHooks`](backend/crates/sampati-core/src/core/extensions.rs). |

---

## Architecture at a Glance

```mermaid
flowchart LR
    EXT["External Systems<br/>(AWS, GitHub, Zoho...)"] --> PP["Platform Plugins (JS/TS or Rust)<br/>(subprocess host)"]
    PP -->|"stdin/stdout JSON v1"| CORE["Rust Core Engine (Axum + Tokio)<br/>loader · scheduler · normalizer · rule evaluator"]
    CP["Compliance Plugins (YAML + JS/TS or Rust)<br/>controls/*.yaml + evaluate_check"] --> CORE
    CORE --> DB["Embedded SQLite (WAL)<br/>immutable triggers · TenantScope"]
    CORE --> BLOB["LocalFilesystemStorage<br/>manual evidence blobs"]
    CORE --> AI["AI Layer (BYOK / Ollama)<br/>Verhoeff PII redactor · assistive only"]
    UI["Next.js 15 Dashboard (TypeScript)<br/>OpenAPI client · schema forms"] --> CORE
```

### What's Included in Community Edition

- **Fast, lightweight Rust core engine ([`backend/`](backend/)):** `axum` REST server, `tokio` async background worker & 6-hourly UTC cron scheduler, `rusqlite` bundled SQLite (WAL mode, zero external database server or external DB network calls), `BEFORE UPDATE`/`BEFORE DELETE` immutability triggers on `evidence` and `audit_events`, and typed `TenantScope { org_id, entity_id }` isolation.
- **Subprocess JS/TS & Rust plugin host:** Platform and compliance plugins run as child processes (`env_clear()`, 30s timeout) over the frozen v1 stdin/stdout JSON protocol defined in [`VayuX-Systems/sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk). **Security note:** on Linux (kernel 6.7+, Landlock ABI 4+) plugins run in an OS sandbox — they cannot read the database, other plugins' data or host secrets, write only to a private scratch directory, and reach only their manifest-declared `allowed_hosts` over HTTPS through an egress proxy, under CPU/memory/output/time limits. On macOS/Windows native installs there is no OS sandbox yet. See [`docs/plugin-isolation.md`](docs/plugin-isolation.md).
- **Deterministic rule evaluator:** Declarative YAML clauses (`eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `in`, `not_in`, `contains`, `not_contains`, `exists`, `not_exists`, `regex`) + subprocess `check_function` hooks + manual-evidence policy uploads. Missing, stale, `partial`, or `error` evidence **always** evaluates to `unknown` (never `pass`).
- **Credential security:** AES-256-GCM envelope encryption via `KeyRing` in `encrypted_secrets`, zero-downtime key rotation (`sampati-ce rotate-encryption-keys`), and automatic secret redaction across evidence and audit logs.
- **Dashboard ([`frontend/`](frontend/)):** Next.js 15 App Router, React 19, TypeScript, Tailwind CSS with VayuX tokens (`#101014`, `#FAFAF7`, `#C8102E`, `Carlito`), dynamic plugin config forms rendered from manifests, and externalized i18n strings with locale plumbing (`frontend/src/i18n/`: cookie/Accept-Language resolution drives `<html lang>`, direction and Intl formatting; English UI today, translations welcome as reviewed `<locale>.json` catalogues with English fallback).
- **Demo mode:** **Explore the demo** on the first-run screen (or in the sidebar once signed in) opens a separate sample workspace filled with fictional data, so you can see a posture, a failing control and an export before connecting anything. It is labelled on every page, kept in its own database, and can be reset or removed at any time.
- **Observability (CE):** Request IDs, `/healthz` + `/readyz` health endpoints, and Prometheus `/metrics` (structured JSON log formatter and OTLP tracing export are planned).
- **Applicability wizard:** A three-question page (**Which packs apply?**) that sorts the installed packs by how their declared scope fits your answers and shows the reasons. It is a starting point for scoping, not legal advice.
- **Access control (CE):** Argon2id passwords, HS256 JWTs with `jti` revocation denylist, login rate limiting, and CSRF `Origin` checks. **Community Edition is single-admin by design** — one local admin account per instance. Multi-user access with roles (RBAC), SSO/SAML/OIDC, and auditor access live in the Enterprise Edition. There is no email password reset and no second factor in CE: a locked-out owner with server access recovers with `sampati-ce reset-admin-password`, which also revokes every existing session — see [Admin password recovery](docs/password-recovery.md).
- **Exports (CE):** One-click framework-scoped **PDF**, neutralized **CSV** (formula-injection safe), and **JSON** compliance reports carrying resolved evidence references, SHA-256 content hashes, regulatory citations, and report-level SHA-256 checksums.
- **Assistive AI (BYOK / Ollama):** Provider-agnostic adapter (`openai`, `anthropic`, `ollama`, or offline deterministic retrieval) with Verhoeff-checked Indian PII redaction (`GSTIN`, `PAN`, `AADHAAR`, `EMAIL`, `PHONE_IN`) before outbound prompts. AI never sets `pass` or `fail`.

### Exports (PDF / CSV / JSON)

- **How to export:** Open **Exports** (`/exports`), pick a framework (or *All frameworks*) and optional status scope, and choose **Export PDF**, **Export CSV**, or **Export JSON** to generate and download immediately. Compact **PDF** and **CSV** quick-export actions are also available on each framework card on **Compliance Overview** (`/`). Before generating, the **preview** shows how many rows the scope contains, how many are still unknown or never evaluated, and whether the report can honestly be called audit-ready: a report that is mostly unknown controls is labelled **Not audit-ready yet** in the preview, the PDF and the JSON, never audit-ready. A mistyped framework or status fails with an error listing the valid values instead of producing an empty report, and a scope with no matching rows cannot be exported. Every generated export is recorded in **Export history** with its scope, row count, SHA-256 checksum, expiry date and re-download action. Stored exports expire and are deleted after 90 days, can be deleted earlier from the history, are checksum-verified before every download, and every download is recorded in the audit log. JSON exports carry the same metadata, citations, evidence references and unevaluated controls as PDF and CSV.
- **PDF report contents:** Multi-page A4 report generated directly from the same compliance snapshot as CSV, containing organization/entity and framework metadata, an executive summary (posture score, pass/fail/partial/unknown counts, and severity breakdown), control assessment details (including unevaluated controls as `unknown`, owners, citations, and evidence references), a deduplicated evidence reference appendix (collected, manual, expired, and missing evidence with SHA-256 hashes), and a footer with the report ID and page numbers on every page.
- **PDF script support:** Latin text uses standard PDF Type1 fonts. Devanagari, Bengali, Gurmukhi, Gujarati, Oriya, Tamil, Telugu, Kannada and Malayalam text (and the ₹ rupee sign) is shaped with HarfBuzz rules and rendered with subsetted embedded Noto Sans fonts (SIL Open Font License 1.1), including a ToUnicode map so Hindi and other supported-script text copies and extracts correctly. Characters in scripts that are not supported yet (for example Arabic/Urdu, Chinese, or Latin Extended) are marked as `?` and flagged via a visible **Text Normalization Notice** in the PDF; export **CSV** or **JSON** to preserve original UTF-8 text for those. Extremely tall individual table rows exceeding a single A4 printable page height may clip at the bottom margin rather than splitting mid-row across pages.

---

## One-Command Self-Host (Docker or Direct Native Install)

Install interactively with automatic **AES-256-GCM & JWT secret generation**, terminal `.env` configuration, and choice of **Docker** (prebuilt GHCR images or local build, plus optional Caddy automatic HTTPS) or **Direct Native Build** (`sampati-ce` + Next.js + `sampati-ctl`):

### Prerequisites

| Install method | You need |
|---|---|
| **Docker** (recommended) | Docker Engine or Docker Desktop with the Compose v2 plugin (`docker compose version`), plus `curl` or `git`. Building images locally instead of pulling them adds a few minutes for the Rust compile. |
| **Direct native** | Rust toolchain (`cargo`/`rustc`, edition 2024 — install via [rustup](https://rustup.rs)), Node.js 20+ with `npm` (22 LTS recommended), a C compiler (`build-essential`/`gcc`, or Xcode Command Line Tools on macOS) and `git`. |

By default the dashboard is published on host port **3000** and the API on **127.0.0.1:8000**. If either port is already in use, see [Troubleshooting](#troubleshooting-the-first-install) before you start.

### Linux & macOS (Bash)

```bash
curl -fsSL https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/main/scripts/install.sh | bash
```

Or from a cloned repository:

```bash
./scripts/install.sh
# Non-interactive flags are also supported, e.g.:
# ./scripts/install.sh --mode docker --source pull --yes
# ./scripts/install.sh --mode native --dir /opt/sampati --yes
# Port 8000 already taken on this host? Pick another API port:
# SAMPATI_API_PORT=8001 ./scripts/install.sh --mode docker --source pull --yes
```

When run from a clone, the Docker installer writes `.env` into the repository root (or into `--dir` if given) and prints the exact `docker compose --env-file … -f …` command to manage the stack afterwards.

The installer installs the pinned release it announces (currently `v0.1.4-beta`): Docker pull uses that image tag, native and Docker-build modes check out that release tag, and re-running the installer upgrades `SAMPATI_VERSION` in your existing `.env` without touching secrets. It reports success only after health checks pass (a failed start prints container logs), then tells you where the bootstrap token is, where to sign in and where the demo is. Unknown settings in `.env`, and settings the chosen mode cannot honour, warn by name instead of being ignored silently.

### Windows (PowerShell 5.1 or 7+)

Run in **PowerShell** (Docker Desktop recommended on Windows; direct native mode requires Rust + Visual Studio C++ Build Tools + Node.js 20+):

```powershell
irm https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/main/scripts/install.ps1 | iex
```

With non-interactive parameters (or from a cloned repository):

```powershell
# Remote one-liner with options:
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/main/scripts/install.ps1))) -Mode docker -Source pull -Yes

# From a local clone:
# .\scripts\install.ps1 -Mode docker -Source pull -Yes
# .\scripts\install.ps1 -Mode native -Dir "$env:LOCALAPPDATA\Sampati" -Yes
```

<details>
<summary>Manual Docker Compose Setup (without installer)</summary>

```bash
cp .env.example .env
```

Edit `.env` and change these four lines (the placeholder secrets shipped in `.env.example` are rejected when `SAMPATI_ENV=production`):

```bash
SAMPATI_ENV=production
# Keep the "v1:" version prefix in front of the key:
SAMPATI_ENCRYPTION_KEYS=v1:<output of: openssl rand -base64 32>
SAMPATI_JWT_SECRET=<output of: openssl rand -base64 48>
SAMPATI_API_KEY_DIGEST_SECRET=<output of: openssl rand -base64 48>
```

If host port 8000 or 3000 is already in use, also add `SAMPATI_API_PORT=8001` and/or `SAMPATI_WEB_LISTEN=3001` to `.env`. Then build and start:

```bash
docker compose up --build -d
docker compose ps          # core should be "healthy", frontend "Up"
```

The first build compiles the Rust core engine and takes a few minutes; later starts are instant. Back up `.env` — losing `SAMPATI_ENCRYPTION_KEYS` makes stored plugin credentials unreadable, and losing `SAMPATI_API_KEY_DIGEST_SECRET` invalidates issued API keys.

</details>

Open `http://localhost:3000` (or your configured HTTPS domain) to complete **First-Run Setup** (initialize your organization and admin account on a completely clean production database — no fake data; the eight bundled CE compliance packs in `backend/plugins/` are pre-installed and discovered on startup), then install platform or compliance plugins directly from the **Plugins** page via the Marketplace, `.tar.gz`/`.zip` package upload, or declarative YAML pack upload (persisted in `sampati_plugins:/app/plugins` or `<install_dir>/plugins`).

### Verify the install

```bash
curl http://127.0.0.1:8000/healthz
# {"edition":"community","service":"sampati-ce","status":"ok"}
```

(Use your `SAMPATI_API_PORT` if you changed it.) Opening the dashboard on a fresh install shows **First-Run Setup · Step 1 of 2**: enter your organization, primary entity, industry, and an administrator name, email and password (minimum 10 characters), then choose **Create workspace**. You land on the **Compliance Overview** with the bundled packs' controls already listed under **Controls**.

### Troubleshooting the first install

| Symptom | Cause and fix |
|---|---|
| `permission denied: ./scripts/install.sh` | The script is not marked executable in your checkout. Run `chmod +x scripts/install.sh` or `bash scripts/install.sh`. |
| `Bind for 0.0.0.0:8000 failed: port is already allocated` (or the same for 3000) | Another service owns the port. Set `SAMPATI_API_PORT=8001` and/or `SAMPATI_WEB_LISTEN=3001` in `.env` and re-run `docker compose up -d`. With the installer, pass `SAMPATI_API_PORT=8001` in the environment and give the dashboard URL with the port you want (e.g. `http://localhost:3001`). Re-running the installer this way also updates the port in a `.env` it wrote earlier; your secrets are kept. |
| Dashboard loads but saving anything fails with `CSRF origin validation failed` (HTTP 403) | The dashboard is being opened from a different host than the API expects (for example a changed port or hostname in a split deployment). Same-host reverse-proxy setups are allowed automatically; otherwise set `SAMPATI_CORS_ORIGINS` to the exact URL you open (e.g. `http://localhost:3001`) and restart. |
| `Set SAMPATI_ENCRYPTION_KEYS in .env` / `Set SAMPATI_JWT_SECRET in .env` | `.env` is missing or Compose is not reading it. Run Compose from the directory that contains `.env`, or pass `--env-file <path>/.env`. |
| `core` container keeps restarting | Run `docker compose logs core`. In production mode the engine refuses to start with placeholder or short secrets; regenerate them as shown above. |
| `failed to authorize` / `DeadlineExceeded` while building | A transient registry (Docker Hub) timeout while fetching base images. Re-run the same command. |
| Start again from an empty database | `docker compose down -v` removes the containers **and** the `sampati_data` / `sampati_plugins` volumes. This deletes all data. |

> **Branching & Maintainer Release Note:** All work lands on the **`main`** branch through a green pull request; there is no long-lived development branch. CI test workflows ([`ci.yml`](.github/workflows/ci.yml), [`dco.yml`](.github/workflows/dco.yml)) run on pull requests and pushes to `main`, while [`docker.yml`](.github/workflows/docker.yml) builds multi-arch `ghcr.io` images natively (`linux/amd64` + `linux/arm64`) on release tags (for example `git tag v0.1.4-beta`) or manual runs. A release is a tag on `main`. After the very first push, set both GHCR packages (`sampati-ce` and `sampati-web`) to **Public** in GitHub package settings so pilot hosts can `docker pull` without credentials.

---

## Local Development

Requires the Rust toolchain and Node.js 20+ (see [Prerequisites](#prerequisites)).

**Run the app from source** (two terminals):

```bash
# Terminal 1 — Rust core engine on port 8000. With no .env, development mode stores data
# in backend/data, loads the bundled packs from backend/plugins, and generates ephemeral
# secrets on every start (sessions and stored plugin credentials do not survive a restart).
cd backend
cargo run --bin sampati-ce -- serve

# Terminal 2 — Next.js dashboard on http://localhost:3000 (proxies /v1/* to the engine)
cd frontend
npm install
npm run dev
```

**Run the quality gates:**

```bash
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

# Companion SDK & Marketplace validator (optional sibling checkout of sampati-plugin-sdk)
cd ../../sampati-plugin-sdk && npm ci && npm run build && npm test && npm run validate
```

Or run `make check-all` from the repository root.

---

## Documentation Index

- **[Engineering Handbook (`docs/handbook/`)](docs/handbook/README.md)** — Developer guides (`01`–`07`)
- **[Architecture Decision Records (`docs/adr/`)](docs/adr/)** — `ADR-0001` through `ADR-0006`
- **[OpenAPI 3.1 Spec (`docs/openapi.json`)](docs/openapi.json)** — Generated REST API contract
- **[Compliance Glossary — Hinglish + English (`docs/glossary-hinglish.md`)](docs/glossary-hinglish.md)** — GRC terms explained simply for Indian SMB users
- **[Backup & Restore (`docs/backup-restore.md`)](docs/backup-restore.md)** — Consistent snapshot, verified restore and data export commands
- **[Install, Upgrade & Backup (`docs/install-upgrade-backup.md`)](docs/install-upgrade-backup.md)** — Automatic pre-migration backups, downgrade refusal and service control
- **[Data Erasure & Retention (`docs/data-erasure-and-retention.md`)](docs/data-erasure-and-retention.md)** — Hash-chained audit log, lawful erasure and its honest local-first limits
- **[First Evidence (`docs/first-evidence.md`)](docs/first-evidence.md)** — Bundled local collector, manual evidence and which connector each control needs
- **[Pricing & CE vs EE (`docs/pricing.md`)](docs/pricing.md)** — Transparent pricing and edition comparison
- **[Threat Model (`docs/threat-model.md`)](docs/threat-model.md)** — Security mitigations & local-first invariants
- **[Contributing (`CONTRIBUTING.md`)](CONTRIBUTING.md) & [CLA (`CONTRIBUTOR_LICENSE_AGREEMENT.md`)](CONTRIBUTOR_LICENSE_AGREEMENT.md)** — DCO + one-way CLA (zero licensing rights granted to contributors)

---

## Community & Support

- **Questions and help:** see [`SUPPORT.md`](SUPPORT.md) before opening an issue.
- **Bugs and features:** use the [issue templates](https://github.com/VayuX-Systems/Sampati-CE/issues/new/choose). For a wrong or missing control mapping, use the *Compliance Pack / Control Mapping* template and cite the official source.
- **Contributing:** read [`CONTRIBUTING.md`](CONTRIBUTING.md) — target the `main` branch, sign off every commit (DCO), and agree to the CLA.
- **Code of Conduct:** [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) applies to all project spaces.
- **Security:** never report vulnerabilities in public issues — follow [`SECURITY.md`](SECURITY.md).

If Sampati is useful to you, starring the repository helps other teams discover it.

## License

Sampati Community Edition is licensed under the **GNU Affero General Public License v3.0** — see [`LICENSE`](LICENSE), [`NOTICE`](NOTICE) and [`LICENSES.md`](LICENSES.md) for the full terms and third-party notices. Companion repositories may carry different licenses (see the table above).

## Contributors

Thanks to everyone whose pull request has been merged into this project.

[![Contributors](https://contrib.rocks/image?repo=VayuX-Systems/Sampati-CE)](https://github.com/VayuX-Systems/Sampati-CE/graphs/contributors)
