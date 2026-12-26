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

## One-Command Installer, Docker & Native Mode

[`scripts/install.sh`](../../scripts/install.sh) provides an interactive terminal wizard (and `--yes` scripted mode) supporting both:
- **Docker mode:** Prebuilt multi-arch GHCR images via [`compose.prod.yml`](../../compose.prod.yml) (or local build via [`docker-compose.yml`](../../docker-compose.yml)) with optional Caddy automatic Let's Encrypt HTTPS (`--profile https`).
- **Direct native mode:** Compiles `sampati-ce` + Next.js `.next/standalone`, generates `.env` (`chmod 600`) with fresh random AES-256-GCM and JWT keys, installs `sampati-ctl` (`start`, `stop`, `restart`, `status`, `logs`, `backup`, `rotate-keys`), and optionally registers `sampati.service` (`systemd`).

Frontend API requests use same-origin `/v1/*` proxied at runtime ([`frontend/src/app/v1/[...path]/route.ts`](../../frontend/src/app/v1/%5B...path%5D/route.ts)) to `SAMPATI_INTERNAL_API_URL`, so prebuilt Docker images work on any IP, hostname, or HTTPS domain without rebuilding.

```bash
# Quick manual local Docker build
cp .env.example .env
# Set SAMPATI_ENV=production and populate SAMPATI_ENCRYPTION_KEYS & SAMPATI_JWT_SECRET
docker compose up --build -d
```
