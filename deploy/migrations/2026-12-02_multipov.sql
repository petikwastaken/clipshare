-- ============================================================================
-- Clipshare – multi-POV (momenty, klipy v momentu, odmítnutí kandidáti)
-- ============================================================================
-- Pro existující databázi. Spuštění (jednou):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-12-02_multipov.sql
-- Nová prázdná DB to má rovnou v deploy/initdb/schema.sql.
-- Vše běží v jedné transakci: buď se založí všechno, nebo nic.

BEGIN;

-- ----------------------------------------------------------------------------
-- Multi-POV: momenty (víc klipů stejné chvíle z různých pohledů)
-- ----------------------------------------------------------------------------
-- Jeden řádek = jeden moment. Klipy v něm jsou v `moment_clips`.
-- `audio_marks` = střih zvuku jako JSON seznam, seřazený podle času:
--   [{"t": 8.4, "c": "<public_id klipu>"}, ...]
--   „od času t (sekundy na ose momentu) hraje zvuk klipu c“.
--   Před první značkou hraje klip, který začíná nejdřív. Backend jen hlídá,
--   že každé `c` je klip z tohoto momentu, víc s tím nedělá.
CREATE TABLE public.moments (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    audio_marks jsonb NOT NULL DEFAULT '[]'::jsonb,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- Klipy v momentu.
--   offset_sec: kde na ose momentu začíná video klipu (jeho 0. sekunda,
--               bez ohledu na ořez). Osa začíná nulou u klipu, který
--               začíná nejdřív, takže žádný klip není „hlavní“.
--   volume:     hlasitost klipu v multi-POV, 0–100 %.
-- Primární klíč je `clip_id`: jeden klip může být nejvýš v jednom momentu.
-- Když dva lidi propojí stejný klip naráz, druhý INSERT spadne na tomhle
-- klíči a backend vrátí 409 `clip_in_moment`.
-- Smazání momentu smaže i jeho řádky tady (CASCADE). Smazat klip, který je
-- v momentu, databáze nedovolí (RESTRICT): nejdřív se musí z momentu odebrat.
CREATE TABLE public.moment_clips (
    clip_id    bigint PRIMARY KEY REFERENCES public.clips (id) ON DELETE RESTRICT,
    moment_id  bigint NOT NULL REFERENCES public.moments (id) ON DELETE CASCADE,
    offset_sec double precision NOT NULL,
    volume     integer NOT NULL DEFAULT 100,
    CONSTRAINT moment_clips_volume_check CHECK (volume BETWEEN 0 AND 100)
);

-- Načtení všech klipů jednoho momentu.
CREATE INDEX moment_clips_moment_idx ON public.moment_clips (moment_id);

-- Odmítnutí kandidáti („Nepatří do tohoto momentu“).
-- Dvojice: klip, na který se uživatel díval (`clip_id`), a klip, který
-- odmítl (`candidate_id`). Kandidát se nenabízí, když je odmítnutý vůči
-- kterémukoli klipu momentu (v obou směrech dvojice).
-- Smazáním kteréhokoli z klipů zmizí i odmítnutí (CASCADE).
CREATE TABLE public.moment_dismissed (
    clip_id      bigint NOT NULL REFERENCES public.clips (id) ON DELETE CASCADE,
    candidate_id bigint NOT NULL REFERENCES public.clips (id) ON DELETE CASCADE,
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (clip_id, candidate_id),
    CONSTRAINT moment_dismissed_not_self CHECK (clip_id <> candidate_id)
);

-- Hledání odmítnutí v opačném směru (candidate_id → clip_id).
CREATE INDEX moment_dismissed_candidate_idx ON public.moment_dismissed (candidate_id);

COMMIT;
