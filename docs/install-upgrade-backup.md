# Install, upgrade and backup

Status (issue #52): the one-command installer already exists
(`scripts/install.sh` / `scripts/install.ps1`, Docker or native, with
generated secrets and first-run admin creation via
`sampati-ce bootstrap`). This change adds single-binary release
artifacts with checksums. A timed clean-machine run (under 10 minutes)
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
