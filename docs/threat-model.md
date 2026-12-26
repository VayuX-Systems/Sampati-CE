# Threat Model — Sampati Community Edition (v1)

Aligned with OWASP ASVS Level 2 principles for self-hosted compliance tooling.

| Threat | Vector | Mitigation |
|---|---|---|
| Credential leak | Secret logged, serialized in API response, or stored in evidence JSON | Separate `encrypted_secrets` table (`MultiFernet`), secret-key & regex scrubber in `structlog`, normalizer, and SDK `CollectContext.sanitize()`. |
| Cross-tenant data exposure | Missing `WHERE org_id = ...` filter or manipulated resource ID | `org_id` + `entity_id` on every row, PostgreSQL `FORCE ROW LEVEL SECURITY` via `SET LOCAL app.current_*`, automated isolation tests. |
| Evidence or audit tampering | Malicious edit/delete of historical evidence or audit logs | PostgreSQL triggers reject `UPDATE`/`DELETE` on `evidence` and `audit_events`; SHA-256 `content_hash` and `supersedes_id` chain; export checksums. |
| False compliance pass | Platform API timeout or partial fetch silently treated as `pass` | Rule evaluator returns `unknown` whenever evidence is missing, stale, or `partial`. Never defaults to `pass`. |
| Privilege escalation | Frontend-only role checks or tampered JWT | Backend FastAPI dependencies enforce `admin`/`editor`/`viewer` roles; Argon2id passwords; `HttpOnly` `SameSite=Lax` cookies; production refuses weak JWT keys. |
| Malicious third-party plugin | In-process arbitrary Python execution | Beta policy: install only VayuX-built or reviewed plugins. Signing and container isolation are explicit gates before untrusted third-party plugins. |
| PII egress to external LLM | Evidence or user query containing Aadhaar/PAN/GSTIN sent to cloud LLM | Regex + Verhoeff-validated Indian PII redaction runs before outbound prompts; BYOK is opt-in and local Ollama is supported. |
| Supply chain compromise | Unpinned dependency or leaked token in repo | Lockfiles/pins, GitHub Actions `gitleaks`, `trivy`, and CycloneDX SBOM generation. |
