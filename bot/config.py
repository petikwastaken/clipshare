"""
Konfigurace Clipshare bota.

Všechno se načítá z `bot/.env` (vedle tohohle souboru). Bot je na backendu
nezávislý a může běžet na úplně jiném serveru, proto má vlastní `.env`.
Vzor je v `.env.example`. V ostatních souborech stačí::

    import config

a pak používat `config.DISCORD_BOT_TOKEN`, `config.BACKEND_URL` atd.

Po změně `.env` musíš bota restartovat — konfigurace se čte jen při startu.
"""

import os
from pathlib import Path

from dotenv import load_dotenv

# ==============================================================================
# Načtení .env
# ==============================================================================
SCRIPT_DIR: Path = Path(__file__).resolve().parent
load_dotenv(SCRIPT_DIR / ".env", override=True)


def required(name: str) -> str:
    """Vrátí povinnou hodnotu z .env. Když chybí nebo je prázdná, bot se
    nespustí a řekne, co doplnit (místo nesrozumitelné chyby později)."""
    value = os.environ.get(name, "").strip()
    if not value:
        raise SystemExit(f"V bot/.env chybí {name}. Vzor je v bot/.env.example.")
    return value

# ==============================================================================
# Discord
# ==============================================================================
# Token bota z Developer Portalu (Applications → tvoje aplikace → Bot → Reset Token).
# Je to jiný údaj než Client Secret pro přihlášení na webu!
DISCORD_BOT_TOKEN = required("DISCORD_BOT_TOKEN")

# ID serveru, který bot sleduje. Ostatní servery ignoruje.
# Zároveň se na tenhle server registruje příkaz /clipshare — na jednom serveru
# se objeví hned, kdežto globální registrace trvá Discordu až hodinu.
DISCORD_GUILD_ID = int(required("DISCORD_GUILD_ID"))

# ==============================================================================
# Backend
# ==============================================================================
# Kam bot posílá reporty. Bot volá backend přes internet, stejně jako prohlížeč.
#   - produkce:       https://api.clipshare.tech
#   - lokální vývoj:  https://127.0.0.1:5000
BACKEND_URL = os.environ.get("BOT_BACKEND_URL", "https://api.clipshare.tech").rstrip("/")

# Tajný klíč bota. Funguje jako heslo: bot ho posílá v hlavičce
# `Authorization: Bearer …` a backend ověří, že sedí. Backend u sebe drží
# jen jeho SHA-256 otisk (stejně jako u přihlášení uživatelů), ne klíč samotný.
# Vygeneruj ho jednou příkazem (vypíše klíč i otisk pro backend):
#   python3 make_token.py
BOT_API_TOKEN = required("BOT_API_TOKEN")

# Testovací režim (BOT_DEV_MODE=1) jen pro lokální vývoj. Povolí:
#   - backend přes obyčejné http://
#   - self-signed certifikát (lokální backend má vlastní cert.pem)
# V produkci ho nech vypnutý: bot pak klíč pošle jen přes ověřené HTTPS.
DEV_MODE = os.environ.get("BOT_DEV_MODE", "0") == "1"

# Pojistka: mimo testovací režim bot vůbec nenastartuje, když adresa backendu
# není https://. Klíč by jinak cestou letěl nešifrovaně a kdokoliv
# po cestě by si ho mohl přečíst.
if not DEV_MODE and not BACKEND_URL.startswith("https://"):
    raise SystemExit(
        f"BOT_BACKEND_URL musí začínat https:// (je {BACKEND_URL!r}). "
        "Pro lokální vývoj nastav BOT_DEV_MODE=1."
    )

# ==============================================================================
# Chování
# ==============================================================================
# Minimální rozestup mezi dvěma reporty téhož hlasového kanálu (v sekundách).
REPORT_INTERVAL_SECONDS = 15

# Jak často bot pošle stav všech kanálů znovu, i když se nic nezměnilo
# (v minutách). Opraví reporty, které se ztratily. Backend může data starší
# než zhruba dvojnásobek považovat za neplatná (bot asi neběží).
RESYNC_MINUTES = 5

# Odkaz, který bot ukáže v příkazu /clipshare.
CLIPSHARE_URL = os.environ.get("CLIPSHARE_URL", "https://clipshare.tech").rstrip("/")
