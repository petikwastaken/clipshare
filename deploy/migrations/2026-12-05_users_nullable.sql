-- ============================================================================
-- Clipshare – pozvaní členové bez jména (users.username / global_name NULL)
-- ============================================================================
-- Pro existující databázi. Spuštění (jednou):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-12-05_users_nullable.sql
-- Nová prázdná DB to má rovnou v deploy/initdb/schema.sql.
--
-- Proč:
--   - Člen přidaný adminem přes POST /api/user má jen discord_uid. Jméno se
--     dozví až při prvním přihlášení, do té doby je username NULL
--     (= pozvaný, ještě nepřihlášený). Dřív se tam ukládal český text.
--   - Discord vrací global_name = null lidem bez zobrazovaného jména;
--     s NOT NULL jim spadlo přihlášení (/callback → 500).
--
-- Pořadí nasazení: nejdřív tahle migrace, pak backend, který při
-- POST /api/user jméno nevyplňuje (jinak by INSERT narazil na NOT NULL).

BEGIN;

ALTER TABLE users ALTER COLUMN username DROP NOT NULL;
ALTER TABLE users ALTER COLUMN global_name DROP NOT NULL;

-- Dosavadní pozvaní: zástupný text → NULL
UPDATE users
SET username = NULL, global_name = NULL
WHERE username = 'Uživatel se ještě nepřihlásil';

COMMIT;
