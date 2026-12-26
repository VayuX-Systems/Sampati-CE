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

## Local Workflow with Companion `sampati-sdk` Reference Plugins

```bash
cd ../sampati-sdk
npm ci && npm run build && npm run validate
cd ../sampati/backend
SAMPATI_PLUGINS_DIR=../../sampati-sdk/examples cargo run --bin sampati-ce -- serve
```
