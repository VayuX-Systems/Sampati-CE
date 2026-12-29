# Contributor & Open-Core Licensing Guide

| Repository | License | Purpose |
|---|---|---|
| [`VayuX-Systems/sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk) | **MIT** | Manifest, evidence, and control schemas, base classes, CLI, contract harness. Commercial & proprietary plugins allowed. |
| **`VayuX-Systems/Sampati-CE` (`sampati-ce`)** *(this repo)* | **GNU AGPL-3.0-or-later** | Core engine, REST API, scheduler, CE dashboard, local auth, CSV/JSON exports, BYOK AI helper. |
| `sampati-enterprise` *(separate private repo)* | **PCL** | SSO/SAML/OIDC, granular RBAC, auditor portal, multi-entity CA/CS console, signed evidence packs, Helm chart. |

## Contributor Obligations

- Accept the **[Contributor License Agreement (`CONTRIBUTOR_LICENSE_AGREEMENT.md`)](../CONTRIBUTOR_LICENSE_AGREEMENT.md)** (strictly a one-way grant; contributors receive no licensing or ownership rights).
- Sign off every commit with DCO (`git commit -s`).
- Never introduce GPL-incompatible proprietary code into `sampati-ce`.
- Keep plugin SDK changes in `sampati-sdk` strictly backward-compatible within a major version (`v1`).
- See [`../LICENSES.md`](../LICENSES.md) and [`../CONTRIBUTING.md`](../CONTRIBUTING.md) for full details.
