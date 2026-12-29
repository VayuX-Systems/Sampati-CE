# Install, upgrade and backup

Status (issue #52): the one-command installer already exists
(`scripts/install.sh` / `scripts/install.ps1`, Docker or native, with
generated secrets and first-run admin creation via
`sampati-ce bootstrap`). This change adds the single-binary release
workflow (below) with checksums. A timed clean-machine run (under 10 minutes)
still needs to be recorded before that claim is made anywhere.

## One-command install

```bash
curl -fsSL https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/main/scripts/install.sh | bash
```

Safe defaults: secrets are generated locally, the API binds to
localhost by default, and data stays on your infrastructure.

## Single-binary artifacts

Each release tag builds `sampati-ce` for Linux x86_64, macOS arm64 and
Windows x86_64 (`.github/workflows/release-binaries.yml`), published
with a `.sha256` checksum file per artifact.

Verify before running:

```bash
sha256sum -c sampati-ce-linux-x86_64.sha256   # Linux
shasum -a 256 -c sampati-ce-macos-arm64.sha256 # macOS
```

Honest limits: the binary is the backend/CLI only — the Next.js
dashboard is installed separately (Docker or the installer script) —
and binaries are **not code-signed yet**, so the checksum (downloaded
from the same release) is the integrity check available today.

## Upgrade

1. Back up first (below).
2. Docker: pull the new image tag and `docker compose up -d`.
   Native/binary: replace the binary, keep the same data directory and
   environment, restart.
3. Check `/healthz`, sign in, and confirm posture/evidence counts.

## Backup

Back up the data directory (database, evidence blobs, config) and keep
the encryption keys (`SAMPATI_ENCRYPTION_KEYS`) separately — a backup
without its keys cannot be restored. See
[backup-restore.md](backup-restore.md) for the manifest format,
integrity verification and schedule recommendations.

## Release workflow file (maintainer: add this file)

The automation that prepared this change does not have permission to
create files under `.github/workflows/` (GitHub returns 403 for the
app), so the workflow is included here ready to add as
`.github/workflows/release-binaries.yml`:

```yaml
name: Release Binaries

# Builds single-binary sampati-ce artifacts for Linux, macOS and Windows
# with SHA-256 checksums, and attaches them to the GitHub release on tags.
# The binary is the backend/CLI only; the Next.js dashboard is installed
# separately (Docker or scripts/install.sh). Binaries are not code-signed
# yet — verify the checksum before running.

on:
  push:
    tags:
      - "v*"
  workflow_dispatch:

permissions:
  contents: write

jobs:
  build:
    name: Build (${{ matrix.target }})
    runs-on: ${{ matrix.os }}
    strategy:
      fail-fast: false
      matrix:
        include:
          - os: ubuntu-latest
            target: x86_64-unknown-linux-gnu
            artifact: sampati-ce-linux-x86_64
            binary: sampati-ce
          - os: macos-latest
            target: aarch64-apple-darwin
            artifact: sampati-ce-macos-arm64
            binary: sampati-ce
          - os: windows-latest
            target: x86_64-pc-windows-msvc
            artifact: sampati-ce-windows-x86_64
            binary: sampati-ce.exe
    steps:
      - name: Checkout
        uses: actions/checkout@v4

      - name: Install Rust toolchain
        uses: dtolnay/rust-toolchain@stable
        with:
          targets: ${{ matrix.target }}

      - name: Cache Cargo build
        uses: Swatinem/rust-cache@v2
        with:
          workspaces: backend

      - name: Build release binary
        working-directory: backend
        run: cargo build --release --locked -p sampati-ce --target ${{ matrix.target }}

      - name: Package artifact with checksum
        shell: bash
        run: |
          set -euo pipefail
          mkdir -p dist
          cp "backend/target/${{ matrix.target }}/release/${{ matrix.binary }}" \
            "dist/${{ matrix.binary }}"
          cd dist
          if command -v sha256sum >/dev/null 2>&1; then
            sha256sum "${{ matrix.binary }}" > "${{ matrix.artifact }}.sha256"
          else
            shasum -a 256 "${{ matrix.binary }}" > "${{ matrix.artifact }}.sha256"
          fi
          cat "${{ matrix.artifact }}.sha256"

      - name: Upload workflow artifact
        uses: actions/upload-artifact@v4
        with:
          name: ${{ matrix.artifact }}
          path: dist/
          if-no-files-found: error

      - name: Attach to GitHub release (tags only)
        if: startsWith(github.ref, 'refs/tags/')
        shell: bash
        env:
          GH_TOKEN: ${{ github.token }}
        run: |
          set -euo pipefail
          cd dist
          mv "${{ matrix.binary }}" "${{ matrix.artifact }}${{ matrix.binary == 'sampati-ce.exe' && '.exe' || '' }}"
          gh release upload "${{ github.ref_name }}" \
            "${{ matrix.artifact }}"* --clobber || \
          gh release create "${{ github.ref_name }}" \
            "${{ matrix.artifact }}"* \
            --title "${{ github.ref_name }}" \
            --notes "Single-binary sampati-ce artifacts with SHA-256 checksums. Backend/CLI only; see docs/install-upgrade-backup.md."
```
