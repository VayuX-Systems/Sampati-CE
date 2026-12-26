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
| `SAMPATI_MARKETPLACE_INDEX_URL` | `sampati-sdk/marketplace/registry.json` | HTTPS (or offline `file://` mirror) index of commit-SHA + SHA-256 pinned community plugins. |
| `SAMPATI_ENCRYPTION_KEYS` | Ephemeral in dev | Comma-separated `version:key` entries for AES-256-GCM `KeyRing` (required in prod). |
| `SAMPATI_JWT_SECRET` | Ephemeral in dev | HS256 signing key (`>=32` chars required in prod). |
| `SAMPATI_CORS_ORIGINS` | `http://localhost:3000` | Allowlisted CORS and CSRF `Origin` values. |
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

## Two-Container Docker Stack

`docker-compose.yml` runs only `core` (`sampati-ce` binary + Node 22 slim for JS/TS plugins) and `frontend` (Next.js standalone), persisting SQLite and uploaded blobs in `sampati_data` and UI-installed/marketplace plugins in `sampati_plugins`. Zero external database containers run or accept inbound connections.

```bash
cp .env.example .env
# Populate SAMPATI_ENCRYPTION_KEYS and SAMPATI_JWT_SECRET
docker compose up --build -d
```
