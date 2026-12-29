# License Summary (`sampati-ce`)

Sampati uses an open-core licensing boundary across separate repositories.

---

## 1. Sampati Community Edition (`sampati-ce` — this repository) — GNU AGPL-3.0-or-later

All engine, dashboard, and deployment code in this repository — the Rust core engine (`backend/crates/`), SQLite schema and immutability triggers, Tokio background worker, Next.js TypeScript dashboard (`frontend/`), Docker deployment files, and CE documentation — is licensed under the **GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)**.

- **Bundled compliance packs (`backend/plugins/*`):** Each of the 8 pre-installed declarative compliance pack manifests declares the **MIT License**, allowing reuse of pack YAML definitions without AGPL-3.0-or-later reaching into independent compliance packs.

- **Full license text:** [`LICENSE`](LICENSE)
- **Key obligations:**
  - You may freely use, inspect, modify, self-host, and redistribute Sampati CE.
  - If you modify Sampati CE and make it available over a network (SaaS), you must provide the Corresponding Source to users under `AGPL-3.0-or-later`.
  - You may not distribute closed-source modified versions of Sampati CE.

---

## 2. Companion Plugin SDK (`sampati-sdk`) — MIT License

The companion plugin contract toolkit lives in a separate repository ([`VayuX-Systems/sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk)) under the **MIT License**, allowing third parties and organizations to build open-source or proprietary JS/TS or Rust plugins communicating over the frozen v1 stdin/stdout JSON subprocess protocol without AGPL-3.0-or-later reaching into standalone plugins.

---

## 3. Enterprise Edition (`sampati-enterprise`) — Separate Private Repository

Commercial Enterprise Edition features (multi-entity CA/CS console, scoped auditor portal, SAML/OIDC SSO, granular RBAC, signed evidence packs, Helm charts) live in a separate private repository under VayuX Systems LLP's **Proprietary Commercial License (PCL)** and connect through [`AppExtensionHooks`](backend/crates/sampati-core/src/core/extensions.rs).

---

## 4. Third-Party Dependencies

Runtime and development dependencies are pinned in [`backend/Cargo.toml`](backend/Cargo.toml), [`backend/Cargo.lock`](backend/Cargo.lock), [`frontend/package.json`](frontend/package.json), and [`frontend/package-lock.json`](frontend/package-lock.json).

---

## 5. Contributing, CLA & DCO

All contributions to `sampati-ce` are governed by [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](CONTRIBUTOR_LICENSE_AGREEMENT.md) (granting **no licensing or ownership rights** to contributors) and require DCO commit sign-off (`git commit -s`). See [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`docs/contributor-licensing.md`](docs/contributor-licensing.md).
