-- ============================================================================
-- Clipshare: multi-POV (moments, clips in a moment, dismissed candidates)
-- ============================================================================
-- For an existing database. How to run (once):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-12-02_multipov.sql
-- A new empty DB already has this from deploy/initdb/schema.sql.
-- Everything runs in one transaction: either everything gets created or nothing.

BEGIN;

-- ----------------------------------------------------------------------------
-- Multi-POV: moments (several clips of the same thing from different views)
-- ----------------------------------------------------------------------------
-- One row = one moment. Its clips are in `moment_clips`.
-- `audio_marks` = the audio cut as a JSON list, sorted by time:
--   [{"t": 8.4, "c": "<clip public_id>"}, ...]
--   "from time t (seconds on the moment's timeline) the audio of clip c plays".
--   Before the first mark the clip that starts first plays. The backend only checks
--   that every `c` is a clip from this moment, it doesn't do anything else with it.
CREATE TABLE public.moments (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    audio_marks jsonb NOT NULL DEFAULT '[]'::jsonb,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- Clips in a moment.
--   offset_sec: where the clip's video starts on the moment's timeline (its second 0,
--               no matter the trim). The timeline starts at zero with the clip that
--               starts first, so no clip is the "main" one.
--   volume:     volume of the clip in multi-POV, 0-100 %.
-- The primary key is `clip_id`: a clip can be in at most one moment.
-- When two people link the same clip at once, the second INSERT fails on this
-- key and the backend returns 409 `clip_in_moment`.
-- Deleting a moment deletes its rows here too (CASCADE). The database won't let you delete
-- a clip that is in a moment (RESTRICT): it has to be removed from the moment first.
CREATE TABLE public.moment_clips (
    clip_id    bigint PRIMARY KEY REFERENCES public.clips (id) ON DELETE RESTRICT,
    moment_id  bigint NOT NULL REFERENCES public.moments (id) ON DELETE CASCADE,
    offset_sec double precision NOT NULL,
    volume     integer NOT NULL DEFAULT 100,
    CONSTRAINT moment_clips_volume_check CHECK (volume BETWEEN 0 AND 100)
);

-- Loading all clips of one moment.
CREATE INDEX moment_clips_moment_idx ON public.moment_clips (moment_id);

-- Dismissed candidates ("Doesn't belong to this moment").
-- A pair: the clip the user was looking at (`clip_id`) and the clip they
-- dismissed (`candidate_id`). A candidate isn't offered when it's dismissed against
-- any clip of the moment (in both directions of the pair).
-- Deleting either of the clips deletes the dismissal too (CASCADE).
CREATE TABLE public.moment_dismissed (
    clip_id      bigint NOT NULL REFERENCES public.clips (id) ON DELETE CASCADE,
    candidate_id bigint NOT NULL REFERENCES public.clips (id) ON DELETE CASCADE,
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (clip_id, candidate_id),
    CONSTRAINT moment_dismissed_not_self CHECK (clip_id <> candidate_id)
);

-- Searching dismissals in the other direction (candidate_id -> clip_id).
CREATE INDEX moment_dismissed_candidate_idx ON public.moment_dismissed (candidate_id);

COMMIT;
