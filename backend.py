import os
from pathlib import Path
import requests
from dotenv import load_dotenv
from flask import Flask, redirect, request, jsonify, session
from flask_cors import CORS
import secrets

# ==============================================================================
# 1. KONFIGURACE A INICIALIZACE
# ==============================================================================

# Načtení proměnných prostředí z .env souboru ve stejné složce
SCRIPT_DIR: Path = Path(__file__).resolve().parent
load_dotenv(SCRIPT_DIR / ".env")

app = Flask(__name__)

# Klíč pro kryptografické podepisování Session Cookies (nutné pro session["user"])
app.secret_key = os.environ["FLASK_SECRET_KEY"]

# FRONTEND ADRESA: Kde běží tvůj statický web (např. přes python -m http.server 8000)
FRONTEND_URL = "http://127.0.0.1:8000"

# CONFIG CORS:
# - origins: Dovolí volání API pouze z adresy nášho Frontendu.
# - supports_credentials=True: DŮLEŽITÉ! Umožní prohlížeči sdílet Cookies/Session
#   mezi portem 8000 (FE) a 5000 (BE).
CORS(app, origins=[FRONTEND_URL], supports_credentials=True)

# Discord OAuth2 údaje z .env
CLIENT_ID = os.environ["DISCORD_CLIENT_ID"]
CLIENT_SECRET = os.environ["DISCORD_CLIENT_SECRET"]

# Kam Discord přesměruje uživatele po schválení přihlášení (musí odpovídat nastavení v Discord Portálu)
REDIRECT_URI = "http://127.0.0.1:5000/callback"

# Discord API endpointy
DISCORD_AUTHORIZE_URL = "https://discord.com/oauth2/authorize"
DISCORD_TOKEN_URL = "https://discord.com/api/oauth2/token"
DISCORD_USER_URL = "https://discord.com/api/users/@me"


# ==============================================================================
# 2. REST API ENDPOINTY PRO FRONTEND
# ==============================================================================

@app.route("/api/me", methods=["GET"])
def get_me():
    """
    Ověření stavu přihlášení uživatele.
    Frontend tento endpoint volá hned po načtení stránky.
    """
    user = session.get("user")
    
    # Pokud v session není uživatel, vrátíme HTTP 401 Unauthorized
    if not user:
        return jsonify({"authenticated": False}), 401
    
    # Uživatel je přihlášen, vrátíme jeho profil
    return jsonify({
        "authenticated": True,
        "user": user
    }), 200


@app.route("/logout", methods=["POST"])
def logout():
    """Smaže uživatelskou relaci (odhlásí uživatele)."""
    session.clear()
    return jsonify({"success": True}), 200


# ==============================================================================
# 3. DISCORD OAUTH2 FLOW (PŘESMĚROVÁNÍ)
# ==============================================================================

@app.route("/login", methods=["GET"])
def login():
    """
    KROK 1: Přesměrování na Discord.
    Uživatel klikne na FE na 'Přihlásit' -> zavolá se tento endpoint
    -> backend sestaví URL a přesměruje uživatele na přihlašovací stránku Discordu.
    """
    params = {
        "client_id": CLIENT_ID,
        "redirect_uri": REDIRECT_URI,
        "response_type": "code",
        "scope": "identify", # Žádáme pouze o základní identitu uživatele
    }

    # Sestavení finální URL s parametrama (https://discord.com/oauth2/authorize?client_id=...)
    prepared_request = requests.Request("GET", DISCORD_AUTHORIZE_URL, params=params).prepare()
    
    return redirect(prepared_request.url)


@app.route("/callback", methods=["GET"])
def callback():
    """
    KROK 2: Návrat z Discordu.
    Discord přesměruje uživatele zpět sem s dočasným kódem v URL (/callback?code=XYZ).
    Backend tento kód vymění za Access Token a získá data o uživateli.
    """
    code = request.args.get("code")
    if not code:
        return jsonify({"error": "Autorizační kód nebyl dodán."}), 400

    # --- A) Výměna 'code' za 'access_token' ---
    payload_token = {
        "client_id": CLIENT_ID,
        "client_secret": CLIENT_SECRET,
        "grant_type": "authorization_code",
        "code": code,
        "redirect_uri": REDIRECT_URI,
    }
    
    token_response = requests.post(DISCORD_TOKEN_URL, data=payload_token)
    if token_response.status_code != 200:
        return jsonify({"error": "Selhala výměna kódu za access token."}), 400

    access_token = token_response.json().get("access_token")

    # --- B) Získání profilu uživatele z Discord API ---
    headers = {"Authorization": f"Bearer {access_token}"}
    user_response = requests.get(DISCORD_USER_URL, headers=headers)
    
    if user_response.status_code != 200:
        return jsonify({"error": "Selhalo načtení uživatelského profilu z Discordu."}), 400

    discord_user = user_response.json()

    # --- C) Uložení potřebných dat do Flask Session (Cookie) ---
    session["user"] = {
        "id": discord_user["id"],
        "username": discord_user["username"],
        "avatar": discord_user.get("avatar"),
    }

    # --- D) Přesměrování zpět na FRONTEND ---
    # Po úspěšném přihlášení vrátíme uživatele z backendu zpět na vizuální stránku FE
    return redirect(FRONTEND_URL)


# ==============================================================================
# 4. SPUŠTĚNÍ APLIKACE
# ==============================================================================

if __name__ == "__main__":
    # Backend běží na portu 5000
    app.run(debug=True, port=5000)