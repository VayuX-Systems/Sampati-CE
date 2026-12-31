# Changelog

All notable changes to Sampati Community Edition (`sampati-ce`) will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed
- **Mappings are final:** common-control definitions surface as `active` and mappings are final across the API and dashboard, with auto-satisfaction applying wherever a mapping exists (`equivalent`/`subset` inherit, `superset` needs its delta, `related` stays informational). Pending-review labelling is removed everywhere; legacy `draft` values in shipped data files are normalised on load and sync. Unconfirmed machine suggestions still wait for an admin decision in the review queue.

### Added
- **Server-side pagination for dashboard lists:** `GET /v1/findings`, `GET /v1/controls`, `GET /v1/evidence` and `GET /v1/evidence/manual` now page in SQL (`limit`/`offset` or `page`/`per_page`, default 50) with filtering, search and sorting applied across the whole dataset before the limit; totals travel in `X-Total-Count`/`X-Total-Pages` headers and the body stays a plain array for existing clients. Evidence filtering no longer happens after an arbitrary cap, so older evidence stays reachable. New `GET /v1/controls/summary` serves catalogue aggregates and evidence-requirement coverage so the controls page loads one page at a time (requirement groups fetch members lazily). Findings render once responsively instead of mobile + desktop copies. List/overview GETs support gzip and ETag revalidation (`private, no-cache`); auth, secrets and downloads stay `no-store` and uncompressed.
- **Citation architecture:** framework metadata for the eight bundled packs (standard version, official source, licence class, review state) is seeded and served at `GET /v1/frameworks/metadata`; clause citations are factual IDs only and verbatim text is rejected in code for proprietary frameworks (customers read ISO/AICPA/PCI clauses in their own licensed copy). CE exposes exactly eight frameworks' crosswalk; EE unlocks 60+, and evidence keyed to common controls satisfies newly unlocked clauses with zero migration. Controls page and docs now separate mapping accuracy from verbatim regulatory text. See `docs/common-controls.md`.
- **Plugin auto-mapping:** a plugin that brings a list of controls now maps to the common control catalogue automatically on install/sync, with no manual configuration. Exact-ID declarations (`provides_controls` with `common_control_id`, `provides_common_controls`, or a pack `mapping_file`) map directly; strong title/keyword matches become suggested `related` mappings awaiting human confirmation and never auto-pass; weak or ambiguous matches wait in a review queue (`GET /v1/common-controls/review-queue`, admin resolve via `POST .../review-queue/{id}/resolve`) with no mapping at all; genuinely unique controls are added to the catalogue automatically with the source plugin recorded, so a later plugin needing the same control reuses it. Manifest gains optional `provides_controls`, `provides_common_controls`, `mapping_file` and `common_controls_version`; old manifests remain valid. See `docs/common-controls.md`.
- **Common control layer (backend):** 126 common-control definitions and 605 row-level mappings across the eight bundled packs ship as data and sync into SQLite; evaluation derives framework-requirement status from common controls (equivalent/subset inherit, superset needs its delta, related/unmapped stay direct) and materialises it into existing findings. New API: `GET /v1/common-controls`, `GET /v1/common-controls/{id}`, `GET /v1/common-controls/posture`, a `common_control_posture` headline in `GET /v1/overview`, and manual evidence uploads against a common control (`common_control_id`) so one upload is reused across frameworks. See `docs/common-controls.md`.
- **Dashboard i18n plumbing:** locale resolution (sidebar selector cookie → `Accept-Language` → English) drives `<html lang>`, text direction and Intl date/number formatting; English is the shipped catalogue today and other locales fall back to English strings until a reviewed translation lands.
- **Accessibility gate in CI:** axe (critical/serious) checks over login, dashboard and plugins routes, a keyboard-only login test and acknowledgement-checkbox label checks. WCAG 2.1 AA is the target; a manual audit is still pending.
- **Installer dry-run tests and ShellCheck** in CI, with stubbed Docker (no image pulls in tests).

### Changed
- **Version numbers in sync at 0.1.2** across the Rust workspace, dashboard package, OpenAPI document and docs (the v0.1.2-beta line); stale exact test counts removed from the handbook.
- **Licence identifier corrected to `AGPL-3.0-or-later` everywhere** it was written as bare `AGPL-3.0` (including `LICENSES.md` and the historical 0.1.0 entry below, corrected here for the record; the licence grant itself is unchanged).
- **Supply-chain pinning:** GitHub Actions pinned to commit SHAs, Docker base images to digests, installers and production Compose default to the pinned `v0.1.2-beta` release instead of `latest` (explicit override still available), build-provenance attestation and SBOM generation on published images, Trivy scanning in CI, and Dependabot coverage for Docker/Compose pins.
- **Plugins page split:** archive-install, YAML-install and trust-acknowledgement sections extracted into their own component file; behaviour unchanged.

### Fixed
- **Password hashing no longer blocks the server:** every Argon2 hash/verify on async paths (login, bootstrap, password change, user creation, admin reset, demo seeding) runs on the blocking pool behind a concurrency bound; unknown/inactive login attempts perform the same Argon2 work as real ones.
- **CORS allowlist enforced:** a `*` entry in `SAMPATI_CORS_ORIGINS` is no longer honoured, so arbitrary origins are never reflected with credentials.
- **Per-route body limits:** JSON APIs are capped at 1 MiB, evidence/YAML uploads follow the configured upload cap, and only plugin archive installation gets the large archive limit — the previous 55 MB floor on every route is gone. Oversized requests return `413`.

### Removed
- **Dead `SAMPATI_DEFAULT_SCHEDULE_CRON` setting** deleted; plugin schedules keep the fixed six-hourly cron (or disabled).

### Added
- **Demo mode:** one-click sample workspace with fictional data, derived from the installed compliance packs and kept in its own SQLite file. Labelled on every page, with reset and remove. New endpoints `GET/DELETE /v1/demo`, `POST /v1/demo/start`, `POST /v1/demo/reset`; new settings `SAMPATI_DEMO_MODE_ENABLED` and `SAMPATI_DEMO_DIR`. The demo has its own keys and no extension hooks, capped uploads, a rate limit on start/reset/remove, and refuses a `SAMPATI_DEMO_DIR` that overlaps the primary data.
- **Security & audit hardening:** explicit `SAMPATI_TRUSTED_PROXIES` IP parsing with `ConnectInfo` peer verification and per-email login rate-limit recording; optional `SAMPATI_BOOTSTRAP_TOKEN` gating initial bootstrap and pre-setup demo mutations; rejected unsupported `schedule_cron` values (`400`); gated `/metrics` behind `SAMPATI_METRICS_TOKEN` or `Role::Admin`; transactional migrations with `user_version` downgrade guard; tightened `connect-src` CSP and opt-in `SAMPATI_ENABLE_HSTS=1`; cleaner bundled pack manifests and consistent `AGPL-3.0-or-later` / MIT pack carve-out docs; hardened CI pack validation and `cargo-audit`.

## [0.1.0] - 2026-12-26

### Added
- **Rust core engine (`sampati-core` + `sampati-ce`):** High-performance Axum `/v1` REST API with Argon2id auth, HS256 JWT `jti` revocation denylist, login rate limiting, CSRF `Origin` checks, security headers, Prometheus metrics, and OpenAPI 3.1 export.
- **Embedded local-first SQLite storage:** WAL mode with foreign keys enabled, typed `TenantScope` isolation across 18 tables, and `BEFORE UPDATE`/`BEFORE DELETE` immutability triggers protecting `evidence` and `audit_events` with zero external database calls.
- **Subprocess plugin host & Verified Marketplace:** Executes JS/TS (`@sampati/sdk`) and Rust (`sampati-sdk`) plugins as child processes with scrubbed environment (`env_clear()`), 30s timeout, and boundary-checked paths (no OS sandbox — plugins run with host user privileges; install only trusted code), validated against frozen v1 JSON schemas. Supports persistent UI installation via `.tar.gz`/`.zip` upload, declarative YAML compliance packs, and commit-SHA + SHA-256 verified installs from the `sampati-sdk` Marketplace.
- **AES-256-GCM credential protection:** Multi-key `KeyRing` stored in `encrypted_secrets`, CLI key rotation (`rotate-encryption-keys`), and `LocalFilesystemStorage` with traversal guards for manual evidence uploads.
- **Deterministic rule evaluator:** Declarative YAML clauses + subprocess `evaluate_check` dispatch + manual uploads; guarantees missing, stale, `partial`, or `error` evidence evaluates to `unknown`.
- **In-process Tokio background worker:** Async `collect_instance` queue and 6-hourly UTC cron dispatcher backed by SQLite `job_runs` with idempotency keys.
- **Assistive AI & PII redaction:** Provider-agnostic BYOK (`openai`, `anthropic`) + local `ollama` + offline deterministic retrieval with Verhoeff-checked Indian PII redaction (`GSTIN`, `PAN`, `AADHAAR`, `EMAIL`, `PHONE_IN`) and CI evaluation gates (`run-ai-evals`).
- **Next.js 15 TypeScript dashboard:** 8 App Router pages (`/login`, `/`, `/findings`, `/controls`, `/plugins`, `/evidence`, `/exports`, `/settings`) with schema-driven plugin forms and externalized i18n strings.
- **Open-core governance & 2-container deployment:** Simplified Docker Compose (`core` + `frontend`), AGPL-3.0-or-later licensing, one-way CLA (zero contributor licensing rights) with DCO enforcement, ADRs, Engineering Handbook, and GitHub Actions CI.
