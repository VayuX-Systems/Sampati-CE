# 04 — Backend API, Worker, AI & Security

## HTTP Server & Middleware (`src/api/`)

- **Router ([`api/mod.rs`](../../backend/crates/sampati-core/src/api/mod.rs)):** Axum 0.8 router enforcing `DefaultBodyLimit`, CORS preflight handling, `X-Request-ID`, Prometheus request counter tracking, and OWASP security headers (`X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy`, `Permissions-Policy`, `Cache-Control: no-store` on `/v1/*`).
- **CSRF Protection (`api/middleware.rs`):** Unsafe requests (`POST`, `PUT`, `PATCH`, `DELETE`) using cookie authentication must send a matching `Origin` or `Referer` against `SAMPATI_CORS_ORIGINS`.
- **Rate Limiting (`core/rate_limit.rs`):** Sliding-window limiter per `(client_ip, email)` on `/v1/auth/login`, emitting HTTP `429` with `Retry-After` on exhaustion.
- **CSV Export Hardening (`core/exporters.rs`):** Prefix-escapes formula characters (`=`, `+`, `-`, `@`, `\t`, `\r`) with `'` and attaches SHA-256 `X-Sampati-Checksum-SHA256` download headers.

## Key API Endpoints (`/v1`)

| Domain | Endpoints |
|---|---|
| Health | `GET /healthz`, `GET /readyz`, `GET /metrics` |
| Auth & Users | `GET /v1/auth/status`, `POST /v1/auth/bootstrap`, `POST /v1/auth/login`, `POST /v1/auth/logout`, `POST /v1/auth/change-password`, `GET /v1/auth/me`, `GET/POST /v1/users`, `PATCH /v1/users/{id}` |
| Posture & Controls | `GET /v1/overview`, `GET /v1/frameworks`, `GET /v1/controls`, `GET /v1/controls/{control_id}` |
| Plugins | `GET /v1/plugins/catalog`, `POST /v1/plugins/sync`, `GET/POST /v1/plugins/instances`, `PATCH/DELETE /v1/plugins/instances/{id}`, `POST .../rotate-secret`, `POST .../test`, `POST .../collect?mode=auto\|sync\|queue` |
| Evidence | `GET /v1/evidence`, `GET /v1/evidence/{id}`, `GET/POST /v1/evidence/manual`, `POST /v1/evidence/manual/upload`, `GET /v1/evidence/manual/{id}/download` |
| Findings | `GET /v1/findings`, `POST /v1/findings/evaluate`, `GET/PATCH /v1/findings/{id}`, `POST /v1/findings/{id}/recheck` |
| Exports, Jobs & Audit | `GET/POST /v1/exports`, `GET /v1/exports/{id}/download`, `GET /v1/jobs`, `GET /v1/audit-events` |
| Assistive AI | `GET /v1/ai/status`, `PUT /v1/ai/config`, `POST /v1/ai/redact-preview`, `POST /v1/ai/explain-finding/{id}`, `POST /v1/ai/suggest-mappings` |

## Background Tokio Worker (`src/worker/mod.rs`)

- Runs alongside the HTTP server inside `sampati-ce serve`, awakened via `tokio::sync::Notify` when queued jobs are inserted, plus a 60-second tick that dispatches due `plugin_instances` on 6-hourly UTC slots with idempotent keys (`sched:{instance_id}:{YYYY-MM-DD-HH}`).

## Assistive AI & Verhoeff Redactor (`src/ai/`)

- **`pii_redactor.rs`:** Masks `GSTIN`, `PAN`, Verhoeff-checksummed 12-digit `AADHAAR` numbers, `EMAIL`, and Indian mobile numbers (`PHONE_IN`) before any prompt reaches an external LLM.
- **`retrieval.rs` & `evals.rs`:** Deterministic keyword/synonym retrieval across SQLite `controls` and `framework_chunks`; verified continuously via `sampati-ce run-ai-evals` against `backend/evals/`.
