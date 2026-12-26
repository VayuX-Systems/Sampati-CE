# Changelog

All notable changes to Sampati Community Edition (`sampati-ce`) will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-26

### Added
- **Rust core engine (`sampati-core` + `sampati-ce`):** High-performance Axum `/v1` REST API with Argon2id auth, HS256 JWT `jti` revocation denylist, login rate limiting, CSRF `Origin` checks, security headers, Prometheus metrics, and OpenAPI 3.1 export.
- **Embedded local-first SQLite storage:** WAL mode with foreign keys enabled, typed `TenantScope` isolation across 16 tables, and `BEFORE UPDATE`/`BEFORE DELETE` immutability triggers protecting `evidence` and `audit_events` with zero external database calls.
- **Isolated subprocess plugin host & Verified Marketplace:** Executes JS/TS (`@sampati/sdk`) and Rust (`sampati-sdk`) plugins as isolated child processes (`env_clear()`, 30s timeout, boundary-checked paths) validated against frozen v1 JSON schemas. Supports persistent UI installation via `.tar.gz`/`.zip` upload, declarative YAML compliance packs, and commit-SHA + SHA-256 verified installs from the `sampati-sdk` Marketplace.
- **AES-256-GCM credential protection:** Multi-key `KeyRing` stored in `encrypted_secrets`, CLI key rotation (`rotate-encryption-keys`), and `LocalFilesystemStorage` with traversal guards for manual evidence uploads.
- **Deterministic rule evaluator:** Declarative YAML clauses + subprocess `evaluate_check` dispatch + manual uploads; guarantees missing, stale, `partial`, or `error` evidence evaluates to `unknown`.
- **In-process Tokio background worker:** Async `collect_instance` queue and 6-hourly UTC cron dispatcher backed by SQLite `job_runs` with idempotency keys.
- **Assistive AI & PII redaction:** Provider-agnostic BYOK (`openai`, `anthropic`) + local `ollama` + offline deterministic retrieval with Verhoeff-checked Indian PII redaction (`GSTIN`, `PAN`, `AADHAAR`, `EMAIL`, `PHONE_IN`) and CI evaluation gates (`run-ai-evals`).
- **Next.js 15 TypeScript dashboard:** 7 App Router pages (`/login`, `/`, `/findings`, `/controls`, `/plugins`, `/evidence`, `/exports`, `/settings`) with schema-driven plugin forms and externalized i18n strings.
- **Open-core governance & 2-container deployment:** Simplified Docker Compose (`core` + `frontend`), AGPL-3.0 licensing, one-way CLA (zero contributor licensing rights) with DCO enforcement, ADRs, Engineering Handbook, and GitHub Actions CI.
