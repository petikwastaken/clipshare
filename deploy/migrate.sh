#!/bin/sh
# Spustí nové soubory z deploy/updates/ (podle názvu), každý jen jednou.
# Pouští ho služba "migrate" v compose.yaml před startem backendu.
set -eu

sql() { psql "$DATABASE_URL" -X -q -v ON_ERROR_STOP=1 "$@"; }

sql -c "SET client_min_messages = warning;
        CREATE TABLE IF NOT EXISTS schema_migrations (
          name text PRIMARY KEY,
          applied_at timestamptz NOT NULL DEFAULT now())"

for file in "${UPDATES_DIR:-/updates}"/*.sql; do
  [ -e "$file" ] || continue
  name=$(basename "$file")
  # proměnné psql (:'name') fungují jen ze vstupu, ne v -c
  applied=$(echo "SELECT 1 FROM schema_migrations WHERE name = :'name';" | sql -tA -v name="$name")
  [ -z "$applied" ] || continue
  echo "Applying database update $name"
  # ";" navíc: kdyby v souboru chyběl poslední středník
  # změna i záznam o ní v jedné transakci: buď projde obojí, nebo nic
  { cat "$file"; printf '\n;\n'; echo "INSERT INTO schema_migrations (name) VALUES (:'name');"; } |
    sql --single-transaction -v name="$name" -f -
done
echo "Database is up to date"
