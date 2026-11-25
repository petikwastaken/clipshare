-- ============================================================================
-- Clipshare – reporty z Discord bota, členové serveru a propojení tagů
-- ============================================================================
-- Pro existující databázi. Spuštění (jednou):
--   psql "$DATABASE_URL" -f deploy/migrations/2026-11-24_bot_autotag.sql
-- Nová prázdná DB to má rovnou v deploy/initdb/schema.sql.
-- Vše běží v jedné transakci: buď se založí všechno, nebo nic.

BEGIN;

-- ----------------------------------------------------------------------------
-- Reporty z bota
-- ----------------------------------------------------------------------------
-- Jeden řádek = jeden report = stav všech hlasových kanálů v čase `reported_at`.
-- Čas doplní databáze při uložení (čas serveru, ne hodiny počítače s botem).
-- `data` je ověřený JSON od bota (viz bot/README.md):
--   {"users": [{"discord_uid": "...", "channel_id": "...", "muted": false,
--               "deafened": false, "games": [{"id": "...", "name": "..."}]}]}
-- Prázdné `users` = nikdo není ve voicu (i to je důležitý stav).
CREATE TABLE public.activity_reports (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    reported_at timestamptz NOT NULL DEFAULT now(),
    data        jsonb NOT NULL
);

-- Auto-tagging hledá reporty podle času, proto index.
CREATE INDEX activity_reports_reported_at_idx ON public.activity_reports (reported_at);

-- Automatické mazání: po každém vložení smaže reporty starší než 5 dní.
-- Díky indexu je to rychlé, i když se volá po každém reportu.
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
-- Členové Discord serveru
-- ----------------------------------------------------------------------------
-- Kopie seznamu členů od bota (posílá ho při startu a při každé změně).
-- Slouží pro výběr člověka v GUI a jako název nového tagu při auto-taggingu.
-- Na rozdíl od `users` tu jsou všichni členové, i ti bez účtu v Clipshare.
CREATE TABLE public.discord_members (
    discord_uid text PRIMARY KEY,
    username    text NOT NULL,            -- @username (jedinečné na celém Discordu)
    nickname    text NOT NULL,            -- jméno na serveru (přezdívka → globální jméno → username)
    avatar_url  text NOT NULL,            -- profilovka (bez vlastní je to výchozí avatar Discordu)
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- ----------------------------------------------------------------------------
-- Propojení tagů s věcmi mimo Clipshare
-- ----------------------------------------------------------------------------
-- Řekne, že tag patří k nějaké věci z Discordu, např.:
--   tag „Petík“    ← ('user',      '123456789012345678')   Discord ID člověka
--   tag „CS2“      ← ('game',      '1158877933042143272')  ID hry na Discordu
--                  ← ('game_name', 'counter-strike 2')     název hry (malými písmeny)
-- Jeden tag může mít víc propojení (hra má ID i název), ale jedna věc
-- patří nejvýš jednomu tagu – to hlídá UNIQUE (kind, external_id).
-- Nový druh propojení (jiný zdroj dat) = jen nová hodnota `kind`, tabulka
-- se nemění. Povolené hodnoty hlídá backend (config.TAG_LINK_KINDS).
-- Smazáním tagu zmizí i jeho propojení (ON DELETE CASCADE).
CREATE TABLE public.tag_links (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tag_id      bigint NOT NULL REFERENCES public.tags (id) ON DELETE CASCADE,
    kind        text NOT NULL,
    external_id text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT tag_links_kind_external_id_uq UNIQUE (kind, external_id)
);

-- Rychlé načtení propojení jednoho tagu (seznam tagů, sloučení tagů).
CREATE INDEX tag_links_tag_idx ON public.tag_links (tag_id);

COMMIT;
