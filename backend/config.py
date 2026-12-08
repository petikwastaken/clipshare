"""
Konfigurace Clipshare backendu.

Tento soubor je vstupní bránou pro celý backend. Načte proměnné prostředí
z `.env`, nastaví konstanty a inicializuje klienty (DB pool, S3/R2).

V `backend.py` stačí nahoře napsat::

    import config

a pak používat `config.FRONTEND_URL`, `config.pool`, `config.s3_client`, atd.

Kdykoliv změníš `.env`, musíš restartovat backend — konfigurace se načítá
pouze při startu.
"""

import os
from pathlib import Path
from zoneinfo import ZoneInfo

from dotenv import load_dotenv
from psycopg_pool import ConnectionPool
from psycopg.rows import dict_row
import boto3
from botocore.config import Config

# ==============================================================================
# Načtení .env
# ==============================================================================
# Tohle musí být jako první, aby všechny proměnné níže viděly hodnoty z .env.
# `override=True` znamená, že .env přebije systémové env proměnné.
# Pokud ti nějaká hodnota „nehraje“, zkontroluj, co máš v .env.
SCRIPT_DIR: Path = Path(__file__).resolve().parent
load_dotenv(SCRIPT_DIR.parent / ".env", override=True)

# ==============================================================================
# Databáze
# ==============================================================================
# PostgreSQL connection string z .env.
# Používá se v backend.py přes `config.pool` pro všechny DB dotazy.
# Změň jen když měníš databázi / credentials.
DATABASE_URL = os.environ["DATABASE_URL"]

# Connection pool pro PostgreSQL.
# `min_size=1` šetří paměť, `max_size=10` je bezpečný strop.
# `dict_row` znamená, že výsledky dotazů jsou slovníky (`row["public_id"]`).
# backend.py používá `with config.pool.connection() as c:`.
pool = ConnectionPool(
    conninfo=DATABASE_URL,
    min_size=1,
    max_size=10,
    kwargs={"row_factory": dict_row}
)

# ==============================================================================
# URL adresy a redirecty
# ==============================================================================
# FRONTEND_URL: Origin kde běží statický frontend (landing page + SPA).
#   - Používá se v CORS (aby prohlížeč mohl volat API).
#   - Discord redirect po úspěšném loginu.
#   - Některé chybové redirecty.
# Změň když měníš doménu frontendu, např. z localhost na produkci.
FRONTEND_URL = os.getenv("FRONTEND_URL", "http://127.0.0.1:5000")

# REDIRECT_URI: URL kterou Discord volá zpět po OAuth schválení.
#   - Musí být registrovaná v Discord Developer Portal.
#   - Musí směřovat na backendovou route `/callback`.
#   - V .env by měla být `https://api.clipshare.tech/callback` (produkce)
#     nebo `https://127.0.0.1:5000/callback` (lokálně).
# Změň mezi lokálním vývojem a produkcí.
REDIRECT_URI = os.getenv("REDIRECT_URI", "http://127.0.0.1:5000")

# PUBLIC_BASE_URL: Veřejný origin API backendu.
#   - Používá se pro generování share odkazů (`/s/<token>`) a presigned URL.
#   - Produkce: `https://api.clipshare.tech`
#   - Lokálně: `https://127.0.0.1:5000` nebo `http://127.0.0.1:5000`
# Změň když backend běží na jiné doméně.
PUBLIC_BASE_URL = os.environ.get("PUBLIC_BASE_URL", "http://127.0.0.1:5000").rstrip("/")

# SPA_REDIRECT_URL: Kam redirectujeme share/embed stránku a odkud bereme
# placeholder obrázky.
#   - Obvykle stejné jako FRONTEND_URL, ale může být jiné.
#   - Používá se v embed HTML a pro DEFAULT_THUMBNAIL_URL / PRIVATE_PLACEHOLDER_URL.
# Změň když měníš doménu, na kterou se prohlížeč přesměrovává z share odkazů.
SPA_REDIRECT_URL = os.environ.get("SPA_REDIRECT_URL", FRONTEND_URL).rstrip("/")

# Přímá URL na SPA soubor. Používá se v OAuth redirectech.
SPA_PAGE_URL = f"{SPA_REDIRECT_URL}/spa.html"

# ==============================================================================
# Thumbnaily / placeholder obrázky
# ==============================================================================
# Fallback URL když klip nemá vlastní thumbnail a je veřejný.
# Obrázek musí existovat na frontendu jako `frontend/default-thumbnail.jpg`.
DEFAULT_THUMBNAIL_URL = f"{SPA_REDIRECT_URL}/default-thumbnail.jpg"

# Fallback URL když klip nemá thumbnail a je soukromý.
# Obrázek musí existovat na frontendu jako `frontend/private-placeholder.jpg`.
PRIVATE_PLACEHOLDER_URL = f"{SPA_REDIRECT_URL}/private-placeholder.jpg"

# ==============================================================================
# Tagy
# ==============================================================================
# Povolené kategorie tagů. Backend validuje, že nový tag patří do jedné z nich.
# Pokud chceš přidat novou kategorii, přidej ji sem a do FE dropdownu.
ALLOWED_TAG_CATEGORIES = ["members", "games", "events", "other"]

# ==============================================================================
# CORS
# ==============================================================================
# Seznam originů, které smějí volat API s cookies.
# `supports_credentials=True` znamená, že prohlížeč posílá cookie `relace`.
# CORS s credentials nejde kombinovat s `*`, proto je nutné uvádět konkrétní originy.
# Přidej sem nový port/doménu, pokud FE běží jinde (např. jiný lokální port).
ALLOWED_CORS_ORIGINS = [
    FRONTEND_URL,
    "https://clipshare.tech",
    "https://www.clipshare.tech",
    "https://127.0.0.1:8080",
    "https://localhost:8080",
    "http://127.0.0.1:8080",
    "http://localhost:8080",
]

# ==============================================================================
# Discord OAuth2 a Auth
# ==============================================================================
# Credentials pro Discord OAuth2. Musí být v .env.
# Používá se v `/login` a `/callback`.
CLIENT_ID = os.environ["DISCORD_CLIENT_ID"]
CLIENT_SECRET = os.environ["DISCORD_CLIENT_SECRET"]

# ADMIN_UID: Discord UID uživatele, který smí volat admin endpointy.
# Používá se např. v `POST /api/user` (`users.py`) pro přidání do whitelistu.
# Musí být v .env; bez něj admin endpointy spadnou při přístupu k config.ADMIN_UID.
ADMIN_UID = os.environ["ADMIN_UID"]

# Discord API endpointy. Tyhle se mění jen výjimečně.
DISCORD_AUTHORIZE_URL = "https://discord.com/oauth2/authorize"
DISCORD_TOKEN_URL = "https://discord.com/api/oauth2/token"
DISCORD_USER_URL = "https://discord.com/api/users/@me"

# Jak dlouho platí přihlašovací cookie `relace` (v hodinách).
# Používá se v `login_required` a při vytváření session.
# Změň, pokud chceš kratší / delší dobu přihlášení.
SESSION_DELKA_HODIN = 72
# ==============================================================================
# Embed (share odkazy)
# ==============================================================================
# Jak dlouho platí presigned URL pro share stream/thumbnail (v sekundách).
# Default 604800 = 7 dní.
# Změň když chceš delší / kratší platnost share odkazů.
PRESIGN_TTL = int(os.environ.get("EMBED_PRESIGN_TTL", "604800"))

# Barvy Discord embedu (pro veřejný / soukromý klip).
# Změň když chceš jinou barvu v náhledu odkazu na Discordu.
EMBED_ACCENT_COLOR_PUBLIC = int(os.environ.get("EMBED_ACCENT_COLOR_PUBLIC", "0xF2EA00"), 0)
EMBED_ACCENT_COLOR_PRIVATE = int(os.environ.get("EMBED_ACCENT_COLOR_PRIVATE", "0xF2EA00"), 0)

# Časové pásmo pro čas klipnutí v Discord embedu („Klipnuto 21.11.26 v 18:30“).
# Embed vykresluje Discord, takže ho nejde přepočítat podle diváka jako na webu
# (tam si čas přepočítá prohlížeč sám). Změň, když backend slouží partě jinde.
# Názvy pásem: https://en.wikipedia.org/wiki/List_of_tz_database_time_zones
EMBED_TIMEZONE = ZoneInfo(os.environ.get("EMBED_TIMEZONE", "Europe/Prague"))

# ==============================================================================
# S3 / Cloudflare R2
# ==============================================================================
# Přístupové údaje k R2 bucketu. Musí být v .env.
S3_ENDPOINT = os.environ["R2_ENDPOINT"]
S3_ACCESS_KEY = os.environ["R2_ACCESS_KEY"]
S3_SECRET_KEY = os.environ["R2_SECRET_KEY"]
S3_BUCKET = os.environ["R2_BUCKET"]
S3_REGION=os.environ.get("S3_REGION", "auto")

# Speciální konfigurace pro R2: vynucení AWS v4 signatury,
# která je potřeba pro správné fungování presigned URL.
r2_config = Config(
    signature_version="s3v4",
    retries={"max_attempts": 3}
)

# Klient pro S3/R2. backend.py používá `config.s3_client`.
s3_client = boto3.client(
    "s3",
    endpoint_url=S3_ENDPOINT,
    aws_access_key_id=S3_ACCESS_KEY,
    aws_secret_access_key=S3_SECRET_KEY,
    region_name=S3_REGION,
    config=r2_config
)

# ==============================================================================
# Discord bot (složka bot/)
# ==============================================================================
# SHA-256 otisk klíče bota. Bot posílá klíč v hlavičce `Authorization: Bearer …`,
# backend porovná jeho otisk s touhle hodnotou (viz `bot_required`).
# Klíč i otisk vygeneruje `python3 bot/make_token.py`: klíč patří do bot/.env,
# otisk sem do .env backendu. Prázdné = bot vypnutý, /bot/… endpointy vrací 401.
BOT_API_TOKEN_HASH = os.environ.get("BOT_API_TOKEN_HASH", "").strip().lower()

# Druhy propojení tagu s věcí mimo Clipshare (tabulka tag_links).
#   category:    kategorie tagu, ke které propojení smí patřit
#   one_per_tag: tag smí mít nejvýš jedno propojení tohohle druhu
#                (tag člověka patří jednomu člověku; game tag může mít
#                víc her, např. CS:GO i CS2)
# Nový druh = nový řádek tady + kontrola tvaru ID v tags.py (clean_external_id).
TAG_LINK_KINDS = {
    "user":      {"category": "members", "one_per_tag": True},   # Discord ID člověka
    "game":      {"category": "games",   "one_per_tag": False},  # ID hry na Discordu
    "game_name": {"category": "games",   "one_per_tag": False},  # název hry malými písmeny
}

# ==============================================================================
# Auto-tagging (autotag.py)
# ==============================================================================
# Hry, které auto-tagging ignoruje (běží na pozadí, nejde o hraní).
# Shoda podle ID hry na Discordu ("id") nebo podle názvu bez ohledu na
# velikost písmen ("name"). Stačí vyplnit jedno z nich.
AUTOTAG_IGNORED_GAMES = [
    {"id": None, "name": "Wallpaper Engine"},
]

# Barvy tagů, které auto-tagging vytvoří (stejné jako výchozí barvy na webu).
AUTOTAG_TAG_COLORS = {
    "members": {"text": "#ffffff", "background": "#6a3eff"},
    "games": {"text": "#ffffff", "background": "#1d4ed8"},
}

# ==============================================================================
# Multi-POV (moments.py)
# ==============================================================================
# Rezerva při hledání kandidátů (sekundy na každou stranu). Kandidát je klip,
# jehož čas (clipped_at − délka … clipped_at) se s klipem překrývá, když se
# oba úseky roztáhnou o tuhle rezervu. Hodiny v počítačích nejdou přesně.
# Moc nesmyslných kandidátů → sniž. Chybí skutečné kandidáty → zvyš.
MOMENT_CANDIDATE_WINDOW_SEC = 60

# Při uložení momentu se musí každý klip s aspoň jedním dalším překrývat
# aspoň o tolik sekund (podle posunů z editoru a ořezu klipů).
MOMENT_MIN_OVERLAP_SEC = 1

# Nejvíc klipů v jednom momentu (víc videí naráz prohlížeč stejně neutáhne).
MOMENT_MAX_CLIPS = 12