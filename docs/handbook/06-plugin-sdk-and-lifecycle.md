# 06 — Plugin SDK & Subprocess Lifecycle

Sampati plugins live outside the core repository and are authored with the MIT-licensed [`VayuX-Systems/sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk) using either:

- **JavaScript / TypeScript (`@sampati/sdk` on Node 22+)**,
- **Rust (`sampati-sdk` compiled binary)**, or
- **Declarative YAML (`controls/*.yaml` with `engine: yaml` or `manual`)**.

## Isolation Model

1. Place built plugin directories inside `SAMPATI_PLUGINS_DIR` (`./plugins` locally, `/app/plugins` in Docker).
2. Each plugin directory contains `manifest.yaml`, optional `controls/*.yaml` & `laws/*.md` (compliance plugins), and its built JS/binary entrypoint (e.g., `dist/plugin.js`).
3. `sampati-ce` validates every manifest and control file against the frozen v1 JSON schemas.
4. When invoking `health_check`, `collect`, or `evaluate_check`, `SubprocessPluginExecutor` spawns the plugin command in `plugin_dir` using `env_clear()` (only `PATH` and `NODE_PATH` retained), sends one JSON `ProtocolRequest` on `stdin`, enforces a 30-second timeout (`kill_on_drop`), and parses one JSON `ProtocolResponse` from `stdout`.
5. Decrypted secrets are passed only for the target `TenantScope` in ephemeral stdin JSON; **current boundary:** plugins run under the same OS user privileges as the server (no OS-level UID/filesystem/network sandbox yet) — install only plugins you trust as code.

## Persistent UI Installation & Community Marketplace

Plugins can be installed directly from the **Plugins** dashboard UI cleanly without touching Docker host mounts:

1. **Community Plugin Marketplace (`GET /v1/marketplace`, `POST /v1/marketplace/install`):** Discovers plugins registered in [`sampati-plugin-sdk/marketplace/`](https://github.com/VayuX-Systems/sampati-plugin-sdk/tree/main/marketplace).
   - Every release (whether maintainer-verified or pending community submission) pins an exact SemVer `version`, immutable 40-char Git `commit_sha`, `artifact_sha256`, and `manifest_sha256`.
   - **Verified plugins** install cleanly after checksum verification; **unverified (`pending`) plugins** display prominent security warnings with upstream commit links and require explicit admin confirmation (`allow_unverified: true`); **revoked releases** are blocked and trigger alerts on existing installations.
2. **Private Package Upload (`POST /v1/plugins/install`):** Accepts `.tar.gz`, `.tgz`, or `.zip` platform/compliance plugin archives with path-traversal, symlink, and unpacked size guards.
3. **Declarative YAML Compliance Pack (`POST /v1/plugins/install-yaml`):** Installs pure-YAML/manual compliance frameworks directly from `manifest.yaml` and `controls.yaml`.

All installed plugins persist inside `SAMPATI_PLUGINS_DIR` (`sampati_plugins` volume in Docker) and SQLite `installed_plugins` across restarts until disabled (`PATCH /v1/plugins/catalog/{plugin_id}`) or permanently removed (`DELETE /v1/plugins/catalog/{plugin_id}`).

## Local Plugin Authoring & Submission Workflow

```bash
cd ../sampati-sdk
npx sampati-sdk init platform "My Platform" --out ../plugins
npx sampati-sdk validate ../plugins/sampati-plugin-my-platform
npx sampati-sdk marketplace audit ../plugins/sampati-plugin-my-platform
npx sampati-sdk marketplace submit ../plugins/sampati-plugin-my-platform \
  --repo https://github.com/YOUR_ORG/sampati-plugin-my-platform \
  --out ./marketplace
```

## Marketplace Quality Badges & Publisher Criteria

Badges shown on `/plugins` are computed strictly from the marketplace registry (`frontend/src/lib/marketplace-badges.ts`), never from self-claimed text in `author.name` or `description`. If the registry does not attest a property (such as independent publisher identity or cryptographic signatures in v1), no badge is rendered for it.

| Badge | Criteria in registry metadata |
|---|---|
| **Reviewed** | Active release matches `latest_verified_version` and has `verification.status: "verified"` with non-empty `reviewed_by` and a valid `reviewed_at` timestamp |
| **Unreviewed** | Missing complete maintainer review metadata or valid timestamp |
| **Revoked** | `verification.status: "revoked"` (install blocked) |
| **Commit pinned** | `commit_sha` is a 40-character lowercase Git commit SHA |
| **SHA-256 pinned** | Both `artifact_sha256` and `manifest_sha256` are 64-character lowercase hex digests |
| **Updated YYYY-MM-DD** | Valid `published_at` timestamp on the release entry |

Publisher verification and cryptographic signature badges are intentionally omitted until registry metadata attests them; the install dialog still warns on every unsigned or unreviewed release before installation.
