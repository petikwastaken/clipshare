"""
Clipshare backend configuration.

This file is the entry point for the whole backend. It loads environment variables
from `.env`, sets the constants and initializes the clients (DB pool, S3/R2).

In `backend.py` you just write this at the top::

    import config

and then use `config.FRONTEND_URL`, `config.pool`, `config.s3_client`, etc.

Whenever you change `.env` you have to restart the backend, the configuration
is only loaded on startup.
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
# Loading .env
# ==============================================================================
# This has to come first so that all the variables below see the values from .env.
# `override=True` means .env overrides the system env variables.
# If some value looks "off", check what you have in .env.
SCRIPT_DIR: Path = Path(__file__).resolve().parent
load_dotenv(SCRIPT_DIR.parent / ".env", override=True)

# ==============================================================================
# Database
# ==============================================================================
# PostgreSQL connection string from .env.
# Used in backend.py through `config.pool` for all DB queries.
# Only change it when you change the database / credentials.
DATABASE_URL = os.environ["DATABASE_URL"]

# Connection pool for PostgreSQL.
# `min_size=1` saves memory, `max_size=10` is a safe maximum.
# `dict_row` means query results are dicts (`row["public_id"]`).
# backend.py uses `with config.pool.connection() as c:`.
pool = ConnectionPool(
    conninfo=DATABASE_URL,
    min_size=1,
    max_size=10,
    kwargs={"row_factory": dict_row}
)

# ==============================================================================
# URLs and redirects
# ==============================================================================
# FRONTEND_URL: Origin where the static frontend runs (landing page + SPA).
#   - Used in CORS (so the browser can call the API).
#   - Discord redirect after a successful login.
#   - Some error redirects.
# Change it when you change the frontend domain, e.g. from localhost to production.
FRONTEND_URL = os.getenv("FRONTEND_URL", "http://127.0.0.1:5000")

# REDIRECT_URI: The URL Discord calls back after the OAuth approval.
#   - Has to be registered in the Discord Developer Portal.
#   - Has to point to the backend route `/callback`.
#   - In .env it should be `https://api.clipshare.tech/callback` (production)
#     or `https://127.0.0.1:5000/callback` (local).
# Change it between local development and production.
REDIRECT_URI = os.getenv("REDIRECT_URI", "http://127.0.0.1:5000")

# COOKIE_SECURE: True = the browser only sends the login cookie over https.
# Turns on by itself when the backend runs on https (always in production).
COOKIE_SECURE = REDIRECT_URI.startswith("https://")

# PUBLIC_BASE_URL: Public origin of the backend API.
#   - Used to generate share links (`/s/<token>`) and presigned URLs.
#   - Production: `https://api.clipshare.tech`
#   - Local: `https://127.0.0.1:5000` or `http://127.0.0.1:5000`
# Change it when the backend runs on another domain.
PUBLIC_BASE_URL = os.environ.get("PUBLIC_BASE_URL", "http://127.0.0.1:5000").rstrip("/")

# SPA_REDIRECT_URL: Where we redirect the share/embed page and where we take
# placeholder images from.
#   - Usually the same as FRONTEND_URL, but it can differ.
#   - Used in the embed HTML and for DEFAULT_THUMBNAIL_URL / PRIVATE_PLACEHOLDER_URL.
# Change it when you change the domain the browser gets redirected to from share links.
SPA_REDIRECT_URL = os.environ.get("SPA_REDIRECT_URL", FRONTEND_URL).rstrip("/")

# Direct URL to the SPA file. Used in OAuth redirects.
SPA_PAGE_URL = f"{SPA_REDIRECT_URL}/spa.html"

# INSTANCE_NAME: Name of the group (e.g. the name of its Discord server).
# The Windows client shows it. Empty = every user names the group in the client.
INSTANCE_NAME = os.environ.get("INSTANCE_NAME", "")

# ==============================================================================
# Thumbnails / placeholder images
# ==============================================================================
# Fallback URL when the clip has no thumbnail of its own and is public.
# The image has to exist on the frontend as `frontend/default-thumbnail.jpg`.
DEFAULT_THUMBNAIL_URL = f"{SPA_REDIRECT_URL}/default-thumbnail.jpg"

# Fallback URL when the clip has no thumbnail and is private.
# The image has to exist on the frontend as `frontend/private-placeholder.jpg`.
PRIVATE_PLACEHOLDER_URL = f"{SPA_REDIRECT_URL}/private-placeholder.jpg"

# ==============================================================================
# Tags
# ==============================================================================
# Allowed tag categories. The backend validates that a new tag belongs to one of them.
# If you want to add a new category, add it here and to the FE dropdown.
ALLOWED_TAG_CATEGORIES = ["members", "games", "events", "other"]

# ==============================================================================
# CORS
# ==============================================================================
# List of origins that can call the API with cookies.
# `supports_credentials=True` means the browser sends the `relace` cookie.
# CORS with credentials can't be combined with `*`, so the exact origins have to be listed.
# Add a new port/domain here if the FE runs elsewhere (e.g. another local port).
ALLOWED_CORS_ORIGINS = [
    FRONTEND_URL,
    "https://127.0.0.1:8080",
    "https://localhost:8080",
    "http://127.0.0.1:8080",
    "http://localhost:8080",
]

# ==============================================================================
# Discord OAuth2 and Auth
# ==============================================================================
# Credentials for Discord OAuth2. Have to be in .env.
# Used in `/login` and `/callback`.
CLIENT_ID = os.environ["DISCORD_CLIENT_ID"]
CLIENT_SECRET = os.environ["DISCORD_CLIENT_SECRET"]

# ADMIN_UID: Discord UID of the user who can call admin endpoints.
# Used for example in `POST /api/user` (`users.py`) to add someone to the whitelist.
# Has to be in .env; without it admin endpoints crash when they access config.ADMIN_UID.
ADMIN_UID = os.environ["ADMIN_UID"]

# Discord API endpoints. These rarely change.
DISCORD_AUTHORIZE_URL = "https://discord.com/oauth2/authorize"
DISCORD_TOKEN_URL = "https://discord.com/api/oauth2/token"
DISCORD_USER_URL = "https://discord.com/api/users/@me"

# How long the login cookie `relace` is valid (in hours).
# Used in `login_required` and when creating a session.
# Change it if you want people to stay logged in shorter / longer.
SESSION_DELKA_HODIN = 72
# ==============================================================================
# Embed (share links)
# ==============================================================================
# How long the presigned URL for the share stream/thumbnail is valid (in seconds).
# Default 604800 = 7 days.
# Change it when you want share links to be valid longer / shorter.
PRESIGN_TTL = int(os.environ.get("EMBED_PRESIGN_TTL", "604800"))

# Discord embed colors (for a public / private clip).
# Change it when you want another color in the link preview on Discord.
EMBED_ACCENT_COLOR_PUBLIC = int(os.environ.get("EMBED_ACCENT_COLOR_PUBLIC", "0xF2EA00"), 0)
EMBED_ACCENT_COLOR_PRIVATE = int(os.environ.get("EMBED_ACCENT_COLOR_PRIVATE", "0xF2EA00"), 0)

# Timezone for the clip time in the Discord embed ("Klipnuto 21.11.26 v 18:30").
# Discord renders the embed, so it can't be converted for each viewer like on the web
# (there the browser converts it by itself). Change it when the backend serves a group elsewhere.
# Timezone names: https://en.wikipedia.org/wiki/List_of_tz_database_time_zones
EMBED_TIMEZONE = ZoneInfo(os.environ.get("EMBED_TIMEZONE", "Europe/Prague"))

# ==============================================================================
# S3 / B2 Backblaze / Cloudflare R2
# ==============================================================================
# Access keys for the S3 bucket. Have to be in .env.
S3_ENDPOINT = os.environ["S3_ENDPOINT"]
S3_ACCESS_KEY = os.environ["S3_ACCESS_KEY"]
S3_SECRET_KEY = os.environ["S3_SECRET_KEY"]
S3_BUCKET = os.environ["S3_BUCKET"]
S3_REGION=os.environ.get("S3_REGION", "auto")


# Special config for R2: force the AWS v4 signature,
# presigned URLs need it to work properly.
r2_config = Config(
    signature_version="s3v4",
    retries={"max_attempts": 3}
)

# Client for S3/R2. backend.py uses `config.s3_client`.
s3_client = boto3.client(
    "s3",
    endpoint_url=S3_ENDPOINT,
    aws_access_key_id=S3_ACCESS_KEY,
    aws_secret_access_key=S3_SECRET_KEY,
    region_name=S3_REGION,
    config=r2_config
)

# ==============================================================================
# Discord bot (the bot/ folder)
# ==============================================================================
# SHA-256 hash of the bot's key. The bot sends the key in the `Authorization: Bearer ...` header,
# the backend compares its hash with this value (see `bot_required`).
# Both the key and the hash are generated by `python3 bot/make_token.py`: the key goes to bot/.env,
# the hash here to the backend's .env. Empty = bot turned off, /bot/... endpoints return 401.
BOT_API_TOKEN_HASH = os.environ.get("BOT_API_TOKEN_HASH", "").strip().lower()

# Kinds of links between a tag and something outside Clipshare (table tag_links).
#   category:    tag category the link can belong to
#   one_per_tag: the tag can have at most one link of this kind
#                (a person's tag belongs to one person; a game tag can have
#                more games, e.g. CS:GO and CS2)
# New kind = a new line here + a check of the ID format in tags.py (clean_external_id).
TAG_LINK_KINDS = {
    "user":      {"category": "members", "one_per_tag": True},   # person's Discord ID
    "game":      {"category": "games",   "one_per_tag": False},  # game ID on Discord
    "game_name": {"category": "games",   "one_per_tag": False},  # game name in lowercase
}

# ==============================================================================
# Auto-tagging (autotag.py)
# ==============================================================================
# Games that auto-tagging ignores (they run in the background, nobody is really playing them).
# Matches by the Discord game ID ("id") or by name, case doesn't matter ("name").
# Filling in one of them is enough.
AUTOTAG_IGNORED_GAMES = [
    {"id": None, "name": "Wallpaper Engine"},
]

# Colors of tags created by auto-tagging (same as the default colors on the web).
AUTOTAG_TAG_COLORS = {
    "members": {"text": "#ffffff", "background": "#6a3eff"},
    "games": {"text": "#ffffff", "background": "#1d4ed8"},
}

# ==============================================================================
# Multi-POV (moments.py)
# ==============================================================================
# Extra time when looking for candidates (seconds on each side). A candidate is a clip
# whose time (clipped_at - length ... clipped_at) overlaps with the clip when
# both ranges are extended by this much. Clocks in computers aren't exact.
# Too many nonsense candidates -> lower it. Real candidates missing -> raise it.
MOMENT_CANDIDATE_WINDOW_SEC = 60

# Clips in a moment don't have to overlap, but the gap between them can be at most
# this many seconds (based on the offsets from the editor and the trim of the clips).
MOMENT_MAX_GAP_SEC = 20

# Most clips in one moment (the browser can't handle more videos at once anyway).
MOMENT_MAX_CLIPS = 12