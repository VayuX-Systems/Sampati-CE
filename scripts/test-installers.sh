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
grep -q 'v0.1.3-beta' <<<"$help_out" || fail "help must show pinned default version"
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

grep -q 'Installing Sampati CE version: v0.1.3-beta' "$tmp/run.log" \
  || fail "dry run must print the exact pinned version"
grep -q '^SAMPATI_VERSION=v0.1.3-beta$' "$install_dir/.env" \
  || fail ".env must record the pinned version"
token_line="$(grep '^SAMPATI_BOOTSTRAP_TOKEN=' "$install_dir/.env" || true)"
[ "${#token_line}" -gt 40 ] || fail "bootstrap token must be generated non-empty"
digest_val="$(grep '^SAMPATI_API_KEY_DIGEST_SECRET=' "$install_dir/.env" | head -n 1 | cut -d= -f2- || true)"
jwt_val="$(grep '^SAMPATI_JWT_SECRET=' "$install_dir/.env" | head -n 1 | cut -d= -f2- || true)"
[ "${#digest_val}" -ge 32 ] || fail "SAMPATI_API_KEY_DIGEST_SECRET must be at least 32 characters"
[ "$digest_val" != "$jwt_val" ] || fail "SAMPATI_API_KEY_DIGEST_SECRET must differ from SAMPATI_JWT_SECRET"
case "$digest_val" in
  *replace-with-48-byte-random*) fail "digest secret must not use template placeholder" ;;
esac
if grep -Eq '(^| )pull( |$)|(^| )up( |$)' "$DOCKER_STUB_LOG"; then
  fail "dry run (--no-start) must not pull or start containers"
fi
printf 'ok: dry run prints pinned version, writes config, pulls nothing\n'

# 5. Both compose files require SAMPATI_API_KEY_DIGEST_SECRET and define frontend healthcheck.
for cf in docker-compose.yml compose.prod.yml; do
  # shellcheck disable=SC2016
  grep -q 'SAMPATI_API_KEY_DIGEST_SECRET: \${SAMPATI_API_KEY_DIGEST_SECRET:?' "$repo_root/$cf" \
    || fail "$cf must pass and require SAMPATI_API_KEY_DIGEST_SECRET"
  # shellcheck disable=SC2016
  grep -q 'SAMPATI_BOOTSTRAP_TOKEN: ${SAMPATI_BOOTSTRAP_TOKEN:-}' "$repo_root/$cf" \
    || fail "$cf must pass SAMPATI_BOOTSTRAP_TOKEN into the container"
  grep -q "fetch('http://127.0.0.1:3000/login')" "$repo_root/$cf" \
    || fail "$cf must define a frontend /login healthcheck"
done
printf 'ok: both compose files require SAMPATI_API_KEY_DIGEST_SECRET and frontend healthcheck\n'

# 6. Keeping an existing .env preserves existing digest secret, and fills it if missing.
existing_jwt="$(printf 'j%.0s' $(seq 1 40))"
existing_digest="$(printf 'd%.0s' $(seq 1 40))"

keep_dir="$tmp/keep"
mkdir -p "$keep_dir"
cat >"$keep_dir/.env" <<ENVEOF
SAMPATI_ENCRYPTION_KEYS=v1:existing-key
SAMPATI_JWT_SECRET=${existing_jwt}
SAMPATI_API_KEY_DIGEST_SECRET=${existing_digest}
ENVEOF
PATH="$stub_bin:$PATH" "$repo_root/scripts/install.sh" \
  --mode docker --source pull --yes --no-start --dir "$keep_dir" \
  >"$tmp/keep.log" 2>&1 || { cat "$tmp/keep.log" >&2; fail "keep existing env failed"; }
grep -q "^SAMPATI_API_KEY_DIGEST_SECRET=${existing_digest}\$" "$keep_dir/.env" \
  || fail "existing SAMPATI_API_KEY_DIGEST_SECRET must not be overwritten"

upgrade_dir="$tmp/upgrade"
mkdir -p "$upgrade_dir"
cat >"$upgrade_dir/.env" <<ENVEOF
SAMPATI_ENCRYPTION_KEYS=v1:existing-key
SAMPATI_JWT_SECRET=${existing_jwt}
ENVEOF
PATH="$stub_bin:$PATH" "$repo_root/scripts/install.sh" \
  --mode docker --source pull --yes --no-start --dir "$upgrade_dir" \
  >"$tmp/upgrade.log" 2>&1 || { cat "$tmp/upgrade.log" >&2; fail "upgrade env failed"; }
upgraded_digest="$(grep '^SAMPATI_API_KEY_DIGEST_SECRET=' "$upgrade_dir/.env" | head -n 1 | cut -d= -f2- || true)"
[ "${#upgraded_digest}" -ge 32 ] || fail "missing SAMPATI_API_KEY_DIGEST_SECRET must be generated on upgrade"
grep -q "^SAMPATI_JWT_SECRET=${existing_jwt}\$" "$upgrade_dir/.env" \
  || fail "existing SAMPATI_JWT_SECRET must stay untouched on upgrade"
printf 'ok: existing env preserves digest secret and fills it when missing\n'

# 7. Docker health check blocks success on unhealthy container and passes when healthy.
health_stub="$tmp/health-bin"
mkdir -p "$health_stub"
cat >"$health_stub/docker" <<'STUB'
#!/usr/bin/env bash
if [ "${1:-}" = "compose" ]; then
  if [ "${2:-}" = "version" ]; then
    printf 'Docker Compose version v2.0.0-stub\n'
    exit 0
  fi
  if printf '%s' "$*" | grep -q ' ps -q '; then
    printf 'deadbeef1234\n'
    exit 0
  fi
  if printf '%s' "$*" | grep -q ' logs '; then
    printf 'stub-container-log-line\n'
    exit 0
  fi
  exit 0
fi
if [ "${1:-}" = "inspect" ]; then
  printf 'running %s\n' "${STUB_HEALTH:-healthy}"
  exit 0
fi
exit 0
STUB
chmod +x "$health_stub/docker"

unhealthy_dir="$tmp/unhealthy"
if STUB_HEALTH=unhealthy PATH="$health_stub:$PATH" "$repo_root/scripts/install.sh" \
  --mode docker --source pull --yes --dir "$unhealthy_dir" >"$tmp/unhealthy.log" 2>&1; then
  fail "unhealthy container must fail installer"
fi
! grep -q 'Docker stack is running' "$tmp/unhealthy.log" \
  || fail "installer must not print success when unhealthy"
grep -q 'stub-container-log-line' "$tmp/unhealthy.log" \
  || fail "failed start must print container logs, not just claim failure"
grep -q 'has not succeeded' "$tmp/unhealthy.log" \
  || fail "failed start must be reported as failed"

healthy_dir="$tmp/healthy"
STUB_HEALTH=healthy PATH="$health_stub:$PATH" "$repo_root/scripts/install.sh" \
  --mode docker --source pull --yes --dir "$healthy_dir" >"$tmp/healthy.log" 2>&1 \
  || { cat "$tmp/healthy.log" >&2; fail "healthy container should succeed"; }
grep -q 'Docker stack is running' "$tmp/healthy.log" \
  || fail "installer should print success once healthy"
grep -q 'SAMPATI_BOOTSTRAP_TOKEN from' "$tmp/healthy.log" \
  || fail "success must say where the bootstrap token is"
grep -q '/login' "$tmp/healthy.log" \
  || fail "success must say where to sign in"
grep -qi 'explore the demo' "$tmp/healthy.log" \
  || fail "success must say where the demo is"
printf 'ok: docker health check blocks unhealthy and passes healthy\n'

# 8. Explicit override is honoured and printed.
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


# 9. Pins agree everywhere: bash installer, PowerShell installer, both
#    production images and .env.example name the same release.
pin_sh="$(grep -oE 'SAMPATI_VERSION:-v[0-9][^}]*' "$repo_root/scripts/install.sh" | head -n 1 | cut -d- -f2-)"
[ -n "$pin_sh" ] || fail "could not read pinned version from install.sh"
grep -q "\"$pin_sh\"" "$repo_root/scripts/install.ps1" \
  || fail "install.ps1 pin must match install.sh pin $pin_sh"
[ "$(grep -c "SAMPATI_VERSION:-$pin_sh" "$repo_root/compose.prod.yml")" -eq 2 ] \
  || fail "compose.prod.yml images must both pin $pin_sh"
grep -q "^SAMPATI_VERSION=$pin_sh$" "$repo_root/.env.example" \
  || fail ".env.example must record the pinned version $pin_sh"
printf 'ok: installer, compose and .env.example pins agree (%s)\n' "$pin_sh"

# 10. Every documented core/dashboard setting reaches both compose files.
for var in SAMPATI_ENV SAMPATI_LOG_LEVEL SAMPATI_DEMO_DIR SAMPATI_DEMO_MODE_ENABLED \
  SAMPATI_MARKETPLACE_ENABLED SAMPATI_MARKETPLACE_INDEX_URL SAMPATI_ENCRYPTION_KEYS \
  SAMPATI_JWT_SECRET SAMPATI_API_KEY_DIGEST_SECRET SAMPATI_JWT_EXPIRE_MINUTES \
  SAMPATI_BOOTSTRAP_TOKEN SAMPATI_AUTH_COOKIE_NAME SAMPATI_AUTH_COOKIE_SECURE \
  SAMPATI_CORS_ORIGINS SAMPATI_ENFORCE_CSRF_ORIGIN SAMPATI_LOGIN_RATE_LIMIT_MAX \
  SAMPATI_LOGIN_RATE_LIMIT_WINDOW_SECONDS SAMPATI_MAX_UPLOAD_BYTES \
  SAMPATI_DEFAULT_ORG_NAME SAMPATI_DEFAULT_ENTITY_NAME SAMPATI_DEFAULT_ENTITY_INDUSTRY \
  SAMPATI_TRUSTED_PROXIES SAMPATI_PROXY_SECRET SAMPATI_METRICS_TOKEN SAMPATI_WEBHOOK_ALLOW_PRIVATE \
  SAMPATI_WEBHOOK_ALLOW_LOCAL_HTTP SAMPATI_LOCAL_COLLECTOR_ROOT \
  SAMPATI_SCHEDULER_ENABLED SAMPATI_AI_PROVIDER SAMPATI_AI_MODEL SAMPATI_AI_BASE_URL \
  SAMPATI_AI_API_KEY SAMPATI_AI_TIMEOUT_SECONDS SAMPATI_ENABLE_HSTS \
  NEXT_PUBLIC_API_URL NEXT_PUBLIC_API_BASE_URL SAMPATI_API_PORT SAMPATI_WEB_LISTEN \
  SAMPATI_DOMAIN; do
  for cf in docker-compose.yml compose.prod.yml; do
  # shellcheck disable=SC2016
    grep -q "$var" "$repo_root/$cf" || fail "$cf must pass $var through"
  done
done
printf 'ok: documented settings pass through both compose files\n'

# 11. Re-running upgrades the recorded version, keeps secrets, and warns about
#     unknown and Docker-ignored settings instead of ignoring them silently.
rerun_dir="$tmp/rerun"
mkdir -p "$rerun_dir"
cat >"$rerun_dir/.env" <<ENVEOF
SAMPATI_VERSION=v0.1.1-beta
SAMPATI_ENCRYPTION_KEYS=v1:existing-key
SAMPATI_JWT_SECRET=${existing_jwt}
SAMPATI_API_KEY_DIGEST_SECRET=${existing_digest}
SAMPATI_JWT_SECRETS=typo
SAMPATI_HOST_PLUGINS_DIR=./plugins
SAMPATI_DATABASE_PATH=/home/user/sampati.db
SAMPATI_WEB_PORT=3001
SAMPATI_WEB_LISTEN=3000
ENVEOF
PATH="$stub_bin:$PATH" "$repo_root/scripts/install.sh" \
  --mode docker --source pull --yes --no-start --dir "$rerun_dir" \
  >"$tmp/rerun.log" 2>&1 || { cat "$tmp/rerun.log" >&2; fail "re-run upgrade failed"; }
grep -q "^SAMPATI_VERSION=$pin_sh$" "$rerun_dir/.env" \
  || fail "re-running must upgrade SAMPATI_VERSION to $pin_sh"
grep -q 'v0.1.1-beta ->' "$tmp/rerun.log" \
  || fail "re-running must announce the version change"
grep -q "^SAMPATI_JWT_SECRET=${existing_jwt}$" "$rerun_dir/.env" \
  || fail "upgrade must keep existing secrets"
grep -q 'Unknown setting SAMPATI_JWT_SECRETS' "$tmp/rerun.log" \
  || fail "unknown settings must warn by name"
grep -q 'SAMPATI_HOST_PLUGINS_DIR is not used' "$tmp/rerun.log" \
  || fail "dead settings must warn as ignored"
grep -q 'SAMPATI_DATABASE_PATH=/home/user/sampati.db is ignored in Docker mode' "$tmp/rerun.log" \
  || fail "Docker-fixed settings must warn when set to another value"
grep -q 'SAMPATI_WEB_PORT=3001 does not set the Docker host port' "$tmp/rerun.log" \
  || fail "SAMPATI_WEB_PORT mismatch must warn in Docker mode"
printf 'ok: re-run upgrades version, keeps secrets, warns on unknown/ignored settings\n'

# 12. Native install checks out the announced release tag (and moves an
#     existing installer-managed checkout to it on re-run), never branch head.
native_bin="$tmp/native-bin"
mkdir -p "$native_bin" "$tmp/native-home"
cat >"$native_bin/git" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$GIT_STUB_LOG"
if [ "${1:-}" = "clone" ]; then
  dest="${@: -1}"
  mkdir -p "$dest/.git" "$dest/backend/evals" "$dest/backend/plugins" \
    "$dest/frontend/.next/standalone" "$dest/frontend/.next/static"
  printf 'x\n' >"$dest/frontend/.next/standalone/server.js"
  exit 0
fi
if [ "${1:-}" = "-C" ]; then
  case "${3:-}" in
    status) exit 0 ;;
    describe) printf '%s\n' "${STUB_DESCRIBE:-v0.1.3-beta}"; exit 0 ;;
    *) exit 0 ;;
  esac
fi
exit 0
STUB
cat >"$native_bin/cargo" <<'STUB'
#!/usr/bin/env bash
mkdir -p target/release
printf '#!/bin/sh\n' >target/release/sampati-ce
chmod +x target/release/sampati-ce
STUB
cat >"$native_bin/npm" <<'STUB'
#!/usr/bin/env bash
if [ "${1:-}" = "run" ]; then
  mkdir -p .next/standalone .next/static
  printf 'x\n' > .next/standalone/server.js
fi
exit 0
STUB
cat >"$native_bin/node" <<'STUB'
#!/usr/bin/env bash
if [ "${1:-}" = "-v" ]; then printf 'v22.0.0\n'; fi
exit 0
STUB
cat >"$native_bin/cc" <<'STUB'
#!/usr/bin/env bash
exit 0
STUB
chmod +x "$native_bin/git" "$native_bin/cargo" "$native_bin/npm" "$native_bin/node" "$native_bin/cc"
export GIT_STUB_LOG="$tmp/git.log"
: >"$GIT_STUB_LOG"
# Run a copy outside any clone so local-checkout detection cannot mask the clone.
mkdir -p "$tmp/isolated"
cp "$repo_root/scripts/install.sh" "$tmp/isolated/install.sh"
native_dir="$tmp/native-install"
(cd "$tmp/isolated" && STUB_DESCRIBE="$pin_sh" HOME="$tmp/native-home" PATH="$native_bin:$PATH" \
  bash ./install.sh --mode native --yes --no-start --dir "$native_dir" \
  >"$tmp/native.log" 2>&1) || { cat "$tmp/native.log" >&2; fail "native dry install failed"; }
grep -q "clone --depth 1 --branch $pin_sh" "$GIT_STUB_LOG" \
  || fail "native install must clone the announced release tag $pin_sh"
grep -q "^SAMPATI_VERSION=$pin_sh$" "$native_dir/.env" \
  || fail "native .env must record $pin_sh"
grep -q 'SAMPATI_BOOTSTRAP_TOKEN from' "$tmp/native.log" \
  || fail "native success must say where the bootstrap token is"

# Re-run with an older recorded version: checkout is fetched/moved to the
# announced tag and .env is upgraded, secrets kept.
sed -i.bak "s/^SAMPATI_VERSION=.*/SAMPATI_VERSION=v0.1.1-beta/" "$native_dir/.env"
rm -f "$native_dir/.env.bak"
: >"$GIT_STUB_LOG"
(cd "$tmp/isolated" && STUB_DESCRIBE="$pin_sh" HOME="$tmp/native-home" PATH="$native_bin:$PATH" \
  bash ./install.sh --mode native --yes --no-start --dir "$native_dir" \
  >"$tmp/native-rerun.log" 2>&1) || { cat "$tmp/native-rerun.log" >&2; fail "native re-run failed"; }
grep -q "fetch --depth 1 origin $pin_sh" "$GIT_STUB_LOG" \
  || fail "native re-run must fetch the announced release tag"
grep -q 'checkout --detach FETCH_HEAD' "$GIT_STUB_LOG" \
  || fail "native re-run must move the checkout to the fetched release"
grep -q "^SAMPATI_VERSION=$pin_sh$" "$native_dir/.env" \
  || fail "native re-run must upgrade SAMPATI_VERSION"
printf 'ok: native install and re-run use the announced release tag\n'

# 13. Shell lint when shellcheck is available (CI always runs it).
if command -v shellcheck >/dev/null 2>&1; then
  shellcheck "$repo_root"/scripts/*.sh "$repo_root/backend/docker-entrypoint.sh" \
    || fail "shellcheck must be clean"
  printf 'ok: shellcheck clean\n'
else
  printf 'ok: shellcheck not installed here; CI runs it\n'
fi

printf 'All installer tests passed.\n'
