#!/usr/bin/env bash
set -euo pipefail

# Creates least-privilege runtime role `sampati_app` (NOBYPASSRLS, NOSUPERUSER)
# so PostgreSQL FORCE ROW LEVEL SECURITY is strictly enforced at runtime.
APP_PASS="${POSTGRES_APP_PASSWORD:-sampati-app-change-me}"

psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" \
  --set=app_pass="$APP_PASS" --set=db_name="$POSTGRES_DB" <<'EOSQL'
SELECT format(
  'CREATE ROLE sampati_app LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS NOREPLICATION',
  :'app_pass'
)
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'sampati_app')
\gexec

SELECT format('GRANT CONNECT ON DATABASE %I TO sampati_app', :'db_name')
\gexec
EOSQL
