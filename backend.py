import os
from pathlib import Path
import requests
from dotenv import load_dotenv
from flask import Flask, redirect, request, jsonify
from flask_cors import CORS
import secrets
from psycopg_pool import ConnectionPool
from psycopg.rows import dict_row
import atexit
from datetime import datetime, timedelta, timezone
# ==============================================================================
# 1. KONFIGURACE A INICIALIZACE
# ==============================================================================

# Načtení proměnných prostředí z .env souboru ve stejné složce
SCRIPT_DIR: Path = Path(__file__).resolve().parent
load_dotenv(SCRIPT_DIR / ".env")

app = Flask(__name__)
app.config.update(
    SESSION_COOKIE_SAMESITE='Lax', # Dovolí předat cookie po přesměrování z Discordu
    SESSION_COOKIE_HTTPONLY=True,
)
# URL do DB s user:pass
DATABASE_URL = os.environ["DATABASE_URL"]
pool = ConnectionPool(
    conninfo=DATABASE_URL,
    min_size=1,       # Šetří paměť na Azure (drží jen jedno trvalé spojení)
    max_size=10,      # Bezpečný strop, který nikdy nepřekročí limity databáze
    kwargs={"row_factory": dict_row}  # Výsledky budou rovnou jako čitelné slovníky (dict)
)
atexit.register(pool.close) # po ukonceni/crashi BE se ukonci veskere pripojeni k DB


# FRONTEND ADRESA: Kde běží tvůj statický web (např. přes python -m http.server 8000)
FRONTEND_URL = "http://127.0.0.1:8000"
# Kam Discord přesměruje uživatele po schválení přihlášení (musí odpovídat nastavení v Discord Portálu)
REDIRECT_URI = "http://127.0.0.1:5000/callback"


# CONFIG CORS:
# - origins: Dovolí volání API pouze z adresy nášho Frontendu.
# - supports_credentials=True: DŮLEŽITÉ! Umožní prohlížeči sdílet Cookies/Session
#   mezi portem 8000 (FE) a 5000 (BE).
CORS(app, origins=[FRONTEND_URL], supports_credentials=True)

# Discord OAuth2 údaje z .env
CLIENT_ID = os.environ["DISCORD_CLIENT_ID"]
CLIENT_SECRET = os.environ["DISCORD_CLIENT_SECRET"]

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

    client_token = request.cookies.get("relace")
    print(f"Klientuv cookie je: {client_token}")
    # Pokud v session není uživatel, vrátíme HTTP 401 Unauthorized
    
    with pool.connection() as c:
        user = c.execute("SELECT * FROM sessions WHERE token_hash = %s", (client_token,)).fetchone()
    if not user: # pokud uzivatel neni prihlasek tak 401 UNAUTHORIZED
        response = jsonify({"authenticated": False})
        response.delete_cookie("relace")
        return response, 401

    with pool.connection() as c:
        username = c.execute("SELECT * FROM users WHERE discord_uid = %s", (user["discord_uid"],)).fetchone()

    user = {
        "id": user["discord_uid"],        # ID z Discordu (např. string "123456789")
        "username": username["username"]    # Jméno uživatele
    }
    
    # Uživatel je přihlášen, vrátíme jeho profil
    return jsonify({
        "authenticated": True,
        "user": user
    }), 200


@app.route("/logout", methods=["POST"])
def logout():
    """Smaže uživatelskou relaci (odhlásí uživatele)."""
    user = request.cookies.get("relace")
    with pool.connection() as c:
        c.execute("DELETE FROM sessions WHERE token_hash = %s", (user,))
       
    # Přímo na ní smažeme cookie a rovnou vrátíme (status 200 je automaticky)
    response = jsonify({"success": True})
    response.delete_cookie("relace")
    return response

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
    print(discord_user)
    # --- C) Vygenerování tokenu a uložení na BE ---
    token = secrets.token_urlsafe(32)
    # Vypočítá aktuální čas + 24 hodin (v UTC zóně)
    vypocitany_exp_cas = datetime.now(timezone.utc) + timedelta(hours=24)
    with pool.connection() as c:
        c.execute(
        "INSERT INTO sessions (discord_uid, token_hash, created_at, expires_at) VALUES (%s, %s, %s, %s)",
        (discord_user["id"], token, datetime.now(timezone.utc),vypocitany_exp_cas)
    )
    # --- D) Vytvoření Response objektu a nastavení čisté cookie ---
    response = redirect(FRONTEND_URL)
    response.set_cookie(
        key="relace",
        value=token,
        httponly=True,   # Ochrana před XSS
        samesite="Lax",  # Projde po redirectu z Discordu
        secure=False,    # V produkci s HTTPS změň na True
        max_age=86400    # 24 hodin
    )

    return response


# ==============================================================================
# 4. SPUŠTĚNÍ APLIKACE
# ==============================================================================

if __name__ == "__main__":
    # Backend běží na portu 5000
    app.run(debug=True, port=5000)