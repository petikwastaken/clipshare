--
-- PostgreSQL database dump
--

\restrict bi8SoK1dPEXcsRnEX6wrDBQkRvV8yRIp3akjaBbJyyv8niUswqVbWpO6UWalUCD

-- Dumped from database version 18.6
-- Dumped by pg_dump version 18.6

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET transaction_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Name: public; Type: SCHEMA; Schema: -; Owner: -
--

-- *not* creating schema, since initdb creates it


SET default_tablespace = '';

SET default_table_access_method = heap;

--
-- Name: clip_views; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.clip_views (
    id bigint NOT NULL,
    clip_id bigint NOT NULL,
    discord_uid text NOT NULL,
    viewed_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: clip_views_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.clip_views_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: clip_views_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.clip_views_id_seq OWNED BY public.clip_views.id;


--
-- Name: clips; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.clips (
    id bigint NOT NULL,
    owner_discord_uid text NOT NULL,
    title text,
    description text,
    storage_key text NOT NULL,
    thumbnail_key text,
    duration double precision,
    can_be_public boolean DEFAULT true NOT NULL,
    clipped_at timestamp with time zone,
    uploaded_via text,
    uploaded_at timestamp with time zone DEFAULT now() NOT NULL,
    start_time double precision DEFAULT 0 NOT NULL,
    end_time double precision,
    filename text,
    status text DEFAULT 'uploaded'::text,
    public_id uuid DEFAULT gen_random_uuid() NOT NULL
);


--
-- Name: clips_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.clips_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: clips_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.clips_id_seq OWNED BY public.clips.id;


--
-- Name: clips_tags; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.clips_tags (
    clip_id bigint NOT NULL,
    tag_id bigint NOT NULL
);


--
-- Name: highlights; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.highlights (
    id bigint NOT NULL,
    clip_id bigint NOT NULL,
    description text,
    start_time double precision NOT NULL,
    end_time double precision NOT NULL,
    CONSTRAINT highlights_time_check CHECK ((end_time > start_time))
);


--
-- Name: highlights_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.highlights_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: highlights_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.highlights_id_seq OWNED BY public.highlights.id;


--
-- Name: likes; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.likes (
    id bigint NOT NULL,
    clip_id bigint NOT NULL,
    discord_uid text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: likes_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.likes_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: likes_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.likes_id_seq OWNED BY public.likes.id;


--
-- Name: sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sessions (
    id bigint NOT NULL,
    discord_uid text NOT NULL,
    token_hash text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    last_used_at timestamp with time zone,
    ip_address inet,
    user_agent text
);


--
-- Name: sessions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.sessions_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: sessions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.sessions_id_seq OWNED BY public.sessions.id;


--
-- Name: share_links; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.share_links (
    id bigint NOT NULL,
    clip_id bigint NOT NULL,
    token text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: share_links_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.share_links_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: share_links_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.share_links_id_seq OWNED BY public.share_links.id;


--
-- Name: tags; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.tags (
    id bigint NOT NULL,
    label text NOT NULL,
    category text NOT NULL,
    text_color text NOT NULL,
    background_color text NOT NULL,
    CONSTRAINT tags_background_color_format CHECK ((background_color ~ '^#[0-9a-fA-F]{6}$'::text)),
    CONSTRAINT tags_category_allowed CHECK ((category = ANY (ARRAY['members'::text, 'games'::text, 'events'::text, 'other'::text]))),
    CONSTRAINT tags_label_not_blank CHECK ((btrim(label) <> ''::text)),
    CONSTRAINT tags_text_color_format CHECK ((text_color ~ '^#[0-9a-fA-F]{6}$'::text))
);


--
-- Name: tags_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.tags_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: tags_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.tags_id_seq OWNED BY public.tags.id;


--
-- Name: users; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.users (
    discord_uid text NOT NULL,
    username text NOT NULL,
    global_name text NOT NULL,
    avatar_hash text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    avatar_url text
);


--
-- Name: clip_views id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clip_views ALTER COLUMN id SET DEFAULT nextval('public.clip_views_id_seq'::regclass);


--
-- Name: clips id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clips ALTER COLUMN id SET DEFAULT nextval('public.clips_id_seq'::regclass);


--
-- Name: highlights id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.highlights ALTER COLUMN id SET DEFAULT nextval('public.highlights_id_seq'::regclass);


--
-- Name: likes id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.likes ALTER COLUMN id SET DEFAULT nextval('public.likes_id_seq'::regclass);


--
-- Name: sessions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions ALTER COLUMN id SET DEFAULT nextval('public.sessions_id_seq'::regclass);


--
-- Name: share_links id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.share_links ALTER COLUMN id SET DEFAULT nextval('public.share_links_id_seq'::regclass);


--
-- Name: tags id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tags ALTER COLUMN id SET DEFAULT nextval('public.tags_id_seq'::regclass);


--
-- Name: clip_views clip_views_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clip_views
    ADD CONSTRAINT clip_views_pkey PRIMARY KEY (id);


--
-- Name: clips clips_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clips
    ADD CONSTRAINT clips_pkey PRIMARY KEY (id);


--
-- Name: clips clips_public_id_unique; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clips
    ADD CONSTRAINT clips_public_id_unique UNIQUE (public_id);


--
-- Name: clips_tags clips_tags_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clips_tags
    ADD CONSTRAINT clips_tags_pkey PRIMARY KEY (clip_id, tag_id);


--
-- Name: highlights highlights_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.highlights
    ADD CONSTRAINT highlights_pkey PRIMARY KEY (id);


--
-- Name: likes likes_clip_id_discord_uid_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.likes
    ADD CONSTRAINT likes_clip_id_discord_uid_key UNIQUE (clip_id, discord_uid);


--
-- Name: likes likes_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.likes
    ADD CONSTRAINT likes_pkey PRIMARY KEY (id);


--
-- Name: sessions sessions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_pkey PRIMARY KEY (id);


--
-- Name: sessions sessions_token_hash_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_token_hash_key UNIQUE (token_hash);


--
-- Name: share_links share_links_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.share_links
    ADD CONSTRAINT share_links_pkey PRIMARY KEY (id);


--
-- Name: share_links share_links_token_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.share_links
    ADD CONSTRAINT share_links_token_key UNIQUE (token);


--
-- Name: tags tags_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tags
    ADD CONSTRAINT tags_pkey PRIMARY KEY (id);


--
-- Name: users users_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.users
    ADD CONSTRAINT users_pkey PRIMARY KEY (discord_uid);


--
-- Name: clip_views_clip_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX clip_views_clip_idx ON public.clip_views USING btree (clip_id);


--
-- Name: clip_views_time_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX clip_views_time_idx ON public.clip_views USING btree (viewed_at);


--
-- Name: clip_views_user_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX clip_views_user_idx ON public.clip_views USING btree (discord_uid);


--
-- Name: clips_clipped_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX clips_clipped_at_idx ON public.clips USING btree (clipped_at);


--
-- Name: clips_owner_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX clips_owner_idx ON public.clips USING btree (owner_discord_uid);


--
-- Name: clips_tags_tag_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX clips_tags_tag_idx ON public.clips_tags USING btree (tag_id);


--
-- Name: clips_uploaded_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX clips_uploaded_at_idx ON public.clips USING btree (uploaded_at);


--
-- Name: highlights_clip_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX highlights_clip_idx ON public.highlights USING btree (clip_id);


--
-- Name: likes_user_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX likes_user_idx ON public.likes USING btree (discord_uid);


--
-- Name: sessions_discord_uid_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_discord_uid_idx ON public.sessions USING btree (discord_uid);


--
-- Name: sessions_expires_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_expires_at_idx ON public.sessions USING btree (expires_at);


--
-- Name: share_links_clip_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX share_links_clip_idx ON public.share_links USING btree (clip_id);


--
-- Name: share_links_clip_uq; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX share_links_clip_uq ON public.share_links USING btree (clip_id);


--
-- Name: tags_category_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX tags_category_idx ON public.tags USING btree (category);


--
-- Name: tags_label_lower_uq; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX tags_label_lower_uq ON public.tags USING btree (lower(label));


--
-- Name: clip_views clip_views_clip_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clip_views
    ADD CONSTRAINT clip_views_clip_fk FOREIGN KEY (clip_id) REFERENCES public.clips(id) ON DELETE CASCADE;


--
-- Name: clip_views clip_views_user_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clip_views
    ADD CONSTRAINT clip_views_user_fk FOREIGN KEY (discord_uid) REFERENCES public.users(discord_uid) ON DELETE CASCADE;


--
-- Name: clips clips_owner_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clips
    ADD CONSTRAINT clips_owner_fk FOREIGN KEY (owner_discord_uid) REFERENCES public.users(discord_uid);


--
-- Name: clips_tags clips_tags_clip_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clips_tags
    ADD CONSTRAINT clips_tags_clip_fk FOREIGN KEY (clip_id) REFERENCES public.clips(id) ON DELETE CASCADE;


--
-- Name: clips_tags clips_tags_tag_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.clips_tags
    ADD CONSTRAINT clips_tags_tag_fk FOREIGN KEY (tag_id) REFERENCES public.tags(id) ON DELETE CASCADE;


--
-- Name: highlights highlights_clip_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.highlights
    ADD CONSTRAINT highlights_clip_fk FOREIGN KEY (clip_id) REFERENCES public.clips(id) ON DELETE CASCADE;


--
-- Name: likes likes_clip_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.likes
    ADD CONSTRAINT likes_clip_fk FOREIGN KEY (clip_id) REFERENCES public.clips(id) ON DELETE CASCADE;


--
-- Name: likes likes_user_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.likes
    ADD CONSTRAINT likes_user_fk FOREIGN KEY (discord_uid) REFERENCES public.users(discord_uid) ON DELETE CASCADE;


--
-- Name: sessions sessions_user_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_user_fk FOREIGN KEY (discord_uid) REFERENCES public.users(discord_uid) ON DELETE CASCADE;


--
-- Name: share_links share_links_clip_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.share_links
    ADD CONSTRAINT share_links_clip_fk FOREIGN KEY (clip_id) REFERENCES public.clips(id) ON DELETE CASCADE;


-- ============================================================================
-- Reporty z Discord bota, členové serveru a propojení tagů
-- (stejné jako deploy/migrations/2026-11-24_bot_autotag.sql)
-- ============================================================================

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


-- ============================================================================
-- Multi-POV (stejné jako deploy/migrations/2026-12-02_multipov.sql)
-- ============================================================================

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


-- ============================================================================
-- Megasearch: fuzzy hledání klipů (backend/megasearch.py)
-- (stejné jako deploy/migrations/2026-12-03_megasearch.sql)
-- ============================================================================
-- Azure: extenze nejdřív povol v parametru serveru `azure.extensions`.

-- Trigramy: podobnost textů, odolná vůči překlepům (word_similarity).
CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;
-- Odstranění diakritiky („Přestřelka“ → „Prestrelka“).
CREATE EXTENSION IF NOT EXISTS unaccent WITH SCHEMA public;

-- Normalizace textu pro hledání: bez diakritiky, malými písmeny.
-- unaccent() sama není IMMUTABLE (závisí na search_path), proto obal
-- s pevně daným slovníkem. IMMUTABLE umožní případný budoucí index.
CREATE FUNCTION public.cs_fold(text) RETURNS text
    LANGUAGE sql IMMUTABLE PARALLEL SAFE STRICT
    AS $$ SELECT lower(public.unaccent('public.unaccent'::regdictionary, $1)) $$;


--
-- PostgreSQL database dump complete
--

\unrestrict bi8SoK1dPEXcsRnEX6wrDBQkRvV8yRIp3akjaBbJyyv8niUswqVbWpO6UWalUCD

