-- ============================================================================
-- Clipshare – schéma databáze (kopie produkční DB)
-- ============================================================================
-- Jen pro novou prázdnou DB:  psql "$DATABASE_URL" -f deploy/initdb/schema.sql
-- Existující DB se mění migracemi v deploy/migrations/.
--
-- Soubor má odpovídat aktuálnímu stavu produkce. Po každé migraci ho
-- vygeneruj znovu z produkce (jen schéma, bez dat, vlastníků a práv):
--   pg_dump "$DATABASE_URL" --schema-only --no-owner --no-privileges > deploy/initdb/schema.sql
-- a vrať tuhle hlavičku.
--
-- Azure Database for PostgreSQL: extenze pg_trgm a unaccent musí být povolené
-- v parametru serveru `azure.extensions`, jinak CREATE EXTENSION selže.
-- Poslední export: 2026-12-04 (PostgreSQL 18.6).

--
-- PostgreSQL database dump
--

\restrict smYt8fefqEngJP8zbohQrWXIIGm6mnsrsh1vbdk0opNdf0CArQWtFXzkhk18IH7

-- Dumped from database version 18.6
-- Dumped by pg_dump version 18.7 (Debian 18.7-1.pgdg13+5)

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


--
-- Name: pg_trgm; Type: EXTENSION; Schema: -; Owner: -
--

CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;


--
-- Name: EXTENSION pg_trgm; Type: COMMENT; Schema: -; Owner: -
--

COMMENT ON EXTENSION pg_trgm IS 'text similarity measurement and index searching based on trigrams';


--
-- Name: unaccent; Type: EXTENSION; Schema: -; Owner: -
--

CREATE EXTENSION IF NOT EXISTS unaccent WITH SCHEMA public;


--
-- Name: EXTENSION unaccent; Type: COMMENT; Schema: -; Owner: -
--

COMMENT ON EXTENSION unaccent IS 'text search dictionary that removes accents';


--
-- Name: activity_reports_delete_old(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.activity_reports_delete_old() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    DELETE FROM public.activity_reports WHERE reported_at < now() - interval '5 days';
    RETURN NULL;
END
$$;


--
-- Name: cs_fold(text); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.cs_fold(text) RETURNS text
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    AS $_$ SELECT lower(public.unaccent('public.unaccent'::regdictionary, $1)) $_$;


SET default_tablespace = '';

SET default_table_access_method = heap;

--
-- Name: activity_reports; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.activity_reports (
    id bigint NOT NULL,
    reported_at timestamp with time zone DEFAULT now() NOT NULL,
    data jsonb NOT NULL
);


--
-- Name: activity_reports_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.activity_reports ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.activity_reports_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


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
    size_bytes bigint,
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
-- Name: discord_members; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.discord_members (
    discord_uid text NOT NULL,
    username text NOT NULL,
    nickname text NOT NULL,
    avatar_url text NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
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
-- Name: moment_clips; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.moment_clips (
    clip_id bigint NOT NULL,
    moment_id bigint NOT NULL,
    offset_sec double precision NOT NULL,
    volume integer DEFAULT 100 NOT NULL,
    CONSTRAINT moment_clips_volume_check CHECK (((volume >= 0) AND (volume <= 100)))
);


--
-- Name: moment_dismissed; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.moment_dismissed (
    clip_id bigint NOT NULL,
    candidate_id bigint NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT moment_dismissed_not_self CHECK ((clip_id <> candidate_id))
);


--
-- Name: moments; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.moments (
    id bigint NOT NULL,
    audio_marks jsonb DEFAULT '[]'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: moments_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.moments ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.moments_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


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
-- Name: tag_links; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.tag_links (
    id bigint NOT NULL,
    tag_id bigint NOT NULL,
    kind text NOT NULL,
    external_id text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: tag_links_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.tag_links ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.tag_links_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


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
    username text,
    global_name text,
    avatar_hash text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    banned_at timestamp(6) with time zone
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
-- Name: activity_reports activity_reports_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.activity_reports
    ADD CONSTRAINT activity_reports_pkey PRIMARY KEY (id);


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
-- Name: discord_members discord_members_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.discord_members
    ADD CONSTRAINT discord_members_pkey PRIMARY KEY (discord_uid);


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
-- Name: moment_clips moment_clips_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.moment_clips
    ADD CONSTRAINT moment_clips_pkey PRIMARY KEY (clip_id);


--
-- Name: moment_dismissed moment_dismissed_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.moment_dismissed
    ADD CONSTRAINT moment_dismissed_pkey PRIMARY KEY (clip_id, candidate_id);


--
-- Name: moments moments_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.moments
    ADD CONSTRAINT moments_pkey PRIMARY KEY (id);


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
-- Name: tag_links tag_links_kind_external_id_uq; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tag_links
    ADD CONSTRAINT tag_links_kind_external_id_uq UNIQUE (kind, external_id);


--
-- Name: tag_links tag_links_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tag_links
    ADD CONSTRAINT tag_links_pkey PRIMARY KEY (id);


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
-- Name: activity_reports_reported_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX activity_reports_reported_at_idx ON public.activity_reports USING btree (reported_at);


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
-- Name: moment_clips_moment_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX moment_clips_moment_idx ON public.moment_clips USING btree (moment_id);


--
-- Name: moment_dismissed_candidate_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX moment_dismissed_candidate_idx ON public.moment_dismissed USING btree (candidate_id);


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
-- Name: tag_links_tag_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX tag_links_tag_idx ON public.tag_links USING btree (tag_id);


--
-- Name: tags_category_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX tags_category_idx ON public.tags USING btree (category);


--
-- Name: tags_label_lower_uq; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX tags_label_lower_uq ON public.tags USING btree (lower(label));


--
-- Name: activity_reports activity_reports_cleanup; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER activity_reports_cleanup AFTER INSERT ON public.activity_reports FOR EACH STATEMENT EXECUTE FUNCTION public.activity_reports_delete_old();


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
-- Name: moment_clips moment_clips_clip_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.moment_clips
    ADD CONSTRAINT moment_clips_clip_id_fkey FOREIGN KEY (clip_id) REFERENCES public.clips(id) ON DELETE RESTRICT;


--
-- Name: moment_clips moment_clips_moment_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.moment_clips
    ADD CONSTRAINT moment_clips_moment_id_fkey FOREIGN KEY (moment_id) REFERENCES public.moments(id) ON DELETE CASCADE;


--
-- Name: moment_dismissed moment_dismissed_candidate_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.moment_dismissed
    ADD CONSTRAINT moment_dismissed_candidate_id_fkey FOREIGN KEY (candidate_id) REFERENCES public.clips(id) ON DELETE CASCADE;


--
-- Name: moment_dismissed moment_dismissed_clip_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.moment_dismissed
    ADD CONSTRAINT moment_dismissed_clip_id_fkey FOREIGN KEY (clip_id) REFERENCES public.clips(id) ON DELETE CASCADE;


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


--
-- Name: tag_links tag_links_tag_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tag_links
    ADD CONSTRAINT tag_links_tag_id_fkey FOREIGN KEY (tag_id) REFERENCES public.tags(id) ON DELETE CASCADE;


--
-- PostgreSQL database dump complete
--

\unrestrict smYt8fefqEngJP8zbohQrWXIIGm6mnsrsh1vbdk0opNdf0CArQWtFXzkhk18IH7

