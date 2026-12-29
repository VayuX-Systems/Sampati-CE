#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Installer dry-run tests: no network, no Docker daemon, no image pulls.
# External commands the installer shells out to are stubbed on PATH.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }

# 1. Syntax check every shell script in the repository.
for script in "$repo_root"/scripts/*.sh "$repo_root"/backend/docker-entrypoint.sh; do
  bash -n "$script" || fail "bash -n $script"
done
printf 'ok: bash -n clean\n'

# 2. Help documents the pinned default version, not a floating latest.
help_out="$("$repo_root/scripts/install.sh" --help)"
printf '%s' "$help_out" | grep -q 'v0.1.2-beta' || fail "help must show pinned default version"
printf 'ok: help shows pinned default\n'

# 3. Empty version is refused.
if "$repo_root/scripts/install.sh" --mode docker --version '' --yes --no-start --dir "$tmp/empty" >"$tmp/empty.log" 2>&1; then
  fail "empty --version must be refused"
fi
grep -q 'Empty --version' "$tmp/empty.log" || fail "empty-version refusal message missing"
printf 'ok: empty version refused\n'

# 4. Non-interactive dry run with stubbed docker: prints the exact pinned
#    version, writes config with a non-empty bootstrap token, pulls nothing.
stub_bin="$tmp/bin"
mkdir -p "$stub_bin"
cat >"$stub_bin/docker" <<'STUB'
#!/usr/bin/env bash
# Stub: pretend Compose v2 exists; record any pull/up attempt.
printf '%s\n' "$*" >>"$DOCKER_STUB_LOG"
if [ "${1:-}" = "compose" ] && [ "${2:-}" = "version" ]; then
  printf 'Docker Compose version v2.0.0-stub\n'
  exit 0
fi
exit 0
STUB
chmod +x "$stub_bin/docker"
export DOCKER_STUB_LOG="$tmp/docker.log"
: >"$DOCKER_STUB_LOG"

install_dir="$tmp/install"
PATH="$stub_bin:$PATH" "$repo_root/scripts/install.sh" \
  --mode docker --source pull --yes --no-start --dir "$install_dir" \
  >"$tmp/run.log" 2>&1 || { cat "$tmp/run.log" >&2; fail "dry run failed"; }

grep -q 'Installing Sampati CE version: v0.1.2-beta' "$tmp/run.log" \
  || fail "dry run must print the exact pinned version"
grep -q '^SAMPATI_VERSION=v0.1.2-beta$' "$install_dir/.env" \
  || fail ".env must record the pinned version"
token_line="$(grep '^SAMPATI_BOOTSTRAP_TOKEN=' "$install_dir/.env" || true)"
[ "${#token_line}" -gt 40 ] || fail "bootstrap token must be generated non-empty"
if grep -Eq '(^| )pull( |$)|(^| )up( |$)' "$DOCKER_STUB_LOG"; then
  fail "dry run (--no-start) must not pull or start containers"
fi
printf 'ok: dry run prints pinned version, writes config, pulls nothing\n'

# 5. Explicit override is honoured and printed.
override_dir="$tmp/override"
PATH="$stub_bin:$PATH" "$repo_root/scripts/install.sh" \
  --mode docker --source pull --yes --no-start --dir "$override_dir" \
  --version v0.1.1-beta >"$tmp/override.log" 2>&1 \
  || { cat "$tmp/override.log" >&2; fail "override dry run failed"; }
grep -q 'Installing Sampati CE version: v0.1.1-beta' "$tmp/override.log" \
  || fail "explicit --version override must be printed"
grep -q '^SAMPATI_VERSION=v0.1.1-beta$' "$override_dir/.env" \
  || fail ".env must record the override version"
printf 'ok: explicit version override honoured\n'

printf 'All installer tests passed.\n'
