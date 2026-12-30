"""
Clipshare bot configuration.

Everything is loaded from `bot/.env` (next to this file). The bot doesn't depend
on the backend and can run on a completely different server, so it has its own `.env`.
There's a template in `.env.example`. In the other files you just write::

    import config

and then use `config.DISCORD_BOT_TOKEN`, `config.BACKEND_URL` etc.

After changing `.env` you have to restart the bot, the configuration is only read on startup.
"""

import os
from pathlib import Path

from dotenv import load_dotenv

# ==============================================================================
# Loading .env
# ==============================================================================
SCRIPT_DIR: Path = Path(__file__).resolve().parent
load_dotenv(SCRIPT_DIR / ".env", override=True)


def required(name: str) -> str:
    """Returns a required value from .env. When it's missing or empty, the bot
    won't start and says what to fill in (instead of some confusing error later)."""
    value = os.environ.get(name, "").strip()
    if not value:
        raise SystemExit(f"V bot/.env chybí {name}. Vzor je v bot/.env.example.")
    return value

# ==============================================================================
# Discord
# ==============================================================================
# Bot token from the Developer Portal (Applications -> your application -> Bot -> Reset Token).
# It's not the same thing as the Client Secret for logging in on the web!
DISCORD_BOT_TOKEN = required("DISCORD_BOT_TOKEN")

# ID of the server the bot watches. It ignores other servers.
# The /clipshare command is registered on this server too. On a single server
# it shows up right away, a global registration takes Discord up to an hour.
DISCORD_GUILD_ID = int(required("DISCORD_GUILD_ID"))

# ==============================================================================
# Backend
# ==============================================================================
# Where the bot sends reports. The bot calls the backend over the internet, same as a browser.
#   - production:         https://api.clipshare.tech
#   - local development:  https://127.0.0.1:5000
BACKEND_URL = os.environ.get("BOT_BACKEND_URL", "https://api.clipshare.tech").rstrip("/")

# The bot's secret key. Works like a password: the bot sends it in the
# `Authorization: Bearer ...` header and the backend checks that it matches. The backend
# only keeps its SHA-256 hash (same as with user logins), not the key itself.
# Generate it once with this command (prints the key and the hash for the backend):
#   python3 make_token.py
BOT_API_TOKEN = required("BOT_API_TOKEN")

# Test mode (BOT_DEV_MODE=1), only for local development. Allows:
#   - backend over plain http://
#   - self-signed certificate (the local backend has its own cert.pem)
# Leave it off in production: the bot then only sends the key over verified HTTPS.
DEV_MODE = os.environ.get("BOT_DEV_MODE", "0") == "1"

# Safety check: outside test mode the bot won't even start when the backend address
# isn't https://. Otherwise the key would travel unencrypted and anyone
# on the way could read it.
if not DEV_MODE and not BACKEND_URL.startswith("https://"):
    raise SystemExit(
        f"BOT_BACKEND_URL musí začínat https:// (je {BACKEND_URL!r}). "
        "Pro lokální vývoj nastav BOT_DEV_MODE=1."
    )

# ==============================================================================
# Behavior
# ==============================================================================
# Minimum time between two reports of the same voice channel (in seconds).
REPORT_INTERVAL_SECONDS = 15

# How often the bot sends the state of all channels again, even when nothing changed
# (in minutes). Fixes reports that got lost. The backend can treat data older
# than about twice this as invalid (the bot probably isn't running).
RESYNC_MINUTES = 5

# Link the bot shows in the /clipshare command.
CLIPSHARE_URL = os.environ.get("CLIPSHARE_URL", "https://clipshare.tech").rstrip("/")
