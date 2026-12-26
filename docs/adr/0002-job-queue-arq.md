# ADR-0002: Job Queue Selection — ARQ over Celery

- **Status:** Accepted
- **Date:** 2026-12-19
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

Sampati needs a Redis-backed background job queue for scheduled evidence collection, on-demand plugin collection, control re-evaluation cycles, and export generation. Slide 30 left **ARQ vs Celery** as an open decision.

## Decision

Adopt **ARQ** as the Community Edition job queue and cron scheduler.

## Rationale

| Criterion | ARQ | Celery |
|---|---|---|
| Async support | Native `asyncio` (matches FastAPI + SQLAlchemy async + `httpx`) | Sync-first; requires workarounds for async DB/HTTP stacks |
| Operational footprint | Single lightweight worker process, minimal config | Broker + result backend + Celery Beat + complex tuning |
| Self-host simplicity | Ideal for MSME Docker Compose deployments | Higher memory/ops overhead |
| Retries & backoff | Built-in `max_tries` and exponential defer | Mature, richer workflows (chords/chains) |
| Idempotency | Explicit deterministic `_job_id` deduplication keys | Supported via locks/custom middleware |
| Audit durability | Backed by PostgreSQL `job_runs` state table as source of truth | Same pattern required |

## Consequences

- All jobs MUST be idempotent and retry-safe; `job_runs` in PostgreSQL records authoritative status (`queued`, `running`, `succeeded`, `partial`, `failed`), attempts, error details, and timestamps so Redis volatility never hides failed compliance runs.
- Because the job interface lives behind thin wrapper functions in `sampati_ce/worker/tasks.py`, migrating to a heavier distributed broker or Temporal later remains localized.
- If a collection job fails or times out, the pipeline records partial/failed state and turns dependent findings `unknown` — never `pass`.
