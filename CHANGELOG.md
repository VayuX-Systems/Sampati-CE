# Changelog

All notable changes to Sampati Community Edition (`sampati-ce`) will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
