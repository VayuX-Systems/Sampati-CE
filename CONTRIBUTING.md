# Contributing to Sampati Community Edition (`sampati-ce`)

Thank you for helping build **Sampati**, the India-first open-core compliance automation platform by VayuX Systems LLP!

---

## 1. Contributor License Agreement (CLA) & DCO Sign-Off

All contributions to this repository are governed by **[`CONTRIBUTOR_LICENSE_AGREEMENT.md`](CONTRIBUTOR_LICENSE_AGREEMENT.md)** (a one-way grant to VayuX Systems LLP granting no licensing or ownership rights to contributors) and require a **Developer Certificate of Origin (DCO)** sign-off on every commit:

```bash
git commit -s -m "feat(core): verify immutable evidence checksums"
```

If you forgot `-s` on your last commit:

```bash
git commit --amend --signoff --no-edit
```

Submitting a pull request with DCO-signed commits and confirming the PR checklist confirms your acceptance of [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](CONTRIBUTOR_LICENSE_AGREEMENT.md).

---

## 2. Architectural & Licensing Boundaries

Please read [`docs/handbook/01-architecture-and-repo-layout.md`](docs/handbook/01-architecture-and-repo-layout.md) and [`docs/adr/`](docs/adr/) before making structural changes:

1. **Never hard-code platforms or laws in core or UI:**
   - Core engine (`backend/`) and dashboard (`frontend/`) must remain platform- and law-agnostic.
   - Integrations and regulatory frameworks belong in separate plugin packages built with [`sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk).
2. **Plugin contract changes belong in `sampati-sdk`:**
   - Schema changes (`manifest`, `evidence`, `control`) must go to [`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk) (MIT) with an ADR in `docs/adr/`.
3. **Keep Enterprise (PCL) code out of `sampati-ce`:**
   - Do not add Enterprise-only features (SSO/SAML/OIDC, granular RBAC, multi-entity CA/CS console, auditor portal) to `sampati-ce`.
   - Use [`AppExtensionHooks`](backend/src/sampati_ce/core/extensions.py) for clean extension hooks.
4. **Never compromise deterministic compliance or security guarantees:**
   - Missing, stale, `partial`, or `error` evidence must **always** evaluate to `unknown` — never `pass`.
   - AI features are assistive only, must run Indian PII redaction before outbound prompts, and must never set compliance status.
   - Never submit GPL-incompatible or proprietary code into `sampati-ce` (`GNU AGPL-3.0`), and never commit `.env` files, credentials, customer data, or real PII.

---

## 3. Definition of Done & Local Quality Gates

Run locally (or `make check-all`):

- **Backend:**
  ```bash
  cd backend
  .venv/bin/ruff check src tests alembic
  .venv/bin/ruff format --check src tests alembic
  .venv/bin/mypy src
  .venv/bin/pytest --cov=sampati_ce --cov-fail-under=75
  .venv/bin/sampati-ce run-ai-evals --eval-dir evals
  ```
- **Database changes:** Add an Alembic migration preserving `org_id`/`entity_id` `FORCE ROW LEVEL SECURITY` policies, `sampati_app` grants, and immutability triggers (`test_postgres_rls.py` runs against Postgres 16 in CI).
- **API / DTO changes:** Regenerate `docs/openapi.json` and `frontend/src/lib/openapi.generated.d.ts` via `make gen-api`.
- **Frontend:**
  ```bash
  cd frontend
  npm run lint && npm run typecheck && npm run build
  ```

---

## 4. Reporting Issues & Security Vulnerabilities

- **Bugs / Feature requests:** Use [`.github/ISSUE_TEMPLATE/`](.github/ISSUE_TEMPLATE/).
- **Security vulnerabilities:** **Never** open a public issue. Email `contact@vayuxsystems.com` per [`SECURITY.md`](SECURITY.md).
