# 04 — Backend API, Worker, AI Layer & Security

## FastAPI Application & Middleware Stack

Entrypoint: [`sampati_ce.api.app:create_app`](../../backend/src/sampati_ce/api/app.py)

On startup (`lifespan`):
1. Discovers plugins via `importlib.metadata.entry_points` (`sampati.platform_plugins`, `sampati.compliance_plugins`).
2. Initializes `CryptoService` (`MultiFernet`), `LocalFilesystemStorage`, `SlidingWindowRateLimiter`, and env-fallback AI provider.
3. Runs `sync_compliance_plugins_to_db` (which upserts active controls/corpus and prunes uninstalled ones).
4. Executes any `AppExtensionHooks.startup_callbacks` and mounts `extra_routers`.

Every HTTP response includes:
- `X-Request-ID` (propagated or generated UUID)
- `X-Content-Type-Options: nosniff`
- `X-Frame-Options: DENY`
- `Referrer-Policy: strict-origin-when-cross-origin`
- `Permissions-Policy: geolocation=(), microphone=(), camera=()`
- `Content-Security-Policy: default-src 'none'; frame-ancestors 'none'`
- `Strict-Transport-Security` (when `auth_cookie_secure` is `true`, i.e. staging/production)

Cookie-authenticated mutations (`POST`/`PUT`/`PATCH`/`DELETE`) without an `Authorization: Bearer` header are checked against `SAMPATI_CORS_ORIGINS` (`403` on untrusted `Origin`).

---

## Auth & Role-Based Access Control (CE)

- **Password hashing:** Argon2id (`argon2-cffi`).
- **Session tokens:** HS256 JWT with unique `jti`, delivered via both `HttpOnly; SameSite=Lax` cookie and JSON `access_token` (Bearer header).
- **Revocation:** `POST /v1/auth/logout` and `POST /v1/auth/change-password` insert the token `jti` into `revoked_tokens`; `get_current_user` rejects revoked `jti`s immediately with `401`.
- **Rate limiting:** In-memory `SlidingWindowRateLimiter` keyed by `(client_ip, email)` returns `429` + `Retry-After` on brute-force login attempts. *(See `07` for Redis-backed distributed limiter roadmap.)*
- **Role hierarchy (backend-enforced):** `admin` (3) > `editor` (2) > `viewer` (1).
- **Last-admin safeguard:** `PATCH /v1/users/{id}` rejects demoting or deactivating the last active `admin` (`400`).

---

## Complete `/v1` REST API Reference

Interactive OpenAPI docs live at `http://localhost:8000/docs`; the committed schema is [`../openapi.json`](../openapi.json).

| Group | Method | Path | Min Role | Notes |
|---|---|---|---|---|
| Health | `GET` | `/healthz` | public | Liveness probe (`status: ok`) |
| Health | `GET` | `/readyz` | public | Executes `SELECT 1` on Postgres |
| Health | `GET` | `/metrics` | public | Prometheus/OpenMetrics counters |
| Auth | `GET` | `/v1/auth/status` | public | `{bootstrapped, edition}` via `SECURITY DEFINER` |
| Auth | `POST` | `/v1/auth/bootstrap` | public (once) | Creates org, entity, first admin (`409` if already bootstrapped) |
| Auth | `POST` | `/v1/auth/login` | public | Rate-limited; issues JWT + `HttpOnly` cookie |
| Auth | `POST` | `/v1/auth/logout` | any auth | Revokes `jti`, clears cookie, audits `auth.logout` |
| Auth | `POST` | `/v1/auth/change-password` | any auth | Verifies current password, revokes old `jti`, returns fresh token |
| Auth | `GET` | `/v1/auth/me` | any auth | Current user profile |
| Users | `GET` | `/v1/users` | `viewer` | Lists users in org |
| Users | `POST` | `/v1/users` | `admin` | Creates local user (`409` on duplicate email) |
| Users | `PATCH` | `/v1/users/{user_id}` | `admin` | Update `full_name`, `role`, `is_active` (last-admin safe) |
| Overview | `GET` | `/v1/overview` | any auth | Posture score ring, framework breakdown, plugin counts, recent audit events |
| Frameworks | `GET` | `/v1/frameworks` | any auth | Distinct frameworks synced from compliance plugins |
| Controls | `GET` | `/v1/controls` | any auth | Filter by `?framework=` |
| Controls | `GET` | `/v1/controls/{control_id}` | any auth | Control rule, citations, remediation |
| Plugins | `GET` | `/v1/plugins/catalog` | any auth | Loaded manifests + `load_errors` |
| Plugins | `POST` | `/v1/plugins/sync` | `admin` | Calls `importlib.invalidate_caches()`, re-discovers entry points, upserts & prunes controls/corpus |
| Plugins | `GET` | `/v1/plugins/instances` | any auth | Configured platform connections (secret names only, never values) |
| Plugins | `POST` | `/v1/plugins/instances` | `admin` | Validates against `manifest.config_schema`, encrypts secrets separately |
| Plugins | `PATCH` | `/v1/plugins/instances/{id}` | `admin` | Update `display_name`, non-secret `config`, `schedule_cron`, `enabled` |
| Plugins | `DELETE` | `/v1/plugins/instances/{id}` | `admin` | Deletes owned `encrypted_secrets` + instance; keeps immutable `evidence` |
| Plugins | `POST` | `/v1/plugins/instances/{id}/rotate-secret` | `admin` | Replaces secret ciphertext in `encrypted_secrets` |
| Plugins | `POST` | `/v1/plugins/instances/{id}/test` | `editor` | Calls `plugin.health_check(ctx)` |
| Plugins | `POST` | `/v1/plugins/instances/{id}/collect` | `editor` | `?mode=auto\|sync\|queue`. Creates durable `job_runs` row; `queue` enqueues to ARQ |
| Evidence | `GET` | `/v1/evidence` | any auth | Filter `?evidence_type=`, `?resource_id=`, `?limit=` |
| Evidence | `GET` | `/v1/evidence/{evidence_id}` | any auth | Single immutable evidence record |
| Evidence | `GET` | `/v1/evidence/manual` | any auth | List manual attestations & uploads |
| Evidence | `POST` | `/v1/evidence/manual` | `editor` | Metadata attestation + targeted control re-eval |
| Evidence | `POST` | `/v1/evidence/manual/upload` | `editor` | Multipart file upload (10 MiB max, allowlist, immutable write, SHA-256) + re-eval |
| Evidence | `GET` | `/v1/evidence/manual/{upload_id}/download` | any auth | Authenticated download with `nosniff` + `X-Sampati-Checksum-SHA256` |
| Findings | `GET` | `/v1/findings` | any auth | Filter `?status=`, `?severity=`, `?framework=`, `?owner_user_id=`, `?search=` |
| Findings | `POST` | `/v1/findings/evaluate` | `editor` | Deterministic evaluation of all synced controls |
| Findings | `GET` | `/v1/findings/{finding_id}` | any auth | Finding + `history` + `evidence` + `citations` |
| Findings | `PATCH` | `/v1/findings/{finding_id}` | `editor` | Assign `owner_user_id` & `triage_note` |
| Findings | `POST` | `/v1/findings/{finding_id}/recheck` | `editor` | Targeted deterministic re-evaluation |
| Exports | `GET` | `/v1/exports` | any auth | List generated exports |
| Exports | `POST` | `/v1/exports` | `viewer` | Generate `csv` or `json` with `evidence_ids`, citations, SHA-256 checksum |
| Exports | `GET` | `/v1/exports/{export_id}/download` | any auth | Download attachment + `X-Sampati-Checksum-SHA256` |
| Jobs | `GET` | `/v1/jobs` | any auth | Recent durable `job_runs` rows |
| Audit | `GET` | `/v1/audit-events` | any auth | Filter `?action=`, `?limit=` |
| AI | `GET` | `/v1/ai/status` | any auth | Active provider, source (`database`\|`env`), `has_api_key` (never returns key!) |
| AI | `PUT` | `/v1/ai/config` | `admin` | Persist BYOK provider/model/base URL with encrypted API key |
| AI | `POST` | `/v1/ai/redact-preview` | any auth | Preview Indian PII redaction counts & scrubbed text |
| AI | `POST` | `/v1/ai/explain-finding/{finding_id}` | any auth | Assistive citation-grounded explanation (offline template if unconfigured) |
| AI | `POST` | `/v1/ai/suggest-mappings` | any auth | Assistive policy→control suggestions (always `requires_human_confirmation: true`) |

---

## Background Worker (`worker/`)

ARQ runs as a separate container sharing the same image:
- `collect_plugin_task` — collects evidence from one `PluginInstance`, persists immutable evidence, optionally triggers full entity evaluation, updates `job_runs` (`queued` → `running` → `succeeded`\|`partial`\|`failed`).
- `evaluate_entity_task` — deterministic re-evaluation.
- `generate_export_task` — async CSV/JSON generation.
- `scheduled_dispatch_task` — cron at UTC hours `{0, 6, 12, 18}` calling `sampati_list_active_entities()` and enqueuing idempotent per-hour jobs (`sched:{instance_id}:{YYYYMMDDHH}`).

`max_tries = 3`, `retry_jobs = True`, `job_timeout = 300`.

---

## Blob Storage (`core/storage.py`)

`StorageBackend` ABC is implemented by `LocalFilesystemStorage`:
- Allowed extensions: `pdf`, `md`, `txt`, `docx`, `png`, `jpg`, `jpeg`, `csv`, `json`.
- Path-traversal guard (`candidate.relative_to(root)` + tenant ID regex).
- Exclusive immutable file creation (`open("xb")`) under `{org_id}/{entity_id}/{uuid}.{ext}`.
- Returns SHA-256 digest, size, sanitized original filename, and MIME type.

---

## Assistive AI Layer & PII Redaction (`ai/`)

Non-negotiable guardrails:
1. **AI never decides `pass`/`fail`/`partial`/`unknown`.**
2. **Deterministic Indian PII redaction** (`ai/pii_redactor.py`) runs **before** any outbound prompt leaves Sampati:
   - `GSTIN` (checked first because it embeds a PAN)
   - `PAN` (`[A-Z]{5}\d{4}[A-Z]`)
   - `AADHAAR` (12 digits starting `2–9`, validated with **Verhoeff check-digit algorithm**)
   - `EMAIL`
   - `PHONE_IN` (`+91`/`0` optional + `[6-9]\d{9}`)
3. **Providers (`ai/providers.py`):** `openai` (OpenAI-compatible), `anthropic`, `ollama` (local zero-egress), or `none` (deterministic offline template). Runtime DB config (`ai/config_store.py`) overrides env vars and encrypts API keys in `encrypted_secrets`.
4. **Release-gate evaluation harness (`ai/evals.py`):** Run via `sampati-ce run-ai-evals --eval-dir evals` using synthetic JSON sets in `backend/evals/`. Measures PII precision/recall/F1 and control-mapping hit@k/citation coverage.

---

## Logging & Metrics

- **Logging (`logging.py`):** JSON `structlog` with automatic `redact_secrets` processor so credentials and tokens are never emitted in logs.
- **Metrics (`telemetry.py`):** `/metrics` exports Prometheus text counters (`sampati_http_requests_total`, `sampati_collection_runs_total`, `sampati_evaluation_runs_total`).
