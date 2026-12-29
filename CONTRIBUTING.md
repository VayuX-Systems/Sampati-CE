# Contributing to Sampati Community Edition (`sampati-ce`)

Thank you for helping build **Sampati**, the India-first open-core compliance automation platform by VayuX Systems LLP!


> **Branch rule (important):** All pull requests must target the **`Development`** branch. `main` is maintainer-only and reserved for verified releases — PRs opened against `main` will be asked to retarget to `Development`. Maintainers merge `Development` into `main` for releases.

---

## 1. Contributor License Agreement (CLA) & DCO Sign-Off

All contributions to this repository are governed by **[`CONTRIBUTOR_LICENSE_AGREEMENT.md`](CONTRIBUTOR_LICENSE_AGREEMENT.md)** (a strictly one-way grant to VayuX Systems LLP that grants **no licensing, ownership, commercial, or Enterprise rights** to contributors) and require a **Developer Certificate of Origin (DCO)** sign-off on every commit:

```bash
git commit -s -m "feat(core): verify immutable evidence checksums"
```

If you forgot `-s` on your last commit:

```bash
git commit --amend --signoff --no-edit
```

Submitting a pull request with DCO-signed commits and confirming the PR checklist confirms your acceptance of [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](CONTRIBUTOR_LICENSE_AGREEMENT.md).

> **Branching Policy:** Target development commits and pull requests at **`Development`**. `main` is reserved for verified releases.

---

## 2. Architectural & Licensing Boundaries

Please read [`docs/handbook/01-architecture-and-repo-layout.md`](docs/handbook/01-architecture-and-repo-layout.md) and [`docs/adr/`](docs/adr/) before making structural changes:

1. **Never hard-code platforms or laws in core or UI:**
   - Core engine (`backend/`) and dashboard (`frontend/`) must remain platform- and law-agnostic.
   - Integrations and regulatory frameworks belong in standalone plugin packages built with [`VayuX-Systems/sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk).
2. **Keep core Rust + JS/TS only:**
   - Core engine changes belong in `backend/` (Rust). Dashboard changes belong in `frontend/` (TypeScript/React). Plugins run over the frozen v1 subprocess protocol.
   - Contract schema changes belong in [`VayuX-Systems/sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk) (`MIT`) accompanied by an ADR.
3. **Keep Enterprise (`PCL`) code out of `sampati-ce` (`AGPL-3.0-or-later`):**
   - Do not add Enterprise-only features (SSO/SAML/OIDC, SCIM, granular RBAC, multi-entity CA/CS console, external auditor portal, Postgres/S3 WORM HA, or SIEM streaming) to `sampati-ce` — see the full boundary in [`docs/adr/0006-community-vs-enterprise-scope.md`](docs/adr/0006-community-vs-enterprise-scope.md).
   - Use [`AppExtensionHooks`](backend/crates/sampati-core/src/core/extensions.rs) for clean extension hooks.
4. **Never compromise deterministic compliance or security guarantees:**
   - Missing, stale, `partial`, or `error` evidence must **always** evaluate to `unknown` — never `pass`.
   - Embedded SQLite stays local-first with zero external database network calls, `TenantScope` filtering, and immutable triggers on `evidence` and `audit_events`.
   - AI features are assistive only, run Indian PII redaction before outbound prompts, and never decide `pass` or `fail`.
   - Never commit `.env` files, `.db` files, credentials, or real PII.

---

## 3. Definition of Done & Local Quality Gates

Run locally (or `make check-all`):

- **Backend (Rust):**
  ```bash
  cd backend
  cargo fmt --check
  cargo clippy --all-targets -- -D warnings
  cargo test
  cargo run --bin sampati-ce -- run-ai-evals --evals-dir evals
  ```
- **API / DTO changes:** Regenerate `docs/openapi.json` and `frontend/src/lib/openapi.types.ts` via `make gen-api`.
- **Frontend (TypeScript):**
  ```bash
  cd frontend
  npm run lint
  npm run typecheck
  npm run build
  ```

---

## 4. Reporting Issues & Security Vulnerabilities

- **Bugs / Feature requests:** Use [`.github/ISSUE_TEMPLATE/`](.github/ISSUE_TEMPLATE/).
- **Security vulnerabilities:** **Never** open a public issue. Email `contact@vayuxsystems.com` per [`SECURITY.md`](SECURITY.md).

---

## Supply-chain pins and how they get bumped

GitHub Actions are pinned to full commit SHAs (version in the trailing
comment), Docker base images to digests (tag kept for readability), and the
installers default to a pinned released version instead of `latest`.
Pinning without an update path rots, so Dependabot
(`.github/dependabot.yml`) proposes weekly bumps for Cargo, npm, GitHub
Actions, Docker base images and Compose images against `Development`.
Review pin-bump PRs like any other change: CI must be green, and a bump that
changes behaviour gets the same scrutiny as a code change. Never re-float a
pin to a tag or `latest` to make a build pass.
