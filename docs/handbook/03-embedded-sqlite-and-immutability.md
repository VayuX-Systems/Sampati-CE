# 03 — Embedded SQLite Schema, Immutability & Encryption

All persistence lives in [`backend/crates/sampati-core/src/db/schema.sql`](../../backend/crates/sampati-core/src/db/schema.sql), initialized automatically via `rusqlite` (`bundled` SQLite) with:

- `PRAGMA journal_mode = WAL;`
- `PRAGMA foreign_keys = ON;`
- `PRAGMA synchronous = NORMAL;`
- `PRAGMA busy_timeout = 5000;`

## All 16 Tables

1. `organizations` — Tenant root (`plan = 'community'`, `edition = 'ce'`).
2. `entities` — Legal entities scoped by `org_id`.
3. `users` — Local RBAC accounts (`admin`, `editor`, `viewer`) with Argon2id hashes.
4. `encrypted_secrets` — Versioned AES-256-GCM ciphertexts scoped by `(org_id, entity_id)`.
5. `plugin_instances` — Configured platform connectors referencing `encrypted_secrets` IDs only (`secret_refs`).
6. `evidence` — **Immutable append-only** collected records linking `supersedes_id` and SHA-256 `content_hash`.
7. `manual_evidence_uploads` — Human policy attestations and uploaded blob metadata (`storage_key`, `expires_at`, SHA-256 hash).
8. `controls` — Reconciled control catalog synced from compliance plugin packs.
9. `findings` — Deterministic posture state per `(org_id, entity_id, framework, control_id, resource_id)` with owner & triage notes.
10. `finding_history` — Status transition ledger recorded whenever finding status changes.
11. `audit_events` — **Immutable append-only** system and operator audit log with automatic secret redaction.
12. `exports` — CSV and JSON snapshot records with SHA-256 checksums.
13. `job_runs` — Persistent Tokio job queue state with unique `idempotency_key`.
14. `framework_chunks` — Parsed compliance clause excerpts powering deterministic retrieval.
15. `revoked_tokens` — JWT `jti` revocation denylist populated on `/logout` and `/change-password`.
16. `ai_provider_configs` — Per-org LLM provider settings referencing encrypted API key IDs.

## Immutability & Tenant Isolation

- **SQLite Triggers (`schema.sql`):** `trg_evidence_no_update`, `trg_evidence_no_delete`, `trg_audit_events_no_update`, and `trg_audit_events_no_delete` invoke `SELECT RAISE(ABORT, ...)` on any `UPDATE` or `DELETE`. Deleting a plugin instance removes its `encrypted_secrets` and `plugin_instances` rows while preserving historical `evidence` (`plugin_instance_id` has no cascading action).
- **Typed Tenant Scoping:** Queries require `TenantScope { org_id, entity_id }` in [`db/mod.rs`](../../backend/crates/sampati-core/src/db/mod.rs) and [`core/crypto.rs`](../../backend/crates/sampati-core/src/core/crypto.rs).
- **Key Rotation:** Prepend a new `v2:<key>` entry to `SAMPATI_ENCRYPTION_KEYS` and run `sampati-ce rotate-encryption-keys` to re-encrypt every secret under the primary key cleanly.
