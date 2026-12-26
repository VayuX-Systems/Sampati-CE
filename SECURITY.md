# Security Policy (`sampati-ce`)

Sampati is a compliance automation platform. Security vulnerabilities in Sampati itself are treated as release blockers.

## Supported Versions

| Version / Branch | Supported |
|---|---|
| `main` (`0.1.x` Community Edition) | Yes |
| Older pre-V1 prototypes (retired) | No |

## Reporting Vulnerabilities

Please do **not** open public GitHub issues for security vulnerabilities.
Email **`contact@vayuxsystems.com`** with subject `[SECURITY] Sampati CE: <brief summary>` and include reproduction steps and impact. We aim to acknowledge reports within **48 hours**.

## Security Guarantees in Community Edition

- **Credentials at rest:** Fernet (`MultiFernet`) encrypted in `encrypted_secrets`, referenced by ID only, rotatable (`sampati-ce rotate-encryption-keys`), never written to evidence or logs.
- **Tenant isolation:** `org_id` and `entity_id` on tenant rows with PostgreSQL `FORCE ROW LEVEL SECURITY` enforced under non-superuser `sampati_app`.
- **Immutable records:** Database triggers and SQL `REVOKE` block `UPDATE` and `DELETE` on `evidence` and `audit_events`.
- **Auth & browser hardening:** Argon2id password hashing (`argon2-cffi`), short-lived HS256 JWTs with `jti` revocation denylist, `HttpOnly; SameSite=Lax` cookies, CSRF `Origin` checks, login brute-force rate limiting, and strict security headers.
- **AI data handling:** Deterministic Verhoeff-checked Indian PII redaction (Aadhaar, PAN, GSTIN, email, Indian phone) before outbound prompts; optional zero-egress local Ollama provider.
- **Plugin trust (Beta):** In-process plugins; install only first-party or security-reviewed plugins until cryptographic signing and container/subprocess isolation ship.

See [`docs/threat-model.md`](docs/threat-model.md) for the full OWASP ASVS Level 2 threat model.
