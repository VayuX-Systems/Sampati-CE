#!/usr/bin/env bash
# Install (or update) the Sampati nightly compliance cycle in the user's crontab.
#
# What it does:
#   - adds a `0 0 * * *` (midnight, local time) entry that runs
#     `python -m dashboard.cycle` from the repo root, logging to ~/sampati-cycle.log
#   - is idempotent: re-running it replaces any previous sampati entry instead
#     of stacking duplicates
#
# Usage:
#   bash cron/install.sh
#
# Reverse:
#   bash cron/uninstall.sh   (or just run crontab -e and delete the marked line)

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PYTHON="${PYTHON:-$(command -v python3)}"
LOG="$HOME/sampati-cycle.log"
MARK="# sampati-nightly-cycle"

# Resolve the actual repo path as seen from *your* machine (not a mount point).
CYCLE_CMD="cd \"$REPO_ROOT\" && $PYTHON -m dashboard.cycle >> \"$LOG\" 2>&1 $MARK"

echo "Installing nightly cycle:"
echo "  command : $CYCLE_CMD"
echo

# Grab the current crontab (or empty), drop any old sampati entries, add ours.
CURRENT="$(crontab -l 2>/dev/null || true)"
CLEANED="$(printf '%s\n' "$CURRENT" | grep -vF "$MARK" || true)"

{
  [ -n "$CLEANED" ] && printf '%s\n' "$CLEANED"
  echo "0 0 * * *  $CYCLE_CMD"
} | crontab -

echo "Done. Verify with:"
echo "  crontab -l | grep $MARK"
echo
echo "The job now runs at 00:00 local time every night and writes to $LOG."
echo "It collects every enabled platform plugin live, then runs the evaluation."
