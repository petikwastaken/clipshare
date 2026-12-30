-- ============================================================================
-- Clipshare: megasearch (fuzzy clip search, backend/megasearch.py)
-- ============================================================================
-- For an existing database. How to run (once):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-12-03_megasearch.sql
-- A new empty DB already has this from deploy/initdb/schema.sql.
--
-- Needs the extensions pg_trgm and unaccent. Some hosted databases want you to allow
-- them in the settings first, otherwise CREATE EXTENSION ends with an error.

BEGIN;

-- Trigrams: text similarity that survives typos (word_similarity).
CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;
-- Removing diacritics ("Přestřelka" -> "Prestrelka").
CREATE EXTENSION IF NOT EXISTS unaccent WITH SCHEMA public;

-- Text normalization for the search: no diacritics, lowercase, NULL -> ''.
-- unaccent() itself isn't IMMUTABLE (it depends on search_path), so this is a wrapper
-- with a fixed dictionary. IMMUTABLE makes an index possible later.
CREATE OR REPLACE FUNCTION public.cs_fold(text) RETURNS text
    LANGUAGE sql IMMUTABLE PARALLEL SAFE STRICT
    AS $$ SELECT lower(public.unaccent('public.unaccent'::regdictionary, $1)) $$;

COMMIT;
