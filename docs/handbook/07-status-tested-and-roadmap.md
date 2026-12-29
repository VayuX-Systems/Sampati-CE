# 07 — Project Status, Verified Checks & Roadmap

## Current Verified Architecture (v0.1.2-beta line)

- **Rust Core Engine (`backend/`):** Zero Python dependencies; pure Rust (`sampati-core` + `sampati-ce`) using Axum, Tokio worker + 6h UTC scheduler, embedded SQLite (WAL + immutability triggers), AES-256-GCM keyring, Argon2id + HS256 JWTs with `jti` revocation, and subprocess execution of JS/TS and Rust plugins (host OS user privileges — no OS sandbox; install only trusted code).
- **Deterministic Compliance & Privacy Guarantees:**
  - Missing, stale, `partial`, and `error` evidence strictly evaluate to `unknown`.
  - Cross-tenant `TenantScope` isolation and `evidence`/`audit_events` immutability verified by automated tests.
  - Verhoeff-validated Indian PII redaction (`GSTIN`, `PAN`, `AADHAAR`, `EMAIL`, `PHONE_IN`) and retrieval evals verified by automated suites.
- **Next.js 15 TypeScript Dashboard (`frontend/`):** All App Router pages cleanly compile against the regenerated `openapi.json` contract (`eslint --max-warnings 0`, `tsc --noEmit`, `next build`), including **First-Run Setup**, live **Plugin Marketplace** discovery (`GET /v1/marketplace`, `POST /v1/marketplace/install` with commit-SHA + SHA-256 verification and explicit risk confirmation for unverified listings), and persistent UI archive/YAML plugin installation.
- **Automated Integration, E2E & Security Tests:**
  - `backend/`: Rust unit and integration tests across the `backend/crates/sampati-core/tests/` suites, plus the standalone `run-ai-evals` gate, verified offline with ephemeral test plugins only. (Exact counts are intentionally not stated here so this page cannot go stale; CI runs the full suite on every pull request.)
  - `frontend/`: Playwright Chromium E2E suite (`tests/e2e/vertical-slice.spec.ts`) verified against live production builds (`sampati-ce serve` + standalone Next.js) covering first-run setup, unverified Marketplace warning & confirmation modal, `.tgz` + YAML plugin installation, encrypted credentials, cron schedule configuration, collection/evaluation, responsive layouts (`1440x900`, `1280x800`, `390x844`), manual evidence expiry, scoped exports, admin password reset, and cold-restart persistence + clean plugin removal.

## Community Edition Roadmap

- Detached maintainer cryptographic signatures (e.g. Sigstore/Cosign or Ed25519) layered on top of the existing Marketplace 40-char commit SHA + SHA-256 integrity verification.
- Additional community-contributed JS/TS and Rust platform/compliance plugin packages submitted and audited through [`VayuX-Systems/sampati-plugin-sdk/marketplace`](https://github.com/VayuX-Systems/sampati-plugin-sdk/tree/main/marketplace).
- Running the full live Playwright E2E and cold-restart persistence suite inside GitHub Actions CI.
