-- ============================================================================
-- Clipshare: reports from the Discord bot, server members and tag links
-- ============================================================================
-- For an existing database. How to run (once):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-11-24_bot_autotag.sql
-- A new empty DB already has this from deploy/initdb/schema.sql.
-- Everything runs in one transaction: either everything gets created or nothing.

BEGIN;

-- ----------------------------------------------------------------------------
-- Reports from the bot
-- ----------------------------------------------------------------------------
-- One row = one report = state of all voice channels at the time `reported_at`.
-- The database fills in the time when saving (server time, not the clock of the bot's computer).
-- `data` is verified JSON from the bot (see bot/README.md):
--   {"users": [{"discord_uid": "...", "channel_id": "...", "muted": false,
--               "deafened": false, "games": [{"id": "...", "name": "..."}]}]}
-- Empty `users` = nobody is in voice (that's an important state too).
CREATE TABLE public.activity_reports (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    reported_at timestamptz NOT NULL DEFAULT now(),
    data        jsonb NOT NULL
);

-- Auto-tagging searches reports by time, that's why there's an index.
CREATE INDEX activity_reports_reported_at_idx ON public.activity_reports (reported_at);

-- Automatic cleanup: after every insert it deletes reports older than 5 days.
-- Thanks to the index it's fast, even though it runs after every report.
CREATE FUNCTION public.activity_reports_delete_old() RETURNS trigger
    LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM public.activity_reports WHERE reported_at < now() - interval '5 days';
    RETURN NULL;
END
$$;

CREATE TRIGGER activity_reports_cleanup
    AFTER INSERT ON public.activity_reports
    FOR EACH STATEMENT EXECUTE FUNCTION public.activity_reports_delete_old();

-- ----------------------------------------------------------------------------
-- Discord server members
-- ----------------------------------------------------------------------------
-- Copy of the member list from the bot (it sends it on startup and on every change).
-- Used for picking a person in the GUI and as the name of a new tag in auto-tagging.
-- Unlike `users`, all members are here, even those without a Clipshare account.
CREATE TABLE public.discord_members (
    discord_uid text PRIMARY KEY,
    username    text NOT NULL,            -- @username (unique on the whole Discord)
    nickname    text NOT NULL,            -- name on the server (nickname -> global name -> username)
    avatar_url  text NOT NULL,            -- avatar (without their own it's the default Discord one)
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- ----------------------------------------------------------------------------
-- Links between tags and things outside Clipshare
-- ----------------------------------------------------------------------------
-- Says that a tag belongs to something from Discord, e.g.:
--   tag "Petík"    <- ('user',      '123456789012345678')   person's Discord ID
--   tag "CS2"      <- ('game',      '1158877933042143272')  game ID on Discord
--                  <- ('game_name', 'counter-strike 2')     game name (in lowercase)
-- One tag can have more links (a game has an ID and a name), but one thing
-- belongs to at most one tag, UNIQUE (kind, external_id) makes sure of that.
-- A new kind of link (another data source) = just a new `kind` value, the table
-- doesn't change. The backend checks the allowed values (config.TAG_LINK_KINDS).
-- Deleting a tag deletes its links too (ON DELETE CASCADE).
CREATE TABLE public.tag_links (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tag_id      bigint NOT NULL REFERENCES public.tags (id) ON DELETE CASCADE,
    kind        text NOT NULL,
    external_id text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT tag_links_kind_external_id_uq UNIQUE (kind, external_id)
);

-- Fast loading of one tag's links (tag list, merging tags).
CREATE INDEX tag_links_tag_idx ON public.tag_links (tag_id);

COMMIT;
