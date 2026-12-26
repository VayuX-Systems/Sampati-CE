# 02 — Local Development, Environment & Docker

## Prerequisites

- **Docker Engine** + **Docker Compose v2/v5** (for full production-equivalent stack)
- **Python 3.12+** and **[`uv`](https://docs.astral.sh/uv/)** (for SDK/backend dev without Docker)
- **Node.js 22+** and **npm** (for Next.js frontend dev)

---

## One-Command Production-Clean Docker Stack

```bash
git clone https://github.com/VayuX-Systems/sampati.git sampati-ce
cd sampati-ce
cp .env.example .env
```

Generate real unique secrets and put them in `.env` (never commit `.env`):

```bash
# Fernet encryption key (comma-separated list supports zero-downtime rotation)
python3 -c "from cryptography.fernet import Fernet; print(Fernet.generate_key().decode())"

# JWT signing secret (32+ bytes required in staging/production)
python3 -c "import secrets; print(secrets.token_urlsafe(48))"
```

Also set strong distinct values for `POSTGRES_PASSWORD` (schema owner, migrations only) and `POSTGRES_APP_PASSWORD` (runtime `sampati_app` role, `NOBYPASSRLS`).

Start the stack:

```bash
docker compose up --build -d
docker compose ps
```

### Services Started by `docker-compose.yml`

| Service | Image / Build | Port | DB Role Used | Healthcheck |
|---|---|---|---|---|
| `postgres` | `pgvector/pgvector:pg16` | internal `5432` | initializes `sampati` + `sampati_app` | `pg_isready` |
| `redis` | `redis:7.4-alpine` (AOF on) | internal `6379` | — | `redis-cli ping` |
| `migrate` | `backend/Dockerfile` (`alembic upgrade head`) | one-shot | `POSTGRES_USER` (owner) | disabled (`restart: "no"`) |
| `api` | `backend/Dockerfile` (`uvicorn ...:8000`) | `8000` | `sampati_app` (`NOBYPASSRLS`) | `GET /healthz` |
| `worker` | `backend/Dockerfile` (`arq WorkerSettings`) | internal | `sampati_app` (`NOBYPASSRLS`) | Python `redis.ping()` |
| `frontend` | `frontend/Dockerfile` (standalone Next.js) | `3000` | — | — |

### Clean Production Default (No Demo Plugins)

By default, `backend/Dockerfile` builds with `INSTALL_REFERENCE_PLUGINS=false` and installs `sampati-sdk` from `SAMPATI_SDK_SPEC` (defaults to `git+https://github.com/VayuX-Systems/sampati-sdk.git@main`; override with `"sampati-sdk>=0.1.0,<0.2.0"` once published on PyPI). A fresh deployment starts with:
- `bootstrapped: false`
- **0** platform plugins, **0** compliance plugins
- **0** controls, **0** findings, **0** evidence rows, **0** demo users

For CI or contract-testing only, you can opt in to the tiny fixture plugins:

```bash
docker build -f backend/Dockerfile \
  --build-arg INSTALL_REFERENCE_PLUGINS=true \
  -t sampati-ce-api:contract-test .
```

---

## Complete Environment Variable Reference

| Variable | Default / Required | Purpose |
|---|---|---|
| `SAMPATI_ENV` | `development` | `development` \| `test` \| `staging` \| `production`. Staging/production refuse startup if encryption keys or JWT secret are empty or short (`<32` chars) and automatically enable `Secure` cookies + HSTS. |
| `SAMPATI_LOG_LEVEL` | `INFO` | Python/structlog JSON log level. |
| `POSTGRES_USER` | `sampati` | Schema-owner DB role (used only by `postgres` init and `migrate`). |
| `POSTGRES_PASSWORD` | required in prod | Owner password. |
| `POSTGRES_APP_PASSWORD` | required in prod | Password for least-privilege runtime role `sampati_app` (`NOSUPERUSER NOBYPASSRLS`). |
| `POSTGRES_DB` | `sampati` | Database name. |
| `SAMPATI_DATABASE_URL` | `postgresql+asyncpg://...` | Async SQLAlchemy DSN. Must use `sampati_app` at runtime in Postgres deployments. |
| `SAMPATI_REDIS_URL` | `redis://redis:6379/0` | Redis DSN for ARQ queue and worker. |
| `SAMPATI_STORAGE_DIR` | `/data/evidence_blobs` | Local disk directory for immutable manual-evidence uploads (mount persistent volume). |
| `SAMPATI_MAX_UPLOAD_BYTES` | `10485760` (10 MiB) | Per-file upload cap (`1024` to `104857600`). |
| `SAMPATI_ENCRYPTION_KEYS` | **required in prod** | Comma-separated Fernet keys. First encrypts new writes; all decrypt during key rotation. |
| `SAMPATI_JWT_SECRET` | **required in prod** | HMAC signing secret (32+ chars in staging/prod). |
| `SAMPATI_JWT_EXPIRE_MINUTES` | `480` (8h) | Access token TTL (`5`–`10080`). |
| `SAMPATI_AUTH_COOKIE_NAME` | `sampati_session` | `HttpOnly` cookie name. |
| `SAMPATI_AUTH_COOKIE_SECURE` | auto (`true` in prod/staging) | Explicit override for `Secure` cookie flag. |
| `SAMPATI_LOGIN_RATE_LIMIT_MAX` | `10` | Max failed attempts per `(ip, email)` window. |
| `SAMPATI_LOGIN_RATE_LIMIT_WINDOW_SECONDS` | `60` | Sliding window duration in seconds. |
| `SAMPATI_ENFORCE_CSRF_ORIGIN` | `true` | Blocks cookie-authenticated mutations from origins not in `SAMPATI_CORS_ORIGINS`. |
| `SAMPATI_CORS_ORIGINS` | `http://localhost:3000` | Comma-separated allowed browser origins. |
| `SAMPATI_DEFAULT_ORG_NAME` | `""` | Optional default for CLI `bootstrap` (empty forces explicit `--org-name`). |
| `SAMPATI_DEFAULT_ENTITY_NAME` | `""` | Optional default for CLI `bootstrap`. |
| `SAMPATI_DEFAULT_ENTITY_INDUSTRY` | `""` | Optional default for CLI `bootstrap`. |
| `SAMPATI_DEFAULT_SCHEDULE_CRON` | `0 */6 * * *` | Logged schedule cadence (ARQ cron runs at UTC hours `{0, 6, 12, 18}`). |
| `SAMPATI_AI_PROVIDER` | `none` | Env fallback: `none` \| `openai` \| `anthropic` \| `ollama`. Overridden by DB config saved via Settings UI / `PUT /v1/ai/config`. |
| `SAMPATI_AI_MODEL` | `""` | Model ID (e.g., `gpt-4o-mini`, `claude-3-5-sonnet-latest`, `llama3.2`). |
| `SAMPATI_AI_API_KEY` | `""` | Env fallback API key (prefer DB config encrypted at rest). |
| `SAMPATI_AI_BASE_URL` | `""` | Optional endpoint URL (e.g., `http://localhost:11434` for Ollama). |
| `SAMPATI_AI_TIMEOUT_SECONDS` | `30.0` | HTTP timeout for outbound LLM requests. |
| `SAMPATI_QUEUE_ENABLED` | `true` | Set `false` only in unit tests without Redis. |
| `NEXT_PUBLIC_API_URL` | `http://localhost:8000` | Baked into the Next.js build at `docker compose build` time. |

---

## Non-Docker Local Development

### Plugin SDK (`VayuX-Systems/sampati-sdk`)

```bash
git clone https://github.com/VayuX-Systems/sampati-sdk.git sampati-plugin-sdk
cd sampati-plugin-sdk
uv venv .venv --python 3.12
uv pip install --python .venv/bin/python -e ".[dev]" -e examples/reference-platform -e examples/reference-compliance
.venv/bin/ruff check src tests examples
.venv/bin/mypy src
.venv/bin/sampati-sdk export-schemas --out schemas --check
.venv/bin/pytest --cov
```

### CE Backend

Assuming `sampati-plugin-sdk` is cloned alongside `sampati-ce` (or replace `-e ../../sampati-plugin-sdk` with `"sampati-sdk @ git+https://github.com/VayuX-Systems/sampati-sdk.git@main"`):

```bash
cd sampati-ce/backend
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
```

### CE Frontend

```bash
cd sampati-ce/frontend
npm install
npm run lint
npm run typecheck
npm run build
npm run dev
```

---

## CLI Commands & Makefile Shortcuts

### `sampati-ce` CLI

| Command | Purpose |
|---|---|
| `sampati-ce bootstrap --org-name ... --entity-name ... --industry ... --admin-email ... --admin-name ... --admin-password ...` | Idempotently create org, primary entity, admin user, and sync plugins. |
| `sampati-ce sync-plugins` | Re-scan entry points, upsert controls/corpus, prune uninstalled compliance plugins. Prints JSON summary. |
| `sampati-ce export-openapi --out ../docs/openapi.json` | Export deterministic FastAPI OpenAPI spec for typed frontend generation. |
| `sampati-ce rotate-encryption-keys` | Re-encrypt all `encrypted_secrets` rows under the first Fernet key in `SAMPATI_ENCRYPTION_KEYS` and emit `security.encryption_keys.rotated` audit events. |
| `sampati-ce run-ai-evals --eval-dir evals` | Run Indian PII precision/recall/F1 and control-mapping hit@k/citation gates (fails non-zero if `f1 < 0.9` or `hit_rate < 0.75`). |

### `Makefile` (in `sampati-ce/`)

- `make up` / `make down` / `make ps` — Docker Compose up/down/status
- `make test` — pytest with 75% coverage gate
- `make evals` — AI & PII evals
- `make lint` — backend ruff + format + mypy; frontend eslint + tsc
- `make gen-api` — regenerate `docs/openapi.json` and `frontend/src/lib/openapi.generated.d.ts`
- `make rotate-keys` — run Fernet key rotation
- `make check-all` — run `lint`, `test`, `evals`, and frontend production `build`

---

## Common Troubleshooting

- **Docker build fails on `groupadd: not found`:** Already fixed — don't override `PATH` without `/usr/sbin` in `backend/Dockerfile`.
- **Changed `POSTGRES_APP_PASSWORD` after first boot:** `init-app-role.sh` only runs on an empty `postgres_data` volume. Rotate the password manually via `ALTER ROLE sampati_app PASSWORD '...'` or recreate the volume (`docker compose down -v` **wipes all data!**).
- **Changed `NEXT_PUBLIC_API_URL`:** Rebuild `frontend` (`docker compose up --build -d frontend`), because Next.js inlines `NEXT_PUBLIC_*` at build time.
- **Browser calls fail with `403 Cross-origin cookie mutation blocked`:** Add the dashboard URL to `SAMPATI_CORS_ORIGINS` and restart `api`.
- **Plugin assets missing (`FileNotFoundError: manifest.yaml`):** Ensure plugin `pyproject.toml` includes Hatchling `[tool.hatch.build.targets.wheel.force-include]` (see Guide 06).
- **Test Postgres RLS live:** Set `TEST_DATABASE_URL` pointing to a migrated Postgres database using `sampati_app`, then run `pytest tests/test_postgres_rls.py`.
