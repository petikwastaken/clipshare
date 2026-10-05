from asyncio import print_call_graph
from pathlib import Path
import os

import requests
from dotenv import load_dotenv
from flask import Flask, redirect, request, session, render_template, CORS


# --------------------------------------------------
# ZÁKLADNÍ NASTAVENÍ
# --------------------------------------------------

CORS(app, origins=["http://127.0.0.1"]) # cors pro local
# Najdeme složku, ve které je tento soubor -
SCRIPT_DIR: Path = Path(__file__).resolve().parent

# Načteme citlivé hodnoty z .env
load_dotenv(SCRIPT_DIR / ".env")


app = Flask(__name__)

# Flask používá SECRET_KEY pro podepisování session.
app.secret_key = os.environ["FLASK_SECRET_KEY"]


# Discord OAuth2 údaje
CLIENT_ID = os.environ["DISCORD_CLIENT_ID"] # ID aplikace
CLIENT_SECRET = os.environ["DISCORD_CLIENT_SECRET"] # Token aplikace

REDIRECT_URI = "http://127.0.0.1:5000/callback" 


# Discord endpointy
DISCORD_AUTHORIZE_URL = "https://discord.com/oauth2/authorize"
DISCORD_TOKEN_URL = "https://discord.com/api/oauth2/token"
DISCORD_USER_URL = "https://discord.com/api/users/@me"


# --------------------------------------------------
# DOMOVSKÁ STRÁNKA
# --------------------------------------------------

@app.route("/")
def index():

    # Pokud máme v session uživatele,
    # znamená to, že je přihlášen.
    user = session.get("user")

    return render_template(
        "index.html",
        user=user
    )


# --------------------------------------------------
# LOGIN
# --------------------------------------------------

@app.route("/login")
def login():

    # Přesměrujeme uživatele na Discord.
    #
    # scope=identify znamená:
    # "chci základní informace o Discord účtu"

    params = {
        "client_id": CLIENT_ID,
        "redirect_uri": REDIRECT_URI,
        "response_type": "code",
        "scope": "identify",
    }

    response = requests.Request(
        "GET",
        DISCORD_AUTHORIZE_URL,
        params=params
    ).prepare()

    return redirect(response.url)


# --------------------------------------------------
# CALLBACK
# --------------------------------------------------

@app.route("/callback")
def callback():

    # Discord nám po přihlášení pošle:
    #
    # /callback?code=ABC123

    code = request.args.get("code")

    if not code:
        return "Chybí OAuth2 code.", 400


    # --------------------------------------------------
    # VÝMĚNA CODE ZA ACCESS TOKEN
    # --------------------------------------------------

    data = {
        "client_id": CLIENT_ID,
        "client_secret": CLIENT_SECRET,
        "grant_type": "authorization_code",
        "code": code,
        "redirect_uri": REDIRECT_URI,
    }

    token_response = requests.post(
        DISCORD_TOKEN_URL,
        data=data
    )

    if token_response.status_code != 200:
        return "Nepodařilo se získat access token.", 400

    token_data = token_response.json()

    access_token = token_data["access_token"]


    # --------------------------------------------------
    # ZÍSKÁNÍ INFORMACÍ O UŽIVATELI
    # --------------------------------------------------

    headers = {
        "Authorization": f"Bearer {access_token}"
    }

    user_response = requests.get(
        DISCORD_USER_URL,
        headers=headers
    )

    if user_response.status_code != 200:
        return "Nepodařilo se získat informace o uživateli.", 400

    user = user_response.json()
    print(user)

    # --------------------------------------------------
    # ULOŽENÍ UŽIVATELE DO SESSION
    # --------------------------------------------------

    session["user"] = {
        "id": user["id"],
        "username": user["username"],
        "avatar": user.get("avatar"),
    }

    return redirect("/")


# --------------------------------------------------
# LOGOUT
# --------------------------------------------------

@app.route("/logout")
def logout():

    # Smažeme session.
    session.clear()

    return redirect("/")


# --------------------------------------------------
# SPUŠTĚNÍ
# --------------------------------------------------

if __name__ == "__main__":
    app.run(debug=True)