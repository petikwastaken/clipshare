# Adds the admin as the first user when the database is created (runs after schema.sql).
if [ -n "${ADMIN_UID:-}" ]; then
  psql -v ON_ERROR_STOP=1 -v uid="$ADMIN_UID" -U "$POSTGRES_USER" -d "$POSTGRES_DB" <<'SQL'
INSERT INTO public.users (discord_uid) VALUES (:'uid') ON CONFLICT DO NOTHING;
SQL
fi
