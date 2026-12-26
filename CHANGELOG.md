# Changelog

All notable changes to Sampati Community Edition (`sampati-ce`) will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-26

### Added
- FastAPI `/v1` backend with Argon2id auth, JWT `jti` revocation denylist, login rate limiting, CSRF origin verification, security headers, and OpenAPI 3.1 export.
- PostgreSQL 16 + `pgvector` schema across 16 tables with Alembic migrations (`0001`–`0004`), `FORCE ROW LEVEL SECURITY` under non-superuser `sampati_app`, `SECURITY DEFINER` pre-auth/cron helpers, and immutable trigger + privilege protection on `evidence` and `audit_events`.
- `MultiFernet` credential encryption (`encrypted_secrets`), key rotation CLI (`rotate-encryption-keys`), and `LocalFilesystemStorage` for manual evidence uploads.
- Deterministic rule evaluator (`yaml`, `python`, `manual` engines) guaranteeing missing/stale/partial/error evidence evaluates to `unknown`.
- ARQ + Redis 7 async worker (`collect_plugin_task`, `evaluate_entity_task`, `generate_export_task`, scheduled UTC cron dispatch) backed by durable `job_runs`.
- Provider-agnostic assistive BYOK / Ollama AI layer with Verhoeff-checked Indian PII redaction (`GSTIN`, `PAN`, `AADHAAR`, `EMAIL`, `PHONE_IN`) and CI evaluation gates (`run-ai-evals`).
- Next.js 15 App Router dashboard (`/login`, `/`, `/findings`, `/controls`, `/plugins`, `/evidence`, `/exports`, `/settings`) with dynamic manifest-driven config forms and externalized i18n strings.
- Clean `AppExtensionHooks` boundary for external Enterprise Edition (`PCL`) extensions.
- Self-contained Docker Compose stack (`INSTALL_REFERENCE_PLUGINS=false` production default), AGPL-3.0 governance, CLA (with DCO enforcement), Engineering Handbook (`docs/handbook/`), ADRs (`docs/adr/`), and GitHub Actions CI.
