# 06 — Plugin SDK & Subprocess Lifecycle

Sampati plugins live outside the core repository and are authored with the MIT-licensed [`VayuX-Systems/sampati-sdk`](https://github.com/VayuX-Systems/sampati-sdk) using either:

- **JavaScript / TypeScript (`@sampati/sdk` on Node 22+)**,
- **Rust (`sampati-sdk` compiled binary)**, or
- **Declarative YAML (`controls/*.yaml` with `engine: yaml` or `manual`)**.

## Isolation Model

1. Place built plugin directories inside `SAMPATI_PLUGINS_DIR` (`./plugins` locally, `/app/plugins` in Docker).
2. Each plugin directory contains `manifest.yaml`, optional `controls/*.yaml` & `laws/*.md` (compliance plugins), and its built JS/binary entrypoint (e.g., `dist/plugin.js`).
3. `sampati-ce` validates every manifest and control file against the frozen v1 JSON schemas.
4. When invoking `health_check`, `collect`, or `evaluate_check`, `SubprocessPluginExecutor` spawns the plugin command in `plugin_dir` using `env_clear()` (only `PATH` and `NODE_PATH` retained), sends one JSON `ProtocolRequest` on `stdin`, enforces a 30-second timeout (`kill_on_drop`), and parses one JSON `ProtocolResponse` from `stdout`.
5. Decrypted secrets are passed only for the target `TenantScope` in ephemeral stdin JSON; plugins never have SQLite handles or filesystem access to other tenants.

## Persistent UI Installation & Community Marketplace

Plugins can be installed directly from the **Plugins** dashboard UI cleanly without touching Docker host mounts:

1. **Community Plugin Marketplace (`GET /v1/marketplace`, `POST /v1/marketplace/install`):** Discovers plugins registered in [`sampati-sdk/marketplace/`](https://github.com/VayuX-Systems/sampati-sdk/tree/main/marketplace).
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
