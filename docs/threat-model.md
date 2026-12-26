# Threat Model — Sampati Community Edition (v1)

Aligned with OWASP ASVS Level 2 principles for local-first self-hosted compliance tooling.

| Threat | Vector | Mitigation |
|---|---|---|
| Credential leak | Secret logged, serialized in API response, or stored in evidence JSON | Separate `encrypted_secrets` table using AES-256-GCM multi-key `KeyRing`; secret-key & token regex scrubbing (`redact_secrets_value`) across evidence, audit metadata, and subprocess errors. |
| Cross-tenant data exposure | Missing `WHERE org_id = ...` filter or manipulated resource ID | Mandatory `org_id` + `entity_id` columns scoped everywhere via typed `TenantScope { org_id, entity_id }` helper queries (`encrypted_secrets`, `plugin_instances`, `evidence`, `findings`, `exports`, `job_runs`), verified by integration tests. |
| Evidence or audit tampering | Malicious edit/delete of historical evidence or audit logs | SQLite `BEFORE UPDATE` and `BEFORE DELETE` triggers (`trg_evidence_no_*`, `trg_audit_events_no_*`) raise `ABORT` on mutation attempts; SHA-256 `content_hash` and `supersedes_id` history chain; export SHA-256 checksums. |
| External DB data egress | Sending compliance evidence over external database networks | Embedded local SQLite (`WAL`) and `LocalFilesystemStorage` keep 100% of telemetry and documents inside the local host volume. |
| False compliance pass | Platform API timeout or partial fetch silently treated as `pass` | Deterministic evaluator (`rule_evaluator.rs`) forces `unknown` whenever evidence is missing, stale, `partial`, or `error` — even clamping subprocess plugin outputs if source evidence is incomplete or stale. |
| Privilege escalation | Frontend-only role checks or tampered JWT | Axum routes enforce `admin` / `editor` / `viewer` role ranks (`Role`), Argon2id passwords, HS256 JWTs with `jti` revocation denylist (`revoked_tokens`), login rate limiting (`429`), and CSRF `Origin` checks. |
| Malicious or buggy plugin | In-process DB/filesystem access or secret leakage by third-party plugin | Plugins execute in isolated OS child processes (`Command::env_clear()`, explicit safe env vars only, canonical path boundary checks, 30s timeout) over stdin/stdout JSON v1 with zero SQLite handle or keyring access. |
| CSV/file injection & upload traversal | Formula payloads in exports or crafted filenames on manual upload | `neutralize_csv_cell` escapes leading `=`, `+`, `-`, `@`, `\t`, `\r`; `LocalFilesystemStorage` rejects `..`/absolute paths, enforces `max_upload_bytes` (`413`), and serves downloads with `X-Content-Type-Options: nosniff`. |
| PII egress to external LLM | Evidence or policy text containing Aadhaar/PAN/GSTIN sent to cloud LLM | Verhoeff-validated Aadhaar, PAN, GSTIN, email, and Indian phone redaction (`pii_redactor.rs`) executes deterministically before outbound LLM calls; offline retrieval works with zero external network calls. |
