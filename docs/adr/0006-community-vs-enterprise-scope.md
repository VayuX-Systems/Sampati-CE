# ADR-0006: Community Edition (`AGPL-3.0-or-later`) vs Enterprise Edition (`PCL`) Product Scope

- **Status:** Accepted
- **Date:** 2026-12-26
- **Deciders:** VayuX Systems LLP Engineering

## Context

`sampati-ce` (`GNU AGPL-3.0-or-later`) is designed to be a complete, premium-grade compliance platform for individual organizations — not a crippled demo. At the same time, commercial enterprise features belong strictly inside the separate private `sampati-enterprise` (`PCL`) repository extending CE through [`AppExtensionHooks`](../../backend/crates/sampati-core/src/core/extensions.rs). Without an explicit written boundary, contributors risk building Enterprise capabilities into `sampati-ce` by mistake or stripping practical day-to-day capabilities out of Community Edition.

## Decision Rule (Quick Gate for Contributors & Reviewers)

- **Community Edition (`sampati-ce`, AGPL-3.0-or-later):** Belongs here if the feature helps **a single organization** collect telemetry, evaluate controls, track findings, manage evidence, notify internal teams, and export audit-ready proof cleanly on a single host.
- **Enterprise Edition (`sampati-enterprise`, PCL):** Must live **strictly outside `sampati-ce`** if the feature provides **corporate SSO/SCIM, multi-client/multi-tenant management, external auditor portals, formal GRC approval chains, horizontal multi-node HA infrastructure, SIEM forwarding, or commercial compliance support**.

---

## Scope Matrix

| Capability Area | `sampati-ce` (`AGPL-3.0-or-later`) — Premium Business Core | `sampati-enterprise` (`PCL`) — Commercial Tier |
|---|---|---|
| **Compliance Engine** | Unlimited platform/compliance plugins, YAML + isolated JS/TS/Rust subprocess rules, configurable cron scheduler, background Tokio worker, strict `unknown` on missing/stale/partial evidence | Cross-framework control inheritance & automated crosswalk mapping engine, custom SLA policies |
| **Plugin Ecosystem** | Community Marketplace (commit-SHA + SHA-256 verified & unverified warning flow), `.tgz`/`.zip` & YAML upload, per-instance AES-256-GCM credentials & CLI key rotation | SLA-backed official/certified Enterprise connector packs, private internal organization plugin registry & detached KMS/Cosign verification |
| **Dashboard & Triage** | Full Overview posture scoring, framework progress, severity analytics, Finding detail drawer, owner assignment, triage notes, one-click re-check, custom report packs | Executive multi-entity rollup dashboard, department/subsidiary scorecards, white-label organization branding |
| **Evidence & Audit Trail** | Immutable SQLite WAL (`evidence`, `audit_events`) triggers, SHA-256 hashes, manual policy attestation uploads with expiry dates, CSV (formula-safe) & JSON scoped exports | External S3/GCS/Azure immutable WORM (`Object Lock`) blob storage, cryptographically signed audit evidence packs, formal Risk Register & Exception Approval workflows |
| **Identity & Access** | Local accounts with Argon2id + HS256 JWT revocation, CSRF/rate-limiting, 3 built-in roles (`admin`, `editor`, `viewer`), admin password resets | SAML 2.0 / OIDC SSO (Okta, Entra ID, Google Workspace), SCIM directory sync, MFA/WebAuthn policy enforcement, granular custom RBAC & framework-scoped permissions |
| **Tenancy & External Audit** | Single organization + primary entity per deployment | Multi-organization / CA & vCISO multi-client control plane, time-boxed External Auditor Portal, structured PBC request & sign-off workflows |
| **Notifications & AI** | Single-org alert webhooks / Slack / Email digests (future CE), assistive BYOK / local Ollama AI with deterministic Verhoeff Indian PII redaction | Bi-directional Jira / ServiceNow remediation workflows, SIEM/Syslog/OpenTelemetry audit log streaming |
| **Deployment & Scale** | Single-command Docker / Caddy HTTPS + Direct Native (`sampati-ctl`), embedded SQLite WAL (`0` external DB deps) | PostgreSQL/RDS + Redis distributed worker horizontal HA scaling, AWS KMS / HashiCorp Vault master key integration, Kubernetes Helm chart |

## Guardrails

1. **Never gate core security or correctness in CE:** Encryption at rest, immutable audit triggers, Verhoeff PII redaction, strict `unknown` rule semantics, and RBAC route enforcement stay 100% open in `sampati-ce`.
2. **Never merge Enterprise scope into `sampati-ce`:** New multi-org consoles, SAML/OIDC SSO, SCIM, external auditor portals, or Postgres/S3 WORM adapters must hook in via [`AppExtensionHooks`](../../backend/crates/sampati-core/src/core/extensions.rs) inside `sampati-enterprise` rather than entering `sampati-ce`.
