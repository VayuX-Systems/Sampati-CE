# 07 — Status: What Is Built, Tested & What's Up Next

*Last updated: 2026-12-26*

---

## 1. Already Built

### `sampati-sdk` (`VayuX-Systems/sampati-sdk`, MIT)
- Frozen v1 JSON Schemas (`plugin-manifest`, `evidence-record`, `control-definition`) generated deterministically from Pydantic v2 models with zero-drift check.
- `PlatformPlugin` and `CompliancePlugin` ABCs, `load_controls_yaml`.
- `retry_async`, `AsyncRateLimiter`, `paginate_cursor` (loop detection), `redact_secrets`, `find_secret_leaks`.
- Contract test harness (`run_platform_contract_test`, `run_compliance_contract_test`), fixture helpers, and directory validator.
- `sampati-sdk` CLI (`init platform|compliance`, `validate`, `export-schemas`) with Hatchling `force-include` packaging.
- Two tiny **contract-test fixture plugins** under `examples/` (marked `is_reference_fixture: true`; **NOT** installed in default production Docker images).

### `sampati-ce` (`VayuX-Systems/sampati`, GNU AGPL-3.0)
- **Database & Migrations (`0001` → `0004`):** 16 tables with `org_id`/`entity_id`, PostgreSQL `FORCE ROW LEVEL SECURITY`, non-superuser `sampati_app` (`NOSUPERUSER NOBYPASSRLS`), `REVOKE UPDATE, DELETE` + PL/pgSQL immutability triggers on `evidence` and `audit_events`, 4 `SECURITY DEFINER` pre-auth/cron helpers (`SET search_path = public, pg_temp`), immutable non-FK `evidence.plugin_instance_id`.
- **Core Engine:** Entry-point plugin loader with `importlib.invalidate_caches()` + compliance control/corpus reconciliation & pruning, `MultiFernet` secret encryption & rotation (`rotate-encryption-keys` CLI), orphan-secret cleanup on instance deletion, Argon2id + JWT `jti` revocation denylist, login rate limiter, CSRF origin check, CSP/HSTS headers, `LocalFilesystemStorage` immutable blob store (10 MiB, allowlist, traversal guard), deterministic YAML + Python + manual rule evaluator (missing/stale/partial → `unknown`), append-only audit log, CSV/JSON exports with SHA-256 checksums, `AppExtensionHooks` for future private EE repo.
- **Worker:** ARQ + Redis 7 queue (`collect_plugin_task`, `evaluate_entity_task`, `generate_export_task`, UTC cron dispatcher) backed by durable PostgreSQL `job_runs`.
- **Assistive AI Layer:** Verhoeff-checked Aadhaar, PAN, GSTIN, email, and Indian phone redactor; OpenAI-compatible / Anthropic / local Ollama / offline template providers; DB-backed encrypted BYOK config; lexical clause retrieval; finding explainer & mapping assistant (always assistive only); CI eval harness (`run-ai-evals`).
- **Frontend (Next.js 15 + VayuX tokens):** `/login` (clean empty bootstrap + login), `/` (overview), `/findings` (+ detail drawer), `/controls` (+ AI mapping assistant), `/plugins` (dynamic manifest forms, sync & prune, load errors, rotate secret, pause/resume, delete, recent jobs), `/evidence` (immutable snapshots + real multipart file upload/download), `/exports` (CSV/JSON), `/settings` (user lifecycle, password change, BYOK AI config, clean PII tester, filterable audit log), ESLint 9 config, `openapi.generated.d.ts`.
- **Repository governance & CI (in both repos):** Standalone `README.md`, `LICENSE`, `NOTICE`, `CONTRIBUTOR_LICENSE_AGREEMENT.md` (one-way grant with no licensing rights granted to contributors + DCO `Signed-off-by:` CI gate), `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `CHANGELOG.md`, Dependabot, CODEOWNERS, and GitHub Actions CI (`sdk-quality`, `backend` w/ Postgres RLS, `frontend`, `docker-smoke`, `security`).
- **Production Packaging:** Multi-stage non-root Dockerfiles (default zero fixture plugins; opt-in `INSTALL_REFERENCE_PLUGINS=true`), `docker-compose.yml` with per-service healthchecks and persistent volumes.

---

## 2. Bugs Already Caught & Fixed During Live Docker Testing

1. `backend/Dockerfile` overrode `PATH` without `/usr/sbin`, causing `groupadd: not found` — fixed.
2. Installed plugin wheels missed `manifest.yaml`, `fixtures/`, and `controls/*.yaml` — fixed via Hatchling `force-include` in reference plugins and `sampati-sdk init`.
3. `worker` inherited `api`'s HTTP `:8000/healthz` probe — fixed with Redis ping probe on `worker` and disabled probe on `migrate`.
4. Pre-auth flows (`status`, `bootstrap`, `login`, email check, cron entity discovery) hit strict `NOBYPASSRLS` denials — fixed cleanly with 4 minimal `SECURITY DEFINER` SQL functions (`0003`).
5. `evidence.plugin_instance_id` FK `ON DELETE SET NULL` conflicted with `evidence` immutability triggers / `REVOKE UPDATE` when deleting a connected plugin instance with collected evidence — fixed in migration `0004` and `delete_instance` now also deletes owned `encrypted_secrets`.
6. Uninstalling a compliance plugin previously left stale `controls` and `framework_chunks` rows — fixed via `reconcile_compliance_plugins()` + `POST /v1/plugins/sync` + `importlib.invalidate_caches()`.
7. Demo/placeholder data stripped from production Dockerfile (`INSTALL_REFERENCE_PLUGINS=false`), `/login` bootstrap defaults, `/settings` PII tester, `BootstrapRequest`, `config.py`, and `.env.example`.

---

## 3. Verified Results Snapshot

| Suite | Result |
|---|---|
| `sampati-plugin-sdk`: `ruff`, strict `mypy`, schema drift, `pytest` | **15 passed**, 81.94% coverage (gate: 80%) |
| `sampati-ce/backend`: `ruff`, `mypy`, `pytest` | **22 passed, 1 skipped** (`test_postgres_rls.py` skips locally without `TEST_DATABASE_URL`), **82.27%** coverage (gate: 75%); 62 files formatted, 46 source files clean |
| `sampati-ce/backend`: `sampati-ce run-ai-evals` | PII **1.00 / 1.00 / 1.00** (P/R/F1); Mapping **1.00** hit@2 & citation rate |
| `sampati-ce/frontend`: `npm run lint`, `typecheck`, `build` | Passed (**11/11** routes prerendered, 0 ESLint warnings) |
| Live Docker Compose (`postgres`, `redis`, `migrate`, `api`, `worker`, `frontend`) | Migrations `0001`→`0004` applied; `INSTALL_REFERENCE_PLUGINS=false` verified (0 plugins, 0 controls on boot); `sampati_app` verified `rolsuper=false, rolbypassrls=false`; cross-org & cross-entity RLS verified; `UPDATE`/`DELETE` on `evidence` & `audit_events` blocked; full live Steps A–J plugin add/sync/connect/ARQ-queue/rotate/pause/delete/uninstall/prune walkthrough passed (`SAMPLE_STANDARD-001` → `pass`, delete instance `204` preserving immutable evidence, prune removed control `pruned_controls: 1`) |

---

## 4. Known Honest Caveats (Not Done Yet)

- **Interactive visual browser inspection:** Automated browser subagent hit quota exhaustion (`429`) before checking screenshots of all 7 pages, and Playwright browser binaries aren't run in this sandbox — run `npm run test:e2e` or click through `http://localhost:3000` visually after deployment.
- **In-memory rate limiter & metrics:** `SlidingWindowRateLimiter` and Prometheus counters are per-process; multi-replica API deployments should move rate limiting to Redis and add OpenTelemetry exporter.
- **Local blob storage only:** `LocalFilesystemStorage` works for single-node CE Docker volumes; multi-node clusters need an S3/MinIO/GCS `StorageBackend` implementation.
- **In-process plugins only:** Plugin sandboxing (container/subprocess isolation) and cryptographic signing are NOT implemented yet.
- **Separate Git repositories:** `sampati-plugin-sdk` (`VayuX-Systems/sampati-sdk`, MIT) and `sampati-ce` (`VayuX-Systems/sampati`, GNU AGPL-3.0) are structured as two independent repositories. Until `sampati-sdk` is published to PyPI, `sampati-ce` CI checks out `VayuX-Systems/sampati-sdk` and `backend/Dockerfile` defaults `SAMPATI_SDK_SPEC` to `git+https://github.com/VayuX-Systems/sampati-sdk.git@main`.
- **Hand-aligned `openapi.types.ts`:** `openapi.generated.d.ts` is generated, but `api-client.ts` still imports `openapi.types.ts`; switch `api-client.ts` to derive types directly from `openapi.generated.d.ts`.

---

## 5. What Is Up Next (Prioritized Roadmap)

### Phase A — Polish & First Real Pilot Plugins
1. Wire `api-client.ts` directly to `openapi.generated.d.ts` and add schema-drift check in CI.
2. Add `@next/eslint-plugin-next` to `eslint.config.mjs` and add an Edit Config modal on `/plugins`.
3. Push `VayuX-Systems/sampati-sdk` and `VayuX-Systems/sampati` to GitHub, configure branch protection on `main` (require CI + DCO checks), enable secret scanning, and publish `sampati-sdk` `0.1.0` to PyPI.
4. Build first real **Compliance Plugin** (separate repo): **DPDP Act 2023 & Rules** (clause-cited, **lawyer-reviewed** before release).
5. Build first real **Platform Plugins** (separate repos, recorded sanitized fixtures): **GitHub** (org MFA/security settings), **AWS** (IAM/Config/S3 read-only), **Zoho Workspace**.
6. Upgrade `ai/retrieval.py` from lexical overlap to **`pgvector`** embeddings + expand Indian PII eval set with edge cases (NER fallback second-stage if needed).

### Phase B — Production Hardening for Scale
1. Redis-backed distributed rate limiter + `revoked_tokens` cleanup cron job.
2. S3/MinIO/GCS implementation of `StorageBackend`.
3. OpenTelemetry tracing & metrics export + reverse-proxy TLS termination guide (Caddy/Nginx).
4. Automated database backup/restore drill & security pen-test against OWASP ASVS L2.

### Phase C — Ecosystem Security & Private Enterprise Edition (PCL Repo)
1. Cryptographic **plugin signing** + **container/subprocess sandboxing** (prerequisite for untrusted third-party plugins).
2. Private **Enterprise Edition** package extending CE via `AppExtensionHooks`:
   - Multi-entity CA/CS console (30–50 MSMEs under one login)
   - Scoped, time-boxed read-only **Auditor Portal**
   - Enterprise **SSO (SAML 2.0 / OIDC)** & granular RBAC
   - Signed PDF/ZIP audit evidence packs & compliance-drift alerts
   - Local air-gapped LLM deployment presets & Helm chart for Kubernetes
   - Commercial frameworks (ISO 27001:2022, SOC 2, CERT-In, sector rules) with lawyer-reviewed updates
