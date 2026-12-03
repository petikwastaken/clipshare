-- ============================================================================
-- Clipshare – megasearch (fuzzy hledání klipů, backend/megasearch.py)
-- ============================================================================
-- Pro existující databázi. Spuštění (jednou):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-12-03_megasearch.sql
-- Nová prázdná DB to má rovnou v deploy/initdb/schema.sql.
--
-- Azure Database for PostgreSQL: extenze se musí nejdřív povolit v parametru
-- serveru `azure.extensions` (Portal → Server parameters → přidat PG_TRGM
-- a UNACCENT → Save). Bez toho CREATE EXTENSION skončí chybou.

BEGIN;

-- Trigramy: podobnost textů, odolná vůči překlepům (word_similarity).
CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;
-- Odstranění diakritiky („Přestřelka“ → „Prestrelka“).
CREATE EXTENSION IF NOT EXISTS unaccent WITH SCHEMA public;

-- Normalizace textu pro hledání: bez diakritiky, malými písmeny, NULL → ''.
-- unaccent() sama není IMMUTABLE (závisí na search_path), proto obal
-- s pevně daným slovníkem. IMMUTABLE umožní případný budoucí index.
CREATE OR REPLACE FUNCTION public.cs_fold(text) RETURNS text
    LANGUAGE sql IMMUTABLE PARALLEL SAFE STRICT
    AS $$ SELECT lower(public.unaccent('public.unaccent'::regdictionary, $1)) $$;

COMMIT;
