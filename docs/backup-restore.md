# Instance backup, restore and data export

Status: backup manifest/integrity verification and open-format export
logic landed (`core::backup`, issue #60). Scheduling, taking the live
SQLite snapshot from a running instance and a one-command restore are
the remaining wiring. Until then, back up the data directory with your
normal tooling and use the manifest format to verify copies.

## What a backup contains

- Database snapshot, evidence blobs and instance config, listed in a
  manifest with a SHA-256 and size per file, plus a hash of the
  manifest itself.
- Verification runs before any restore: a corrupt, missing or extra
  file, or an edited manifest, fails loudly instead of restoring a
  partial instance silently.

## Disaster-recovery steps

1. Stop the instance (or restore into a fresh, empty instance).
2. Copy the backup files and manifest to the target machine.
3. Verify the backup against its manifest. Do not proceed on failure —
   fall back to the previous backup.
4. Place database, evidence and config in the data directory, restore
   the same encryption keys (`SAMPATI_ENCRYPTION_KEYS`) the backup was
   taken with, and start the instance.
5. Sign in, check posture/evidence counts, and take a fresh backup.

## Schedule recommendations

- Daily backup, keep at least 7 daily and 4 weekly copies, with one
  copy off the instance machine.
- Test a restore at least quarterly; an untested backup is a hope,
  not a backup. The round-trip and corruption cases are covered by
  `backup_restore_tests.rs`.

## Data export

Full export is open formats only: JSON for structured data
(`InstanceExport`), CSV per table, plus the evidence files themselves.
Self-hosted users can leave with their data at any time.
