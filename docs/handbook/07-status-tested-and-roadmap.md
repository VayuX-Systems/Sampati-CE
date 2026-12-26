# 07 — Project Status, Verified Checks & Roadmap

## Current Verified Architecture (v0.1.0)

- **Rust Core Engine (`backend/`):** Zero Python dependencies; pure Rust (`sampati-core` + `sampati-ce`) using Axum, Tokio worker + 6h UTC scheduler, embedded SQLite (WAL + immutability triggers), AES-256-GCM keyring, Argon2id + HS256 JWTs with `jti` revocation, and isolated subprocess execution of JS/TS and Rust plugins.
- **Deterministic Compliance & Privacy Guarantees:**
  - Missing, stale, `partial`, and `error` evidence strictly evaluate to `unknown`.
  - Cross-tenant `TenantScope` isolation and `evidence`/`audit_events` immutability verified by automated tests.
  - Verhoeff-validated Indian PII redaction (`GSTIN`, `PAN`, `AADHAAR`, `EMAIL`, `PHONE_IN`) and retrieval evals verified by automated suites.
- **Next.js 15 TypeScript Dashboard (`frontend/`):** All App Router pages cleanly compile against the regenerated `openapi.json` contract (`eslint --max-warnings 0`, `tsc --noEmit`, `next build`).

## Community Edition Roadmap

- Signed OCI/tarball plugin bundle verification (Ed25519 manifest signatures) before auto-loading third-party plugins.
- Additional community-contributed JS/TS and Rust platform/compliance plugin packages in separate repositories built against `@sampati/sdk` and `sampati-sdk`.
- Expanded Playwright end-to-end suite running against a live `sampati-ce serve` instance in CI.
