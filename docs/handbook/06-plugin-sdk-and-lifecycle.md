# 06 — Plugin SDK & Subprocess Lifecycle

Sampati plugins live outside the core repository and are authored with the MIT-licensed [`VayuX-Systems/sampati-plugin-sdk`](https://github.com/VayuX-Systems/sampati-plugin-sdk) using either:

- **JavaScript / TypeScript (`@sampati/sdk` on Node 22+)**,
- **Rust (`sampati-sdk` compiled binary)**, or
- **Declarative YAML (`controls/*.yaml` with `engine: yaml` or `manual`)**.

## Isolation Model

1. Place built plugin directories inside `SAMPATI_PLUGINS_DIR` (`./plugins` locally, `/app/plugins` in Docker).
2. Each plugin directory contains `manifest.yaml`, optional `controls/*.yaml` & `laws/*.md` (compliance plugins), and its built JS/binary entrypoint (e.g., `dist/plugin.js`).
3. `sampati-ce` validates every manifest and control file against the frozen v1 JSON schemas.
4. When invoking `health_check`, `collect`, or `evaluate_check`, `SubprocessPluginExecutor` spawns the plugin command in `plugin_dir` using `env_clear()` (only `PATH` and `NODE_PATH` retained, plus proxy/scratch variables), sends one JSON `ProtocolRequest` on `stdin`, enforces a 30-second timeout with process-group cleanup, and parses one JSON `ProtocolResponse` from `stdout`.
5. Decrypted secrets are passed only for the target `TenantScope` in ephemeral stdin JSON. On Linux (Landlock ABI 4+, kernel 6.7+) the plugin is OS-confined: it can read only its own directory and system runtime files, write only to a private scratch directory, and reach the network only through an egress proxy to its manifest-declared `allowed_hosts` on port 443, under CPU/memory/output limits; without Landlock network rules execution is refused. Declared permissions must be read-only. On macOS/Windows native installs there is no OS sandbox yet. Full boundary and `allowed_hosts` migration note: [`../plugin-isolation.md`](../plugin-isolation.md).

## 55+ verified plugins

**55+ verified plugins** — the official plugins maintained in the [Sampati-Plugins](https://github.com/Sampati-Plugins) organisation. Plugins published outside that organisation are unverified until maintainer review. "Verified" means official and maintained by VayuX Systems; it does not mean every plugin has been tested against a live vendor account. Install them from the marketplace where listed, or as a package from the Plugins page; each plugin repository documents its own setup and least-privilege credentials.

## Persistent UI Installation & Community Marketplace

Plugins can be installed directly from the **Plugins** dashboard UI cleanly without touching Docker host mounts:

1. **Community Plugin Marketplace (`GET /v1/marketplace`, `POST /v1/marketplace/install`):** Discovers plugins registered in [`sampati-plugin-sdk/marketplace/`](https://github.com/VayuX-Systems/sampati-plugin-sdk/tree/main/marketplace).
   - Every release (whether maintainer-verified or pending community submission) pins an exact SemVer `version`, immutable 40-char Git `commit_sha`, `artifact_sha256`, and `manifest_sha256`.
   - The registry itself is authenticated with a detached Ed25519 signature (`registry.json.sig`) verified before any entry is trusted; each archive must be served from the claimed source repository at the claimed version/commit, and the install pins the exact version, commit and SHA-256 the admin approved. See [Marketplace trust model](../marketplace-trust.md).
   - **Verified plugins** from a signature-verified registry install cleanly after checksum verification; **unverified (`pending`) plugins**, and any install from a registry whose signature could not be verified, display prominent security warnings with upstream commit links and require explicit admin confirmation (`allow_unverified: true` / `allow_unsigned_registry: true`); **revoked releases** are blocked and trigger alerts on existing installations.
2. **Private Package Upload (`POST /v1/plugins/install`):** Accepts `.tar.gz`, `.tgz`, or `.zip` platform/compliance plugin archives with path-traversal, symlink, and unpacked size guards.
3. **Declarative YAML Compliance Pack (`POST /v1/plugins/install-yaml`):** Installs pure-YAML/manual compliance frameworks directly from `manifest.yaml` and `controls.yaml`.

## Lifecycle Safety (issue #147)

- **Atomic install/update:** a new version is staged, verified (manifest
  schema, SDK/schema compatibility, checksums) and swapped in by rename.
  If activation, database persistence or control reconciliation fails,
  the previous working version and its database row are restored — a
  plugin is never left half-installed.
- **Disabled stays disabled:** updating a disabled plugin keeps it
  disabled until an admin explicitly re-enables it.
- **No silent downgrades:** installing an older version than the one
  installed is refused. Uninstall first if an older version is really
  needed.
- **Change acknowledgement:** when an update adds permissions or
  network hosts (`allowed_hosts`), changes configuration fields or
  changes declared evidence types, the API
  returns `UPDATE_CHANGES_REQUIRE_ACK` with a summary; the dashboard
  shows it and retries with `acknowledge_changes: true` only after the
  admin confirms.
- **Integrity re-verification:** the manifest hash and a whole-tree hash
  of the plugin directory are recorded at install and re-checked on
  sync and before health checks/collection. Files changed since install
  disable the plugin until it is reinstalled. Bundled filesystem packs
  whose version changes with a Sampati upgrade are re-baselined.
  Plugins must not write into their own directory (interpreter caches
  such as `__pycache__` are excluded from the hash).
- **Connected means tested:** creating a connection, editing its
  configuration or rotating a secret runs the plugin health check with
  the new credentials first; a failed test saves nothing. Configuration
  and secrets are strictly validated against the manifest (unknown
  fields, secret fields in plain config, wrong types, missing required
  values are rejected).
- **Evidence validation:** connector evidence is stored only for
  evidence types declared in `provides_evidence_types`, with sane
  timestamps (not future-dated, not years old) and size limits
  (5,000 records / 256 KB per record / 16 MB per batch). Invalid records
  are dropped and reported; connector errors are secret-redacted before
  storage. Plugin subprocess output is capped at 16 MB.
- **Disable/uninstall warnings:** the dashboard lists paused
  connections and controls before disabling, and deleted connections,
  secrets and controls before uninstalling. Historical evidence is
  always preserved.

All installed plugins persist inside `SAMPATI_PLUGINS_DIR` (`sampati_plugins` volume in Docker) and SQLite `installed_plugins` across restarts until disabled (`PATCH /v1/plugins/catalog/{plugin_id}`) or permanently removed (`DELETE /v1/plugins/catalog/{plugin_id}`).

### Pack validation, duplicates and local edits

Every install path validates the staged pack fully before anything on disk or in the database changes: manifest and control schemas, at least one control, one framework and framework version per pack (every control must match the manifest), unique control identifiers, declared common-control mappings pointing at controls the pack actually contains, and a well-formed `applicability.yaml` when one is shipped. A malformed pack is rejected with the specific problem and leaves no directory or record behind.

Installing a second pack for a framework and version that is already installed, or one that re-declares a control identifier another pack provides, is rejected naming the pack it collides with; controls are never silently overwritten. Uninstall the existing pack first to replace it.

Each install records provenance (source, version, manifest and whole-tree SHA-256, plus marketplace attestation when present). An update refreshes source, version and hashes, preserves the enabled/disabled state and the original installer and install time, and reports warnings such as a version change. If the pack files on disk no longer match the recorded tree hash, the catalog shows a local-edits/tampering warning and an update is refused until the admin explicitly confirms with `confirm_overwrite_local_edits: true` (the install dialog checkbox, a multipart field for archive upload, or the marketplace update button after the warning), so local edits are never destroyed without warning. The same integrity check runs for packs found on disk, including the bundled packs: a same-version change warns, while a filesystem pack whose version changed (for example from a newer image) refreshes its provenance.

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

Badges shown on `/plugins` are computed strictly from the marketplace registry (`frontend/src/lib/marketplace-badges.ts`), never from self-claimed text in `author.name` or `description`. If the registry does not attest a property (such as independent publisher identity), no badge is rendered for it. Registry signature status is shown as a banner above the listings, not as a per-plugin badge, because it authenticates the whole registry.

| Badge | Criteria in registry metadata |
|---|---|
| **Reviewed** | Active release matches `latest_verified_version` and has `verification.status: "verified"` with non-empty `reviewed_by` and a valid `reviewed_at` timestamp |
| **Unreviewed** | Missing complete maintainer review metadata or valid timestamp |
| **Revoked** | `verification.status: "revoked"` (install blocked) |
| **Commit pinned** | `commit_sha` is a 40-character lowercase Git commit SHA |
| **SHA-256 pinned** | Both `artifact_sha256` and `manifest_sha256` are 64-character lowercase hex digests |
| **Updated YYYY-MM-DD** | Valid `published_at` timestamp on the release entry |

Publisher verification badges are intentionally omitted until registry metadata attests them; the install dialog warns before installing an unreviewed release or anything from a registry whose Ed25519 signature could not be verified.
