#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Sampati Community Edition — Interactive One-Command Installer (Docker + Direct Native)

set -euo pipefail

REPO_URL="${SAMPATI_REPO_URL:-https://github.com/VayuX-Systems/Sampati-CE.git}"
GIT_BRANCH="${SAMPATI_GIT_BRANCH:-main}"
RAW_BASE_URL="${SAMPATI_RAW_BASE_URL:-https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/${GIT_BRANCH}}"
DEFAULT_MKT_URL="https://raw.githubusercontent.com/VayuX-Systems/sampati-plugin-sdk/main/marketplace/registry.json"

MODE=""
DOCKER_SOURCE=""
INSTALL_DIR=""
# Pinned released version by default: self-hosted installs must not float
# silently on "latest". Override with --version <tag> / SAMPATI_VERSION
# (including an explicit "latest" if you really want the moving tag).
VERSION="${SAMPATI_VERSION:-v0.1.2-beta}"
NON_INTERACTIVE="false"
SKIP_START="false"

usage() {
  cat <<'EOF'
Sampati Community Edition Installer

Usage:
  ./scripts/install.sh [options]

Options:
  --mode <docker|native>     Installation method (interactive prompt if omitted)
  --source <pull|build>      Docker image source: pull GHCR or build locally
  --dir <path>               Installation directory
  --version <tag>            Docker image tag (default: v0.1.2-beta, pinned;
                             pass "latest" explicitly for the moving tag)
  --branch <name>            Git branch to clone/fetch raw files from (default: main)
  --no-start                 Generate config and build/pull without starting services
  --yes, -y                  Accept defaults non-interactively (auto-generates secrets)
  --help, -h                 Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --mode)
      MODE="${2:-}"
      shift 2
      ;;
    --source)
      DOCKER_SOURCE="${2:-}"
      shift 2
      ;;
    --dir)
      INSTALL_DIR="${2:-}"
      shift 2
      ;;
    --version)
      VERSION="${2:-}"
      shift 2
      ;;
    --branch)
      GIT_BRANCH="${2:-}"
      RAW_BASE_URL="${SAMPATI_RAW_BASE_URL:-https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/${GIT_BRANCH}}"
      shift 2
      ;;
    --no-start)
      SKIP_START="true"
      shift
      ;;
    --yes|-y)
      NON_INTERACTIVE="true"
      shift
      ;;
    --help|-h)
      usage
      exit 0
      ;;
    *)
      printf "Unknown option: %s\n" "$1" >&2
      usage
      exit 1
      ;;
  esac
done

info()  { printf "\033[1;34m[sampati]\033[0m %s\n" "$*"; }
ok()    { printf "\033[1;32m[  ok   ]\033[0m %s\n" "$*"; }
warn()  { printf "\033[1;33m[ warn  ]\033[0m %s\n" "$*"; }
fail()  { printf "\033[1;31m[ error ]\033[0m %s\n" "$*" >&2; exit 1; }

has_tty() {
  [ "$NON_INTERACTIVE" = "false" ] && [ -r /dev/tty ] && [ -w /dev/tty ]
}

prompt_val() {
  local label="$1"
  local default_val="$2"
  local reply=""
  if has_tty; then
    if [ -n "$default_val" ]; then
      printf "%s [%s]: " "$label" "$default_val" >/dev/tty
    else
      printf "%s: " "$label" >/dev/tty
    fi
    IFS= read -r reply </dev/tty || reply=""
  fi
  if [ -z "$reply" ]; then
    printf "%s" "$default_val"
  else
    printf "%s" "$reply"
  fi
}

prompt_secret() {
  local label="$1"
  local reply=""
  if has_tty; then
    printf "%s: " "$label" >/dev/tty
    IFS= read -rs reply </dev/tty || reply=""
    printf "\n" >/dev/tty
  fi
  printf "%s" "$reply"
}

prompt_yn() {
  local label="$1"
  local default_ans="$2" # y or n
  local hint="[Y/n]"
  if [ "$default_ans" = "n" ]; then
    hint="[y/N]"
  fi
  local reply=""
  if has_tty; then
    printf "%s %s: " "$label" "$hint" >/dev/tty
    IFS= read -r reply </dev/tty || reply=""
  fi
  reply="$(printf "%s" "$reply" | tr '[:upper:]' '[:lower:]')"
  if [ -z "$reply" ]; then
    reply="$default_ans"
  fi
  case "$reply" in
    y|yes) return 0 ;;
    *) return 1 ;;
  esac
}

gen_base64_secret() {
  local num_bytes="$1"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -base64 "$num_bytes" | tr -d '\r\n'
  elif command -v python3 >/dev/null 2>&1; then
    python3 -c "import os,base64; print(base64.b64encode(os.urandom(${num_bytes})).decode())"
  else
    head -c "$num_bytes" /dev/urandom | base64 | tr -d '\r\n'
  fi
}

detect_local_repo() {
  local candidate=""
  if [ -f "./backend/Cargo.toml" ] && [ -f "./frontend/package.json" ]; then
    pwd
    return 0
  fi
  if [ -n "${BASH_SOURCE[0]:-}" ]; then
    candidate="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." 2>/dev/null && pwd || true)"
  fi
  if [ -n "$candidate" ] && [ -f "$candidate/backend/Cargo.toml" ] && [ -f "$candidate/frontend/package.json" ]; then
    printf "%s" "$candidate"
    return 0
  fi
  return 1
}

read_env_val() {
  local file="$1"
  local key="$2"
  local default_val="${3:-}"
  if [ -f "$file" ]; then
    local line
    line="$(grep -E "^${key}=" "$file" | head -n 1 || true)"
    if [ -n "$line" ]; then
      local val="${line#*=}"
      val="${val%\"}"
      val="${val#\"}"
      printf "%s" "$val"
      return 0
    fi
  fi
  printf "%s" "$default_val"
}

# Replace the value of KEY in an env file, or add the line if it is not there.
# Every other line, secrets included, is left exactly as it was.
set_env_val() {
  local file="$1"
  local key="$2"
  local val="$3"
  local tmp
  tmp="$(mktemp "${file}.XXXXXX")"
  awk -v key="$key" -v val="$val" '
    BEGIN { prefix = key "="; done = 0 }
    index($0, prefix) == 1 && !done { print prefix val; done = 1; next }
    { print }
    END { if (!done) print prefix val }
  ' "$file" >"$tmp"
  # Write back through the original file so its permissions and owner stay as they are.
  cat "$tmp" >"$file"
  rm -f "$tmp"
}

require_valid_port() {
  local label="$1"
  local port="$2"
  case "$port" in
    ''|*[!0-9]*) fail "${label} must be a number between 1 and 65535 (got '${port}')." ;;
  esac
  if [ "${#port}" -gt 5 ] || [ "$((10#$port))" -lt 1 ] || [ "$((10#$port))" -gt 65535 ]; then
    fail "${label} must be a number between 1 and 65535 (got '${port}')."
  fi
}

# A kept .env still has to follow SAMPATI_API_PORT when it is given on the command line,
# otherwise re-running after a "port is already allocated" failure keeps the port that failed.
apply_api_port_override() {
  local env_file="$1"
  local wanted="${SAMPATI_API_PORT:-}"
  [ -n "$wanted" ] || return 0
  local current
  current="$(read_env_val "$env_file" "SAMPATI_API_PORT" "8000")"
  if [ "$current" = "$wanted" ] && grep -qE "^SAMPATI_API_PORT=" "$env_file"; then
    return 0
  fi
  set_env_val "$env_file" "SAMPATI_API_PORT" "$wanted"
  # A native install binds the engine on this port, so the two settings derived from it move too.
  if [ "$(read_env_val "$env_file" "SAMPATI_BIND_ADDR")" = "127.0.0.1:${current}" ]; then
    set_env_val "$env_file" "SAMPATI_BIND_ADDR" "127.0.0.1:${wanted}"
  fi
  if [ "$(read_env_val "$env_file" "SAMPATI_INTERNAL_API_URL")" = "http://127.0.0.1:${current}" ]; then
    set_env_val "$env_file" "SAMPATI_INTERNAL_API_URL" "http://127.0.0.1:${wanted}"
  fi
  ok "Updated SAMPATI_API_PORT in existing .env: ${current} -> ${wanted} (secrets untouched)"
}

write_env_file() {
  local env_file="$1"
  local keep_existing="false"

  if [ -n "${SAMPATI_API_PORT:-}" ]; then
    require_valid_port "SAMPATI_API_PORT" "$SAMPATI_API_PORT"
  fi

  if [ -f "$env_file" ]; then
    if prompt_yn "Existing configuration found at $env_file. Keep existing secrets and settings?" "y"; then
      keep_existing="true"
    fi
  fi

  if [ "$keep_existing" = "true" ]; then
    ok "Preserving existing .env configuration (secrets untouched)"
    apply_api_port_override "$env_file"
    return 0
  fi

  echo ""
  info "Configuring environment (.env) — press Enter to accept [defaults]"

  local env_mode
  env_mode="$(prompt_val "Runtime environment (production/staging/development)" "${SAMPATI_ENV:-production}")"
  env_mode="$(printf "%s" "$env_mode" | tr '[:upper:]' '[:lower:]')"

  local default_url="http://localhost:3000"
  if [ -n "${SAMPATI_DOMAIN:-}" ]; then
    default_url="https://${SAMPATI_DOMAIN}"
  fi
  local access_url
  access_url="$(prompt_val "Dashboard access URL (e.g. http://localhost:3000 or https://compliance.company.in)" "$default_url")"
  access_url="${access_url%/}"

  local scheme="http"
  local host_port="${access_url#http://}"
  if [ "${access_url#https://}" != "$access_url" ]; then
    scheme="https"
    host_port="${access_url#https://}"
  fi
  host_port="${host_port%%/*}"
  local domain="${host_port%%:*}"
  local web_port="3000"
  if [ "${host_port#*:}" != "$host_port" ]; then
    web_port="${host_port#*:}"
  elif [ "$scheme" = "https" ]; then
    web_port="443"
  fi

  local cookie_secure="false"
  if [ "$scheme" = "https" ]; then
    cookie_secure="true"
  fi

  local use_caddy="false"
  local web_listen="${web_port}"
  if [ "$MODE" = "docker" ] && [ "$scheme" = "https" ]; then
    if prompt_yn "Enable automatic Let's Encrypt HTTPS reverse proxy (Caddy on ports 80/443) for ${domain}?" "y"; then
      use_caddy="true"
      web_port="3000"
      web_listen="127.0.0.1:3000"
    fi
  fi

  local cors_origins
  cors_origins="$(prompt_val "Allowed CORS / CSRF Origin(s) (comma-separated)" "$access_url")"

  # Honour SAMPATI_API_PORT from the environment so a host that already uses
  # port 8000 can still install non-interactively (e.g. SAMPATI_API_PORT=8001).
  local api_port="${SAMPATI_API_PORT:-8000}"
  if [ "$MODE" = "native" ]; then
    api_port="$(prompt_val "Internal Rust API bind port (localhost only)" "$api_port")"
    require_valid_port "API port" "$api_port"
  fi

  local enc_keys=""
  local jwt_secret=""
  local bootstrap_token=""
  if prompt_yn "Auto-generate strong AES-256-GCM encryption key, JWT signing secret, and bootstrap token?" "y"; then
    enc_keys="v1:$(gen_base64_secret 32)"
    jwt_secret="$(gen_base64_secret 48)"
    bootstrap_token="$(gen_base64_secret 24)"
    ok "Generated fresh AES-256-GCM key, 48-byte JWT signing secret, and first-run bootstrap token"
  else
    while [ -z "$enc_keys" ]; do
      enc_keys="$(prompt_secret "Enter SAMPATI_ENCRYPTION_KEYS (format: v1:<32-byte-secret>)")"
    done
    while [ "${#jwt_secret}" -lt 32 ]; do
      jwt_secret="$(prompt_secret "Enter SAMPATI_JWT_SECRET (minimum 32 characters)")"
      if [ "${#jwt_secret}" -lt 32 ]; then
        warn "JWT secret must be at least 32 characters."
      fi
    done
    while [ "${#bootstrap_token}" -lt 16 ]; do
      bootstrap_token="$(prompt_secret "Enter SAMPATI_BOOTSTRAP_TOKEN (minimum 16 characters)")"
      if [ "${#bootstrap_token}" -lt 16 ]; then
        warn "Bootstrap token must be at least 16 characters."
      fi
    done
  fi

  local mkt_enabled="true"
  local mkt_url="$DEFAULT_MKT_URL"
  if prompt_yn "Enable Community Plugin Marketplace discovery in Dashboard?" "y"; then
    mkt_enabled="true"
    mkt_url="$(prompt_val "Marketplace registry URL" "$DEFAULT_MKT_URL")"
  else
    mkt_enabled="false"
  fi

  local sched_enabled="true"
  if ! prompt_yn "Enable automated 6-hourly background collection scheduler?" "y"; then
    sched_enabled="false"
  fi

  local ai_provider="none"
  local ai_model=""
  local ai_base_url=""
  local ai_api_key=""
  if has_tty; then
    printf "\nAssistive AI provider (redacts Indian PII deterministically before outbound calls):\n" >/dev/tty
    printf "  1) none      (100%% offline deterministic retrieval — default)\n" >/dev/tty
    printf "  2) ollama    (Local Ollama server — zero external data egress)\n" >/dev/tty
    printf "  3) openai    (Bring Your Own Key)\n" >/dev/tty
    printf "  4) anthropic (Bring Your Own Key)\n" >/dev/tty
  fi
  local ai_choice
  ai_choice="$(prompt_val "Select AI provider [1-4]" "1")"
  case "$ai_choice" in
    2|ollama)
      ai_provider="ollama"
      ai_base_url="$(prompt_val "Ollama base URL" "http://127.0.0.1:11434")"
      ai_model="$(prompt_val "Ollama model name" "llama3.1")"
      ;;
    3|openai)
      ai_provider="openai"
      ai_model="$(prompt_val "OpenAI model" "gpt-4o-mini")"
      ai_api_key="$(prompt_secret "OpenAI API key (optional — can also be set later in UI)")"
      ;;
    4|anthropic)
      ai_provider="anthropic"
      ai_model="$(prompt_val "Anthropic model" "claude-3-5-sonnet-latest")"
      ai_api_key="$(prompt_secret "Anthropic API key (optional — can also be set later in UI)")"
      ;;
    *)
      ai_provider="none"
      ;;
  esac

  local db_path="./data/sampati.db"
  local storage_dir="./data/evidence_blobs"
  local plugins_dir="./plugins"
  local internal_api_url="http://127.0.0.1:${api_port}"
  local bind_addr="127.0.0.1:${api_port}"

  if [ "$MODE" = "docker" ]; then
    db_path="/app/data/sampati.db"
    storage_dir="/app/data/evidence_blobs"
    plugins_dir="/app/plugins"
    internal_api_url="http://core:8000"
    bind_addr="0.0.0.0:8000"
  else
    db_path="${INSTALL_DIR}/data/sampati.db"
    storage_dir="${INSTALL_DIR}/data/evidence_blobs"
    plugins_dir="${INSTALL_DIR}/plugins"
  fi

  umask 077
  cat >"$env_file" <<EOF
# Generated by Sampati CE installer on $(date -u +"%Y-%m-%dT%H:%M:%SZ")
# Keep this file private (chmod 600) and back up SAMPATI_ENCRYPTION_KEYS safely.

SAMPATI_ENV=${env_mode}
SAMPATI_LOG_LEVEL=info
SAMPATI_BIND_ADDR=${bind_addr}

# Persistence
SAMPATI_DATABASE_PATH=${db_path}
SAMPATI_STORAGE_DIR=${storage_dir}
SAMPATI_PLUGINS_DIR=${plugins_dir}

# Web UI & Reverse Proxy
SAMPATI_DOMAIN=${domain}
SAMPATI_WEB_PORT=${web_port}
SAMPATI_WEB_LISTEN=${web_listen}
SAMPATI_API_PORT=${api_port}
SAMPATI_USE_CADDY=${use_caddy}
SAMPATI_INTERNAL_API_URL=${internal_api_url}
SAMPATI_VERSION=${VERSION}

# Cryptographic Keys (AES-256-GCM + HS256 JWT)
SAMPATI_ENCRYPTION_KEYS=${enc_keys}
SAMPATI_JWT_SECRET=${jwt_secret}
SAMPATI_JWT_EXPIRE_MINUTES=480
SAMPATI_BOOTSTRAP_TOKEN=${bootstrap_token}

# Security & Browser Hardening
SAMPATI_AUTH_COOKIE_NAME=sampati_session
SAMPATI_AUTH_COOKIE_SECURE=${cookie_secure}
SAMPATI_CORS_ORIGINS='${cors_origins}'
SAMPATI_ENFORCE_CSRF_ORIGIN=true
SAMPATI_LOGIN_RATE_LIMIT_MAX=10
SAMPATI_LOGIN_RATE_LIMIT_WINDOW_SECONDS=300
SAMPATI_MAX_UPLOAD_BYTES=10485760

# Plugin Marketplace & Scheduler
SAMPATI_MARKETPLACE_ENABLED=${mkt_enabled}
SAMPATI_MARKETPLACE_INDEX_URL='${mkt_url}'
SAMPATI_SCHEDULER_ENABLED=${sched_enabled}

# Assistive AI (optional)
SAMPATI_AI_PROVIDER=${ai_provider}
SAMPATI_AI_MODEL='${ai_model}'
SAMPATI_AI_BASE_URL='${ai_base_url}'
SAMPATI_AI_API_KEY='${ai_api_key}'
SAMPATI_AI_TIMEOUT_SECONDS=30
EOF
  chmod 600 "$env_file"
  ok "Saved configuration to $env_file (permissions 600)"
}

ensure_docker_compose() {
  if ! command -v docker >/dev/null 2>&1; then
    fail "Docker is not installed. Install Docker Engine (https://docs.docker.com/get-docker/) or re-run with '--mode native'."
  fi
  if ! docker compose version >/dev/null 2>&1; then
    fail "Docker Compose v2 plugin ('docker compose') is required."
  fi
}

install_docker() {
  ensure_docker_compose
  local local_repo=""
  local_repo="$(detect_local_repo || true)"

  if [ -z "$INSTALL_DIR" ]; then
    if [ -n "$local_repo" ]; then
      INSTALL_DIR="$local_repo"
    elif [ "$(id -u)" -eq 0 ]; then
      INSTALL_DIR="/opt/sampati"
    else
      INSTALL_DIR="${HOME}/.sampati"
    fi
  fi

  if [ -z "$DOCKER_SOURCE" ]; then
    if has_tty; then
      printf "\nDocker image source:\n" >/dev/tty
      printf "  1) Pull prebuilt GHCR images (fast — recommended for production)\n" >/dev/tty
      printf "  2) Build Docker images locally from source\n" >/dev/tty
    fi
    local src_choice
    src_choice="$(prompt_val "Select Docker source [1-2]" "1")"
    case "$src_choice" in
      2|build) DOCKER_SOURCE="build" ;;
      *) DOCKER_SOURCE="pull" ;;
    esac
  fi

  mkdir -p "$INSTALL_DIR"
  local env_file="${INSTALL_DIR}/.env"
  write_env_file "$env_file"

  local use_caddy
  use_caddy="$(read_env_val "$env_file" "SAMPATI_USE_CADDY" "false")"
  local compose_profile_args=""
  if [ "$use_caddy" = "true" ]; then
    compose_profile_args="--profile https"
  fi

  local active_compose_file=""
  if [ "$DOCKER_SOURCE" = "pull" ]; then
    local compose_file="${INSTALL_DIR}/compose.prod.yml"
    if [ -n "$local_repo" ] && [ -f "${local_repo}/compose.prod.yml" ]; then
      compose_file="${local_repo}/compose.prod.yml"
    else
      info "Downloading compose.prod.yml into ${INSTALL_DIR}..."
      curl -fsSL "${RAW_BASE_URL}/compose.prod.yml" -o "$compose_file"
    fi
    active_compose_file="$compose_file"

    if [ "$SKIP_START" = "true" ]; then
      ok "Prepared Docker production configuration in ${INSTALL_DIR}"
      return 0
    fi

    info "Pulling prebuilt images (version: ${VERSION})..."
    # shellcheck disable=SC2086
    if docker compose --env-file "$env_file" -f "$compose_file" $compose_profile_args pull; then
      # shellcheck disable=SC2086
      docker compose --env-file "$env_file" -f "$compose_file" $compose_profile_args up -d
    else
      warn "Prebuilt image pull failed (if GHCR packages are private or unpublished, build locally instead)."
      if prompt_yn "Fall back to building Docker images locally from source?" "y"; then
        DOCKER_SOURCE="build"
      else
        fail "Docker image pull failed."
      fi
    fi
  fi

  if [ "$DOCKER_SOURCE" = "build" ]; then
    local src_dir="$local_repo"
    if [ -z "$src_dir" ]; then
      command -v git >/dev/null 2>&1 || fail "git is required to build from source."
      src_dir="${INSTALL_DIR}/src"
      if [ ! -d "${src_dir}/.git" ]; then
        info "Cloning Sampati CE source into ${src_dir}..."
        git clone --depth 1 --branch "$GIT_BRANCH" "$REPO_URL" "$src_dir"
      else
        info "Updating Sampati CE source in ${src_dir}..."
        git -C "$src_dir" pull --ff-only
      fi
      cp "$env_file" "${src_dir}/.env"
      chmod 600 "${src_dir}/.env"
    fi
    active_compose_file="${src_dir}/docker-compose.yml"

    if [ "$SKIP_START" = "true" ]; then
      ok "Prepared local Docker build in ${src_dir}"
      return 0
    fi

    info "Building and starting Docker containers..."
    # shellcheck disable=SC2086
    docker compose --env-file "$env_file" -f "$active_compose_file" $compose_profile_args up --build -d
  fi

  local domain web_port scheme_hint="http"
  domain="$(read_env_val "$env_file" "SAMPATI_DOMAIN" "localhost")"
  web_port="$(read_env_val "$env_file" "SAMPATI_WEB_PORT" "3000")"
  if [ "$use_caddy" = "true" ]; then
    scheme_hint="https"
  fi

  echo ""
  ok "Sampati CE Docker stack is running!"
  if [ "$use_caddy" = "true" ]; then
    printf "  Dashboard URL : https://%s\n" "$domain"
  elif [ "$web_port" = "443" ]; then
    printf "  Dashboard URL : https://%s\n" "$domain"
  else
    printf "  Dashboard URL : %s://%s:%s\n" "$scheme_hint" "$domain" "$web_port"
  fi
  printf "  Config (.env) : %s\n" "$env_file"
  printf "  Manage stack  : docker compose --env-file %s -f %s logs -f\n" "$env_file" "$active_compose_file"
  printf "  Back up data  : Remember to back up Docker volumes (sampati_data, sampati_plugins) and %s!\n" "$env_file"
}

check_native_prereqs() {
  local missing=()
  command -v cargo >/dev/null 2>&1 || missing+=("cargo/rustc (curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh)")
  command -v node >/dev/null 2>&1  || missing+=("node >= 20 (https://nodejs.org/)")
  command -v npm >/dev/null 2>&1   || missing+=("npm")
  command -v cc >/dev/null 2>&1 || command -v gcc >/dev/null 2>&1 || missing+=("C compiler (build-essential / gcc)")

  if [ "${#missing[@]}" -gt 0 ]; then
    warn "Missing build prerequisites for direct native installation:"
    local item
    for item in "${missing[@]}"; do
      printf "  - %s\n" "$item" >&2
    done
    fail "Install the tools above, or use Docker mode ('--mode docker')."
  fi

  local node_major
  node_major="$(node -v | sed -E 's/^v([0-9]+).*/\1/')"
  if [ "$node_major" -lt 20 ]; then
    fail "Node.js >= 20 is required (found $(node -v)). Recommended: Node 22 LTS."
  fi
}

write_sampati_ctl() {
  local ctl_path="${INSTALL_DIR}/bin/sampati-ctl"
  {
    printf '#!/usr/bin/env bash\nset -euo pipefail\n\nAPP_DIR=%q\n' "${INSTALL_DIR}"
    cat <<'EOF'
ENV_FILE="${APP_DIR}/.env"
PID_DIR="${APP_DIR}/run"
LOG_DIR="${APP_DIR}/logs"
mkdir -p "$PID_DIR" "$LOG_DIR"

load_env() {
  [ -f "$ENV_FILE" ] || { echo "Missing $ENV_FILE" >&2; exit 1; }
  set -a
  # shellcheck disable=SC1090
  . "$ENV_FILE"
  set +a
}

is_running() {
  local pid_file="$1"
  [ -f "$pid_file" ] || return 1
  local pid
  pid="$(cat "$pid_file" 2>/dev/null || true)"
  [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null
}

start_services() {
  load_env
  cd "${APP_DIR}"
  local api_port="${SAMPATI_API_PORT:-8000}"
  local web_port="${SAMPATI_WEB_PORT:-3000}"
  export SAMPATI_INTERNAL_API_URL="${SAMPATI_INTERNAL_API_URL:-http://127.0.0.1:${api_port}}"

  if ! is_running "${PID_DIR}/core.pid"; then
    nohup "${APP_DIR}/bin/sampati-ce" serve </dev/null >>"${LOG_DIR}/core.log" 2>&1 &
    echo $! >"${PID_DIR}/core.pid"
  fi

  local i=0
  while [ "$i" -lt 40 ]; do
    if node -e "fetch('http://127.0.0.1:' + process.argv[1] + '/healthz').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))" "$api_port" 2>/dev/null; then
      break
    fi
    sleep 0.25
    i=$((i + 1))
  done

  if ! is_running "${PID_DIR}/web.pid"; then
    PORT="$web_port" HOSTNAME="0.0.0.0" nohup node "${APP_DIR}/web/server.js" </dev/null >>"${LOG_DIR}/web.log" 2>&1 &
    echo $! >"${PID_DIR}/web.pid"
  fi

  i=0
  while [ "$i" -lt 40 ]; do
    if node -e "fetch('http://127.0.0.1:' + process.argv[1] + '/login').then(r=>process.exit(r.status<500?0:1)).catch(()=>process.exit(1))" "$web_port" 2>/dev/null; then
      break
    fi
    sleep 0.25
    i=$((i + 1))
  done

  echo "Sampati CE started (API 127.0.0.1:${api_port}, Dashboard 0.0.0.0:${web_port})"
}

stop_services() {
  local svc
  for svc in web core; do
    local pf="${PID_DIR}/${svc}.pid"
    if is_running "$pf"; then
      kill "$(cat "$pf")" 2>/dev/null || true
      rm -f "$pf"
    fi
  done
  echo "Sampati CE stopped"
}

foreground_services() {
  load_env
  cd "${APP_DIR}"
  local api_port="${SAMPATI_API_PORT:-8000}"
  local web_port="${SAMPATI_WEB_PORT:-3000}"
  export SAMPATI_INTERNAL_API_URL="${SAMPATI_INTERNAL_API_URL:-http://127.0.0.1:${api_port}}"
  "${APP_DIR}/bin/sampati-ce" serve >>"${LOG_DIR}/core.log" 2>&1 &
  local core_pid=$!
  PORT="$web_port" HOSTNAME="0.0.0.0" node "${APP_DIR}/web/server.js" >>"${LOG_DIR}/web.log" 2>&1 &
  local web_pid=$!
  trap 'kill "$web_pid" "$core_pid" 2>/dev/null || true; wait' INT TERM EXIT
  wait
}

status_services() {
  for svc in core web; do
    if is_running "${PID_DIR}/${svc}.pid"; then
      echo "${svc}: running (pid $(cat "${PID_DIR}/${svc}.pid"))"
    else
      echo "${svc}: stopped"
    fi
  done
}

backup_data() {
  load_env
  local out="${1:-${APP_DIR}/sampati-backup-$(date +%Y%m%d-%H%M%S).tar.gz}"
  local tmp
  tmp="$(mktemp -d)"
  mkdir -p "${tmp}/backup"
  if command -v sqlite3 >/dev/null 2>&1 && [ -f "$SAMPATI_DATABASE_PATH" ]; then
    sqlite3 "$SAMPATI_DATABASE_PATH" ".backup '${tmp}/backup/sampati.db'"
  elif [ -f "$SAMPATI_DATABASE_PATH" ]; then
    cp "$SAMPATI_DATABASE_PATH" "${tmp}/backup/sampati.db"
  fi
  [ -d "$SAMPATI_STORAGE_DIR" ] && cp -a "$SAMPATI_STORAGE_DIR" "${tmp}/backup/evidence_blobs"
  [ -d "$SAMPATI_PLUGINS_DIR" ] && cp -a "$SAMPATI_PLUGINS_DIR" "${tmp}/backup/plugins"
  tar -C "${tmp}" -czf "$out" backup
  rm -rf "$tmp"
  echo "Backup written: $out (remember to back up $ENV_FILE separately in a secret manager)"
}

case "${1:-status}" in
  start) start_services ;;
  stop) stop_services ;;
  restart) stop_services; start_services ;;
  foreground) foreground_services ;;
  status) status_services ;;
  logs)
    tail -n 100 -f "${LOG_DIR}/core.log" "${LOG_DIR}/web.log"
    ;;
  rotate-keys)
    load_env
    "${APP_DIR}/bin/sampati-ce" rotate-encryption-keys
    ;;
  backup)
    backup_data "${2:-}"
    ;;
  *)
    echo "Usage: sampati-ctl {start|stop|restart|status|logs|backup [out.tar.gz]|rotate-keys|foreground}"
    exit 1
    ;;
esac
EOF
  } >"$ctl_path"
  chmod +x "$ctl_path"
}

install_native() {
  check_native_prereqs

  local local_repo=""
  local_repo="$(detect_local_repo || true)"

  if [ -z "$INSTALL_DIR" ]; then
    if [ "$(id -u)" -eq 0 ]; then
      INSTALL_DIR="/opt/sampati"
    else
      INSTALL_DIR="${HOME}/.local/share/sampati"
    fi
    INSTALL_DIR="$(prompt_val "Native installation directory" "$INSTALL_DIR")"
  fi

  mkdir -p "${INSTALL_DIR}/bin" "${INSTALL_DIR}/data/evidence_blobs" "${INSTALL_DIR}/plugins" "${INSTALL_DIR}/logs" "${INSTALL_DIR}/run"

  local src_dir="$local_repo"
  if [ -z "$src_dir" ]; then
    command -v git >/dev/null 2>&1 || fail "git is required to clone source for direct native build."
    src_dir="${INSTALL_DIR}/src"
    if [ ! -d "${src_dir}/.git" ]; then
      info "Cloning Sampati CE into ${src_dir}..."
      git clone --depth 1 "$REPO_URL" "$src_dir"
    else
      info "Updating Sampati CE source in ${src_dir}..."
      git -C "$src_dir" pull --ff-only
    fi
  fi

  write_env_file "${INSTALL_DIR}/.env"

  local offline_cargo=""
  local offline_npm=""
  if [ "${SAMPATI_OFFLINE:-false}" = "true" ]; then
    offline_cargo="--offline"
    offline_npm="--offline"
  fi

  info "Building Rust core engine (sampati-ce release binary)..."
  # shellcheck disable=SC2086
  (cd "${src_dir}/backend" && cargo build --release --locked $offline_cargo --bin sampati-ce)

  info "Building Next.js dashboard (production standalone bundle)..."
  # shellcheck disable=SC2086
  (cd "${src_dir}/frontend" && npm ci $offline_npm --no-audit --no-fund && NEXT_PUBLIC_API_URL="" npm run build)

  info "Installing binaries and runtime assets into ${INSTALL_DIR}..."
  cp "${src_dir}/backend/target/release/sampati-ce" "${INSTALL_DIR}/bin/sampati-ce"
  chmod +x "${INSTALL_DIR}/bin/sampati-ce"
  rm -rf "${INSTALL_DIR}/evals"
  cp -a "${src_dir}/backend/evals" "${INSTALL_DIR}/evals"

  # Seed bundled CE compliance packs so a fresh install starts with them
  # pre-installed. Existing user plugins are never overwritten.
  if [ -d "${src_dir}/backend/plugins" ]; then
    for pack_dir in "${src_dir}/backend/plugins"/*/; do
      [ -f "${pack_dir}manifest.yaml" ] || continue
      pack_name="$(basename "$pack_dir")"
      if [ ! -e "${INSTALL_DIR}/plugins/${pack_name}" ]; then
        cp -a "$pack_dir" "${INSTALL_DIR}/plugins/${pack_name}"
      fi
    done
    ok "Pre-installed bundled compliance packs into ${INSTALL_DIR}/plugins"
  fi

  rm -rf "${INSTALL_DIR}/web"
  mkdir -p "${INSTALL_DIR}/web/.next"
  cp -a "${src_dir}/frontend/.next/standalone/." "${INSTALL_DIR}/web/"
  cp -a "${src_dir}/frontend/.next/static" "${INSTALL_DIR}/web/.next/static"

  write_sampati_ctl

  local bin_link_dir=""
  if [ "$(id -u)" -eq 0 ] && [ -d /usr/local/bin ]; then
    bin_link_dir="/usr/local/bin"
  else
    bin_link_dir="${HOME}/.local/bin"
    mkdir -p "$bin_link_dir"
  fi
  ln -sf "${INSTALL_DIR}/bin/sampati-ctl" "${bin_link_dir}/sampati-ctl"
  ok "Installed CLI helper: ${bin_link_dir}/sampati-ctl"

  if command -v systemctl >/dev/null 2>&1 && [ "$(uname -s)" = "Linux" ]; then
    if [ "$(id -u)" -eq 0 ] && prompt_yn "Install & start systemd service (sampati.service)?" "y"; then
      cat >/etc/systemd/system/sampati.service <<EOF
[Unit]
Description=Sampati Community Edition
After=network.target

[Service]
Type=simple
WorkingDirectory=${INSTALL_DIR}
ExecStart=${INSTALL_DIR}/bin/sampati-ctl foreground
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
EOF
      systemctl daemon-reload
      if [ "$SKIP_START" = "false" ]; then
        systemctl enable --now sampati.service
      else
        systemctl enable sampati.service
      fi
      ok "Installed systemd service: sampati.service"
    fi
  fi

  if [ "$SKIP_START" = "false" ]; then
    if ! systemctl is-active --quiet sampati.service 2>/dev/null; then
      "${INSTALL_DIR}/bin/sampati-ctl" start
    fi
  fi

  local domain web_port
  domain="$(read_env_val "${INSTALL_DIR}/.env" "SAMPATI_DOMAIN" "localhost")"
  web_port="$(read_env_val "${INSTALL_DIR}/.env" "SAMPATI_WEB_PORT" "3000")"

  echo ""
  ok "Sampati CE direct native installation complete!"
  printf "  Dashboard URL : http://%s:%s\n" "$domain" "$web_port"
  printf "  Install dir   : %s\n" "$INSTALL_DIR"
  printf "  Config (.env) : %s/.env\n" "$INSTALL_DIR"
  printf "  Control CLI   : %s/sampati-ctl {start|stop|restart|status|logs|backup}\n" "$bin_link_dir"
}

main() {
  if [ -z "$VERSION" ]; then
    fail "Empty --version/SAMPATI_VERSION refused. Pass a released tag (default: v0.1.2-beta)."
  fi
  printf "\n\033[1;36m============================================\033[0m\n"
  printf "\033[1;36m  Sampati Community Edition — Quick Setup\033[0m\n"
  printf "\033[1;36m============================================\033[0m\n"
  info "Installing Sampati CE version: ${VERSION}"
  printf "\n"

  if [ -z "$MODE" ]; then
    if has_tty; then
      printf "Choose installation method:\n" >/dev/tty
      printf "  1) Docker (Recommended — pull GHCR images or build locally)\n" >/dev/tty
      printf "  2) Direct native build & install (Rust + Next.js on host, no Docker)\n" >/dev/tty
    fi
    local mode_choice
    mode_choice="$(prompt_val "Select install mode [1-2]" "1")"
    case "$mode_choice" in
      2|native|direct) MODE="native" ;;
      *) MODE="docker" ;;
    esac
  fi

  case "$MODE" in
    docker) install_docker ;;
    native) install_native ;;
    *) fail "Invalid mode '$MODE'. Expected 'docker' or 'native'." ;;
  esac
}

main
