#!/bin/sh
# Runs new files from deploy/updates/ (sorted by name), each one only once.
# The "migrate" service in compose.yaml runs it before the backend starts.
set -eu

sql() { psql "$DATABASE_URL" -X -q -v ON_ERROR_STOP=1 "$@"; }

sql -c "SET client_min_messages = warning;
        CREATE TABLE IF NOT EXISTS schema_migrations (
          name text PRIMARY KEY,
          applied_at timestamptz NOT NULL DEFAULT now())"

for file in "${UPDATES_DIR:-/updates}"/*.sql; do
  [ -e "$file" ] || continue
  name=$(basename "$file")
  # psql variables (:'name') only work from input, not in -c
  applied=$(echo "SELECT 1 FROM schema_migrations WHERE name = :'name';" | sql -tA -v name="$name")
  [ -z "$applied" ] || continue
  echo "Applying database update $name"
  # extra ";" in case the last semicolon is missing in the file
  # the change and the record about it in one transaction: either both go through or nothing
  { cat "$file"; printf '\n;\n'; echo "INSERT INTO schema_migrations (name) VALUES (:'name');"; } |
    sql --single-transaction -v name="$name" -f -
done
echo "Database is up to date"
