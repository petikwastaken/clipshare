-- ============================================================================
-- Clipshare – velikost videa (clips.size_bytes)
-- ============================================================================
-- Pro existující databázi. Spuštění (jednou):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-12-17_clip_size.sql
-- Nová prázdná DB to má rovnou v deploy/initdb/schema.sql.
--
-- Proč:
--   - Discord při náhledu share odkazu stahuje celé video (limit 50 MB a 10 s).
--     Větší video shodí celý náhled, proto share stránka u velkého klipu
--     pošle jen GIF. K tomu potřebuje znát velikost bez volání úložiště.
--   - NULL = velikost zatím neznámá (klip nahraný před touhle změnou).
--     Doplní ji skript other/db_backfill_clip_size.py.
--
-- Pořadí nasazení: nejdřív tahle migrace, pak backend, který size_bytes
-- zapisuje při uploadu a čte na share stránce, nakonec skript.

ALTER TABLE clips ADD COLUMN IF NOT EXISTS size_bytes bigint;
