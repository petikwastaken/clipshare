-- ============================================================================
-- Clipshare: invited members without a name (users.username / global_name NULL)
-- ============================================================================
-- For an existing database. How to run (once):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-12-05_users_nullable.sql
-- A new empty DB already has this from deploy/initdb/schema.sql.
--
-- Why:
--   - A member added by the admin through POST /api/user only has discord_uid. We only
--     get the name on the first login, until then username is NULL
--     (= invited, not logged in yet). Before this a Czech text was saved there.
--   - Discord returns global_name = null for people without a display name;
--     with NOT NULL their login crashed (/callback -> 500).
--
-- Deploy order: first this migration, then the backend that doesn't fill in the name
-- on POST /api/user (otherwise the INSERT would hit NOT NULL).

BEGIN;

ALTER TABLE users ALTER COLUMN username DROP NOT NULL;
ALTER TABLE users ALTER COLUMN global_name DROP NOT NULL;

-- People invited so far: placeholder text -> NULL
UPDATE users
SET username = NULL, global_name = NULL
WHERE username = 'Uživatel se ještě nepřihlásil';

COMMIT;
