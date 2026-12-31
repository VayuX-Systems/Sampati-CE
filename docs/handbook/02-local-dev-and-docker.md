# 02 — Local Development, Environment & Docker

## Prerequisites

- **Rust toolchain** (`rustc` / `cargo`, edition `2024`)
- **Node.js 22+** & `npm` (runs the Next.js dashboard and JS/TS platform/compliance plugins)
- **Docker** (optional, for containerized deployment)

## Environment Variables (`.env.example`)

| Variable | Default | Purpose |
|---|---|---|
| `SAMPATI_ENV` | `development` | Set `production` or `staging` to reject weak/ephemeral secrets. |
| `SAMPATI_BIND_ADDR` | `0.0.0.0:8000` | Axum TCP bind address. |
| `SAMPATI_DATABASE_PATH` | `./data/sampati.db` | Local SQLite WAL database path (use `:memory:` in unit tests). |
| `SAMPATI_STORAGE_DIR` | `./data/evidence_blobs` | Local blob directory for manual evidence uploads. |
| `SAMPATI_PLUGINS_DIR` | `./plugins` | Persistent directory scanned for installed JS/TS, Rust, and YAML plugin directories. |
| `SAMPATI_MARKETPLACE_ENABLED` | `true` | Enable or disable remote Marketplace discovery cleanly (e.g. `false` for air-gapped environments). |
| `SAMPATI_MARKETPLACE_INDEX_URL` | `sampati-plugin-sdk/marketplace/registry.json` | HTTPS (or offline `file://` mirror) index of commit-SHA + SHA-256 pinned community plugins. |
| `SAMPATI_DEMO_MODE_ENABLED` | `true` | Allow the demo workspace (fictional sample data in its own SQLite file). `false` removes the option and the `/v1/demo` endpoints answer 404. |
| `SAMPATI_DEMO_DIR` | `demo-workspace/` next to the database | Where the demo workspace keeps its database, blobs and pack copies. In Docker this is `/app/data/demo-workspace`, inside the data volume. It must be a directory of its own: if it is the same as, contains or sits inside the primary database, evidence or plugins location, demo mode stays off and nothing is created or deleted there. |
| `SAMPATI_ENCRYPTION_KEYS` | Ephemeral in dev | Comma-separated `version:key` entries for AES-256-GCM `KeyRing` (required in prod). |
| `SAMPATI_JWT_SECRET` | Ephemeral in dev | HS256 signing key (`>=32` chars required in prod). |
| `SAMPATI_API_KEY_DIGEST_SECRET` | Ephemeral in dev | Independent API-key digest key (`>=32` chars required in prod). Keep it stable to preserve issued API keys. |
| `SAMPATI_CORS_ORIGINS` | `http://localhost:3000` | Allowlisted CORS and CSRF `Origin` values, comma-separated. Explicit origins only: a `*` entry is not honoured, because credentialed CORS must never reflect arbitrary origins. |
| `SAMPATI_SCHEDULER_ENABLED` | `true` | Enables 6-hourly UTC cron dispatch in Tokio worker. |
| `SAMPATI_AI_PROVIDER` | `none` | `none`, `openai`, `anthropic`, or `ollama`. |

## CLI Subcommands (`sampati-ce`)

```bash
cd backend
cargo run --bin sampati-ce -- serve
cargo run --bin sampati-ce -- bootstrap --org-name "Acme" --entity-name "Acme IN" --admin-email "admin@acme.in" --admin-name "Admin" --admin-password "StrongPassword123!"
cargo run --bin sampati-ce -- sync-plugins --plugins-dir ./plugins
cargo run --bin sampati-ce -- rotate-encryption-keys
cargo run --bin sampati-ce -- run-ai-evals --evals-dir evals
cargo run --bin sampati-ce -- export-openapi --out ../docs/openapi.json
```

## One-Command Installer (Linux, macOS & Windows), Docker & Native Mode

- **Linux / macOS ([`scripts/install.sh`](../../scripts/install.sh)):** Interactive terminal wizard (and `--yes` scripted mode) generating `.env` (`chmod 600`) with fresh random AES-256-GCM & JWT secrets:
  - **Docker mode:** Prebuilt multi-arch GHCR images via [`compose.prod.yml`](../../compose.prod.yml) (or local build via [`docker-compose.yml`](../../docker-compose.yml)) with optional Caddy automatic Let's Encrypt HTTPS (`--profile https`).
  - **Direct native mode:** Compiles `sampati-ce` + Next.js `.next/standalone`, installs `sampati-ctl` (`start`, `stop`, `restart`, `status`, `logs`, `backup`, `rotate-keys`), and optionally registers `sampati.service` (`systemd`).
- **Windows PowerShell ([`scripts/install.ps1`](../../scripts/install.ps1)):** `irm https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/main/scripts/install.ps1 | iex` supports both **Docker Desktop** (pull GHCR or build locally) and **Direct Native Windows** builds (requires Rust, Visual Studio C++ Build Tools, and Node.js 20+, installing `sampati-ce.exe` + `bin\sampati-ctl.cmd` / `sampati-ctl.ps1` with UTF-8 without BOM `.env`).

Frontend API requests use same-origin `/v1/*` proxied at runtime ([`frontend/src/app/v1/[...path]/route.ts`](../../frontend/src/app/v1/%5B...path%5D/route.ts)) to `SAMPATI_INTERNAL_API_URL`, so prebuilt Docker images work on any IP, hostname, or HTTPS domain without rebuilding.

```bash
# Quick manual local Docker build
cp .env.example .env
# Set SAMPATI_ENV=production and populate SAMPATI_ENCRYPTION_KEYS (keep the "v1:" prefix), SAMPATI_JWT_SECRET and SAMPATI_API_KEY_DIGEST_SECRET
docker compose up --build -d
```

Docker Compose publishes the API on `127.0.0.1:${SAMPATI_API_PORT:-8000}` and the dashboard on `${SAMPATI_WEB_LISTEN:-3000}`. Override either in `.env` when the default port is taken, and in split deployments keep `SAMPATI_CORS_ORIGINS` equal to the URL opened in the browser (same-host reverse-proxy setups are allowed automatically) — otherwise unsafe requests fail with `CSRF origin validation failed`. Step-by-step verification and common first-install errors are in the [README troubleshooting table](../../README.md#troubleshooting-the-first-install).
