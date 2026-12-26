# ADR-0005: Security, Credential Handling, Auditability, and Multi-Tenancy

- **Status:** Accepted
- **Date:** 2026-12-19
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

Sampati is a security and compliance product handling sensitive read-only cloud/SaaS credentials, compliance posture, and audit evidence. A compromise of Sampati itself destroys customer trust.

## Decision

1. **Multi-tenancy & PostgreSQL Row-Level Security (RLS):**
   - Every tenant-owned table includes `org_id` and `entity_id` (or `org_id` for org-level tables: `entities`, `users`, `audit_events`).
   - PostgreSQL migrations enable `ALTER TABLE ... ENABLE ROW LEVEL SECURITY` and `FORCE ROW LEVEL SECURITY`, binding access to `current_setting('app.current_org_id', true)` and `current_setting('app.current_entity_id', true)`.
   - Every request and worker task opens its DB session inside a tenant context executing `SET LOCAL`.
   - Automated tests verify cross-tenant read/write attempts return zero rows or fail.

2. **Credentials at rest & secret scrubbing:**
   - Plugin credentials are never stored inline in `plugin_instances.config`. They are stored separately in `encrypted_secrets`, encrypted using **Fernet (AES-128-CBC + HMAC-SHA256)** via `MultiFernet` with key versioning (`key_id`) to support seamless key rotation.
   - `SAMPATI_ENCRYPTION_KEYS` is supplied via environment or secret manager at runtime (never committed to git).
   - Structured logs, exception handlers, normalizer outputs, and evidence records pass through a secret redaction filter stripping known secret values and high-risk keys (`token`, `secret`, `password`, `api_key`, `private_key`, `authorization`, `cookie`).

3. **Immutable evidence & append-only audit trail:**
   - `evidence` rows are never updated or deleted; fresh collections insert a new row with `supersedes_id` pointing to the prior record. PostgreSQL triggers reject `UPDATE` and `DELETE` on `evidence` and `audit_events`.
   - `audit_events` records logins, failed logins, user role changes, plugin config edits, secret rotations, collection/evaluation triggers, finding triage, exports, and AI requests.

4. **Local auth (CE):**
   - Passwords hashed with **Argon2id** (`argon2-cffi`).
   - Short-lived signed JWT tokens delivered via `HttpOnly`, `SameSite=Lax` cookies (and optional `Authorization: Bearer` header for automation).
   - Security headers (`X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, restrictive CSP defaults) applied by middleware.
   - Role checks enforced on the backend (`admin`, `editor`, `viewer`); frontend hiding is strictly UX convenience.

5. **AI data handling:**
   - Deterministic Indian PII redaction (Aadhaar with Verhoeff checksum, PAN, GSTIN, email, phone) runs before any prompt leaves Sampati.
   - Provider-agnostic interface supports local Ollama models for zero-egress deployments.
   - Customer data is never used for training.

## Consequences

- Production startup refuses weak/default encryption or JWT keys when `SAMPATI_ENV=production`.
- Rotating encryption keys re-encrypts `encrypted_secrets` rows without interrupting API reads.
- Plugin sandboxing and cryptographic plugin signing remain required gates before permitting third-party untrusted plugins.
