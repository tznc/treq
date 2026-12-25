#!/usr/bin/env bash
# Apply treq SQL migrations once (tracked in public._treq_schema_migrations).
set -euo pipefail

PGHOST="${PGHOST:-/var/run/postgresql}"
PGPORT="${PGPORT:-5432}"
PGDATABASE="${POSTGRES_DB:-postgres}"
PGUSER="${POSTGRES_USER:-supabase_admin}"
export PGHOST PGPORT PGDATABASE PGUSER PGPASSWORD="${POSTGRES_PASSWORD:-}"

MIGRATIONS_DIR="${TREQ_MIGRATIONS_DIR:-/opt/treq/migrations}"

psql_cmd() {
  psql -v ON_ERROR_STOP=1 --no-psqlrc -h "${PGHOST}" -p "${PGPORT}" -U "${PGUSER}" -d "${PGDATABASE}" "$@"
}

psql_cmd <<'SQL'
create table if not exists public._treq_schema_migrations (
  filename text primary key,
  applied_at timestamptz not null default now()
);
SQL

# 084_baseline.sql squashes 001-083. An install that ran 083 already has that
# schema, so record the baseline without running it. One stopped partway can't
# take the baseline: it needs an image from before the squash to reach 083.
old="$(psql_cmd -tAc "select count(*) from public._treq_schema_migrations where filename < '084'")"
at_083="$(psql_cmd -tAc "select 1 from public._treq_schema_migrations where filename = '083_team_owner_flag.sql'")"
if [ "${at_083}" = "1" ]; then
  psql_cmd -c "insert into public._treq_schema_migrations (filename) values ('084_baseline.sql') on conflict do nothing"
elif [ "${old}" != "0" ]; then
  echo "This database stopped before 083_team_owner_flag.sql. Upgrade with an image from before the 084 baseline first." >&2
  exit 1
fi

shopt -s nullglob
for sql in "${MIGRATIONS_DIR}"/*.sql; do
  name="$(basename "${sql}")"
  applied="$(psql_cmd -tAc \
    "select 1 from public._treq_schema_migrations where filename = '${name}'")"
  if [ "${applied}" = "1" ]; then
    echo "skip ${name} (already applied)"
    continue
  fi
  echo "apply ${name}"
  psql_cmd -f "${sql}"
  psql_cmd -c \
    "insert into public._treq_schema_migrations (filename) values ('${name}')"
done

if [ -f /opt/treq/seed.sql ]; then
  echo "apply seed.sql"
  psql_cmd -f /opt/treq/seed.sql
fi
