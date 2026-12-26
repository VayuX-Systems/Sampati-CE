# ADR-0005: Credential Encryption, Immutability & Subprocess Isolation

- **Status:** Accepted
- **Date:** 2026-12-26
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

Compliance platforms store API tokens, audit trails, evidence snapshots, and sensitive organizational documents. Weak isolation or mutable evidence breaks audit defensibility.

## Decision

1. **AES-256-GCM envelope encryption:** Secrets (`encrypted_secrets`) are encrypted at rest with a versioned multi-key `KeyRing` (`SAMPATI_ENCRYPTION_KEYS`), referenced by UUID ID only in `plugin_instances.secret_refs` and `ai_provider_configs`, and rotated via `sampati-ce rotate-encryption-keys`.
2. **Database immutability:** SQLite triggers `trg_evidence_no_update`, `trg_evidence_no_delete`, `trg_audit_events_no_update`, and `trg_audit_events_no_delete` reject any attempt to alter or remove historical evidence or audit events.
3. **Subprocess sandboxing:** Child plugin processes start with `cmd.env_clear()` (retaining only `PATH` and `NODE_PATH`), canonicalized directory boundaries inside `plugin_dir`, 30-second execution deadlines (`kill_on_drop`), and decrypted secrets delivered exclusively for the active `TenantScope` in ephemeral stdin JSON.
4. **Browser & auth security:** Argon2id passwords, HS256 JWTs with `jti` denylist (`revoked_tokens`), `HttpOnly; SameSite=Lax` cookies, CSRF `Origin` checks on unsafe cookie requests, login rate limiting (`429`), and mandatory secret/PII scrubbing.
