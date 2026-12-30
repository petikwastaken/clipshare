-- ============================================================================
-- Clipshare: video size (clips.size_bytes)
-- ============================================================================
-- Runs by itself on "docker compose up" (deploy/migrate.sh).
-- A new empty DB already has this from deploy/initdb/schema.sql, that's why IF NOT EXISTS.
--
-- Why:
--   - For the share link preview Discord downloads the whole video (limit 50 MB and 10 s).
--     A bigger video breaks the whole preview, so for a big clip the share page
--     only sends a GIF. For that it needs to know the size without asking the storage.
--   - NULL = size not known yet (clip uploaded before this change).
--     The script other/db_backfill_clip_size.py fills it in.

ALTER TABLE clips ADD COLUMN IF NOT EXISTS size_bytes bigint;
