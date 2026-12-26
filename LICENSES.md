# License Summary (`sampati-ce`)

Sampati uses an open-core licensing boundary across separate repositories.

---

## 1. Sampati Community Edition (`sampati-ce` — this repository) — GNU AGPL-3.0

Everything in this repository — the core engine, FastAPI `/v1` API, ARQ worker, database schema and Alembic migrations, Next.js dashboard, deployment configuration, and CE documentation — is licensed under the **GNU Affero General Public License v3.0 (GNU AGPL-3.0)**.

- **Full license text:** [`LICENSE`](LICENSE)
- **Key obligations:**
  - You may freely use, inspect, modify, self-host, and redistribute Sampati CE.
  - If you modify Sampati CE and make it available over a network (SaaS), you must provide the Corresponding Source to users under GNU AGPL-3.0.
  - You may not distribute closed-source modified versions of Sampati CE.

---

## 2. Companion Plugin SDK (`sampati-sdk`) — MIT License

The companion plugin contract toolkit lives in a separate repository ([`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk)) under the **MIT License**, allowing third parties and organizations to build open-source or proprietary plugins against the frozen `v1` schemas without AGPL-3.0 reaching into plugin packages.

---

## 3. Enterprise Edition (`sampati-enterprise`) — Separate Private Repository

Commercial Enterprise Edition features (multi-entity CA/CS console, scoped auditor portal, SAML/OIDC SSO, granular RBAC, signed evidence packs, Helm charts) live in a separate private repository under VayuX Systems LLP's **Proprietary Commercial License (PCL)** and connect through [`AppExtensionHooks`](backend/src/sampati_ce/core/extensions.py).

---

## 4. Third-Party Dependencies

Runtime and development dependencies are declared in [`backend/pyproject.toml`](backend/pyproject.toml), [`frontend/package.json`](frontend/package.json), and [`frontend/package-lock.json`](frontend/package-lock.json). CI also generates CycloneDX SBOM artifacts.

---

## 5. Contributing, CLA & DCO

All contributions to `sampati-ce` are governed by [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](CONTRIBUTOR_LICENSE_AGREEMENT.md) and require DCO commit sign-off (`git commit -s`). See [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`docs/contributor-licensing.md`](docs/contributor-licensing.md).
