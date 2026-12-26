# ADR-0002: Embedded SQLite (WAL) & In-Process Tokio Job Worker

- **Status:** Accepted
- **Date:** 2026-12-26
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

Earlier prototypes relied on external PostgreSQL and Redis servers. External database dependencies complicate self-hosting, introduce additional network surfaces for sensitive compliance data, and require managing multiple runtime daemons.

## Decision

1. **Embedded SQLite (`rusqlite` bundled):** Persist all state in a local-first SQLite database (`SAMPATI_DATABASE_PATH`) configured with `PRAGMA journal_mode = WAL`, `PRAGMA foreign_keys = ON`, `PRAGMA synchronous = NORMAL`, and `PRAGMA busy_timeout = 5000`.
2. **In-process Tokio worker & cron scheduler (`worker/mod.rs`):** Persist async collection jobs in SQLite `job_runs` with unique `idempotency_key` deduplication, triggered immediately via `tokio::sync::Notify` for queued API requests and checked on a 60-second ticker for 6-hourly UTC cron slots.

## Consequences

- Zero external database network calls, zero Postgres/Redis containers in Docker Compose (`core` + `frontend` only), and trivial encrypted backups (`sampati.db` + `evidence_blobs/`).
- Idempotent scheduling (`sched:{instance_id}:{YYYY-MM-DD-HH}`) guarantees no duplicate runs on restart within the same schedule slot.
