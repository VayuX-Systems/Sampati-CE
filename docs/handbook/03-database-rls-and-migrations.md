# 03 — Database Schema, Row-Level Security & Migrations

Sampati CE uses **PostgreSQL 16** (`pgvector/pgvector:pg16`) with SQLAlchemy 2.0 async (`asyncpg`) and Alembic. Unit tests run on `sqlite+aiosqlite` via the portable `JSONType` column (`JSON().with_variant(JSONB(), "postgresql")`).

---

## Core Tables (16 Total)

| Table | RLS Scope | Immutable? | Key Columns & Purpose |
|---|---|---|---|
| `organizations` | `id = app.current_org_id` | No | `id`, `name`, `slug` (unique), `plan` (`community`), `edition` (`ce`). Top-level tenant. |
| `entities` | `org_id` | No | `id`, `org_id`, `name`, `slug`, `industry`, `country` (`IN`). One business being assessed. |
| `users` | `org_id` | No | `id`, `org_id`, `default_entity_id`, `email` (unique), `full_name`, `password_hash` (Argon2id), `role` (`admin`\|`editor`\|`viewer`), `is_active`, `sso_subject` (EE placeholder), `last_login_at`. |
| `encrypted_secrets` | `org_id` + `entity_id` | No | `id`, `org_id`, `entity_id`, `key_version` (`fernet-<sha256[:12]>`), `ciphertext`, `rotated_at`. Isolated store for plugin credentials and DB-backed AI API keys. |
| `plugin_instances` | `org_id` + `entity_id` | No | `id`, `org_id`, `entity_id`, `plugin_id`, `plugin_version`, `display_name`, `config` (JSONB, non-secret only), `secret_refs` (JSONB field→secret ID map), `schedule_cron`, `status`, `last_error`, `last_health_check_at`, `last_collected_at`, `enabled`. |
| `evidence` | `org_id` + `entity_id` | **YES** (trigger + REVOKE) | `id`, `org_id`, `entity_id`, `plugin_instance_id` (immutable indexed ref, **no FK** as of migration `0004`), `schema_version`, `source_plugin_id`, `evidence_type`, `resource_id`, `resource_name`, `collection_status`, `collection_error`, `raw` (redacted JSONB), `normalized` (redacted JSONB), `content_hash` (SHA-256), `supersedes_id` (self-FK chain), `collected_at`. |
| `manual_evidence_uploads` | `org_id` + `entity_id` | Append-preferred | `id`, `org_id`, `entity_id`, `control_id`, `title`, `document_ref`, `file_type`, `summary`, `content_hash`, `submitted_by`, `expires_at`, `storage_key`, `original_filename`, `mime_type`, `size_bytes`. |
| `controls` | Global read-only catalog | Synced from plugins | `id`, `plugin_id`, `control_id`, `framework`, `framework_version`, unique `(framework, framework_version, control_id)`, `title`, `description`, `category`, `severity`, `requires` (JSONB), `max_evidence_age_hours`, `rule` (JSONB), `manual_evidence` (JSONB), `citations` (JSONB), `remediation`, `owner_role_hint`. |
| `findings` | `org_id` + `entity_id` | Upserted on eval | `id`, `org_id`, `entity_id`, `framework`, `framework_version`, `control_id`, `resource_id`, unique 5-tuple, `control_title`, `severity`, `status`, `reason`, `remediation`, `evidence_ids` (JSONB), `details` (JSONB), `owner_user_id`, `triage_note`, `first_seen`, `last_seen`. |
| `finding_history` | `org_id` + `entity_id` | Append-only by app | `id`, `org_id`, `entity_id`, `finding_id`, `previous_status`, `new_status`, `reason`, `evidence_ids`, `actor_id`, `created_at`. |
| `audit_events` | `org_id` | **YES** (trigger + REVOKE) | `id`, `org_id`, `entity_id`, `actor`, `action`, `target`, `metadata_json` (secret-redacted), `at`. |
| `exports` | `org_id` + `entity_id` | Append-preferred | `id`, `org_id`, `entity_id`, `scope` (JSONB), `format` (`csv`\|`json`), `status`, `created_by`, `checksum` (SHA-256), `row_count`, `content`. |
| `job_runs` | `org_id` + `entity_id` | State-tracked | `id`, `org_id`, `entity_id`, `job_type`, `target_id`, `idempotency_key` (unique), `status` (`queued`\|`running`\|`succeeded`\|`partial`\|`failed`), `attempts`, `result_summary`, `error_message`, `started_at`, `finished_at`. |
| `framework_chunks` | Global public law text | Synced from plugins | `id`, `framework`, `source`, `clause`, `text`, `embedding_json` (reserved for `pgvector`). |
| `revoked_tokens` | `org_id` | Denylist | `jti` (PK), `org_id`, `user_id`, `expires_at`, `revoked_at`. |
| `ai_provider_configs` | `org_id` (unique) | Mutable by admin | `id`, `org_id`, `provider`, `model`, `base_url`, `api_key_secret_id` (FK `encrypted_secrets`), `enabled`. |

---

## Alembic Migration History

Run migrations as the schema owner (`POSTGRES_USER`), **never** as `sampati_app`:

```bash
alembic upgrade head
```

| Revision | File | What It Does |
|---|---|---|
| `20261219_0001` | `20261219_0001_initial_schema_rls.py` | Enables optional `pgvector` extension, creates initial tables, installs `sampati_reject_mutation()` trigger blocking `UPDATE`/`DELETE` on `evidence` and `audit_events`, enables & forces RLS on `organizations`, org-scoped tables, and entity-scoped tables. |
| `20261219_0002` | `20261219_0002_ce_prod_hardening.py` | Idempotently adds file-storage columns to `manual_evidence_uploads`, creates `revoked_tokens` and `ai_provider_configs` with `FORCE RLS`, grants DML to `sampati_app`, and runs `REVOKE UPDATE, DELETE ON TABLE evidence, audit_events FROM sampati_app`. |
| `20261219_0003` | `20261219_0003_rls_auth_helpers.py` | Adds 4 minimal `SECURITY DEFINER` SQL helper functions (`SET search_path = public, pg_temp`) so strict `NOBYPASSRLS` pre-auth flows work safely without exposing tenant data. |
| `20261219_0004` | `20261219_0004_immutable_evidence_fk.py` | Drops the `ON DELETE SET NULL` FK on `evidence.plugin_instance_id` (replaces with plain index) so deleting a `PluginInstance` never attempts an illegal `UPDATE` on immutable `evidence`. |

---

## How Multi-Tenant RLS Works in Practice

Every tenant-scoped request or worker task calls `apply_tenant_rls_context(session, org_id=..., entity_id=...)` ([`db/session.py`](../../backend/src/sampati_ce/db/session.py)), executing transaction-local:

```sql
SELECT set_config('app.current_org_id', :org_id, true);
SELECT set_config('app.current_entity_id', :entity_id, true);
```

Because `FORCE ROW LEVEL SECURITY` is enabled **and** `api`/`worker` connect as `sampati_app` (`NOSUPERUSER`, `NOBYPASSRLS`):
- Even a buggy query missing `WHERE org_id = ...` returns **zero rows** from other orgs.
- Even inside the **same org**, entity-scoped tables return **zero rows** from other entities once `app.current_entity_id` is set.
- `UPDATE` or `DELETE` on `evidence` or `audit_events` fails at **two** independent layers: missing SQL privileges (`REVOKE`) AND the `trg_*_immutable` PL/pgSQL trigger.

### Pre-Auth `SECURITY DEFINER` Helpers (Migration `0003`)

When a request has no tenant JWT yet (or cron scans entities), it calls one of four narrow functions owned by the schema owner (`SET search_path = public, pg_temp`):
1. `sampati_is_bootstrapped() -> boolean` — returns true/false only; never exposes org names or IDs.
2. `sampati_lookup_user_for_login(p_email text)` — exact lowercased email single-row lookup for Argon2id password check.
3. `sampati_check_email_exists(p_email text) -> boolean` — uniqueness check during `POST /v1/users`.
4. `sampati_list_active_entities() -> (org_id, entity_id)` — minimal UUID pairs for ARQ cron fan-out.

---

## Encryption Key Rotation Runbook

`MultiFernet` supports zero-downtime key rotation:

1. Generate a new Fernet key: `NEW_KEY=$(python3 -c "from cryptography.fernet import Fernet; print(Fernet.generate_key().decode())")`.
2. Prepend it in `.env`: `SAMPATI_ENCRYPTION_KEYS="$NEW_KEY,$OLD_KEY"`.
3. Restart `api` and `worker` (new writes use `$NEW_KEY`; reads accept both).
4. Re-encrypt all existing rows: `sampati-ce rotate-encryption-keys` (logs `security.encryption_keys.rotated` audit event per org).
5. Verify no rows reference the old `key_version`, then drop `$OLD_KEY` from `SAMPATI_ENCRYPTION_KEYS` and restart.
