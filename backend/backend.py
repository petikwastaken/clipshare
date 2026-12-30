import atexit
import hashlib
import secrets
import html
import re
from datetime import datetime, timedelta, timezone

import requests
from flask import Flask, jsonify, redirect, request
from flask_cors import CORS
import ssl

import autotag
import clips
import bot
import config
import health
import megasearch
import moments
import shares
import tags
import thumbnails
import uploads
import users
from auth_helpers import clear_session_cookie, discord_avatar_url, login_required

atexit.register(config.pool.close)

app = Flask(__name__)
app.config.update(
    SESSION_COOKIE_SAMESITE="Lax",
    SESSION_COOKIE_HTTPONLY=True,
)

CORS(app, origins=config.ALLOWED_CORS_ORIGINS, supports_credentials=True)

for blueprint in (
    autotag.bp,
    users.bp,
    clips.bp,
    megasearch.bp,
    moments.bp,
    bot.bp,
    uploads.bp,
    tags.bp,
    shares.bp,
    thumbnails.bp,
    health.bp,
):
    app.register_blueprint(blueprint)


@app.route("/logout", methods=["POST"])
@login_required
def logout():
    """Deletes the user's session (logs the user out)."""
    session = request.cookies.get("relace")
    with config.pool.connection() as c:
        session_hash = hashlib.sha256(session.encode("utf-8")).hexdigest()
        c.execute("DELETE FROM sessions WHERE token_hash = %s", (session_hash,))

    response = jsonify({"success": True})
    clear_session_cookie(response)
    return response

# Desktop client: port of its server on 127.0.0.1 and its random secret (see /login and /callback).
DESKTOP_STATE = re.compile(r"d\.(\d{4,5})\.([A-Za-z0-9_-]{16,64})")


def read_desktop_state(state):
    """Returns (port, secret) of the desktop client, or None when the login is from the web."""
    match = DESKTOP_STATE.fullmatch(state)
    if match is None:
        return None
    port = int(match.group(1))
    if port < 1024 or port > 65535:
        return None
    return port, match.group(2)


@app.route("/login", methods=["GET"])
def login():
    """
    STEP 1: Redirect to Discord.
    The user clicks 'Log in' on the FE -> this endpoint gets called
    -> the backend builds the URL and redirects the user to Discord's login page.
    """
    params = {
        "client_id": config.CLIENT_ID,
        "redirect_uri": config.REDIRECT_URI,
        "response_type": "code",
        "scope": "identify",
    }
    # state is a secret text. Discord returns it to /callback unchanged, so we know
    # that the login really started here and nobody sent the user a fake link.
    # Desktop client: ?desktop=<port>&state=<secret>, the client checks the secret by itself.
    desktop_state = f"d.{request.args.get('desktop', '')}.{request.args.get('state', '')}"
    is_desktop = read_desktop_state(desktop_state) is not None
    if is_desktop:
        params["state"] = desktop_state
    else:
        params["state"] = secrets.token_urlsafe(32)

    prepared_request = requests.Request(
        "GET",
        config.DISCORD_AUTHORIZE_URL,
        params=params,
    ).prepare()

    response = redirect(prepared_request.url)
    # Web: we save the secret in a cookie for 10 minutes and /callback compares it.
    if not is_desktop:
        response.set_cookie(
            key="login_state",
            value=params["state"],
            httponly=True,
            samesite="Lax",
            secure=config.COOKIE_SECURE,
            max_age=600,
        )
    return response


@app.route("/callback", methods=["GET", "POST"])
def callback():
    # GET takes code from the query, POST from the JSON body.
    is_activity = False
    if request.method == "POST":
        data = request.get_json(silent=True) or {}
        code = data.get("code")
        is_activity = True
    else:
        code = request.args.get("code")

    # On an error GET redirects to the FE, POST returns a JSON error.
    def callback_error(error_code, status_code):
        if request.method == "POST":
            return jsonify({"error": error_code}), status_code
        return redirect(f"{config.SPA_PAGE_URL}?error={error_code}", code=302)

    if not code:
        return callback_error("missing_code", 400)

    # Check the secret from /login. The Activity (POST) doesn't go through /login, so it has none.
    desktop = None
    if request.method == "GET":
        state = request.args.get("state", "")
        desktop = read_desktop_state(state)
        if desktop is None and (state == "" or state != request.cookies.get("login_state")):
            return callback_error("invalid_state", 400)

    # --- A) Exchange code for access_token ---
    payload_token = {
        "client_id": config.CLIENT_ID,
        "client_secret": config.CLIENT_SECRET,
        "grant_type": "authorization_code",
        "code": code,
    }
    # Web OAuth sends redirect_uri, the Activity token exchange doesn't.
    if request.method == "GET":
        payload_token["redirect_uri"] = config.REDIRECT_URI

    # timeout = when Discord doesn't answer in 10 seconds, we stop waiting.
    try:
        token_response = requests.post(config.DISCORD_TOKEN_URL, data=payload_token, timeout=10)
    except requests.RequestException:
        app.logger.exception("Discord neodpověděl při výměně kódu.")
        return callback_error("token_exchange", 502)
    if token_response.status_code != 200:
        return callback_error("token_exchange", 502)

    access_token = token_response.json().get("access_token")

    # --- B) Get the user's profile from the Discord API ---
    headers = {"Authorization": f"Bearer {access_token}"}
    try:
        user_response = requests.get(config.DISCORD_USER_URL, headers=headers, timeout=10)
    except requests.RequestException:
        app.logger.exception("Discord neodpověděl při načítání profilu.")
        return callback_error("profile", 502)

    if user_response.status_code != 200:
        return callback_error("profile", 502)

    discord_user = user_response.json()

    with config.pool.connection() as c:
        if not c.execute(
            "SELECT discord_uid FROM users WHERE discord_uid=%s  AND banned_at IS NULL",
            (discord_user["id"],),
        ).fetchone():
            return callback_error("not_allowed", 403)

    avatar_hash = discord_user.get("avatar")

    with config.pool.connection() as c:
        c.execute(
            """
            INSERT INTO users (discord_uid, username, global_name, avatar_hash)
            VALUES (%s, %s, %s, %s)
            ON CONFLICT (discord_uid) DO UPDATE SET
                username = EXCLUDED.username,
                global_name = EXCLUDED.global_name,
                avatar_hash = EXCLUDED.avatar_hash
            """,
            (
                discord_user["id"],
                discord_user.get("username"),
                discord_user.get("global_name"),
                avatar_hash,
            ),
        )

    # --- C) Generate the token and save it on the BE ---
    new_token = secrets.token_urlsafe(32)
    new_token_hashed = hashlib.sha256(new_token.encode("utf-8")).hexdigest()
    vypocitany_exp_cas = datetime.now(timezone.utc) + timedelta(
        hours=config.SESSION_DELKA_HODIN
    )
    with config.pool.connection() as c:
        c.execute(
            "INSERT INTO sessions (discord_uid, token_hash, created_at, expires_at, last_used_at, ip_address, user_agent) VALUES (%s, %s, %s, %s, %s, %s, %s)",
            (
                discord_user["id"],
                new_token_hashed,
                datetime.now(timezone.utc),
                vypocitany_exp_cas,
                datetime.now(timezone.utc),
                request.remote_addr,
                request.headers.get("User-Agent"),
            ),
        )

    # --- D) Create the Response object and set the cookie ---
    # GET redirects to the FE, POST returns JSON with the logged in user.
    # Desktop client: no cookie, the client gets the key through a form on 127.0.0.1.
    if desktop:
        port, client_state = desktop
        page = f"""<!doctype html><meta charset="utf-8"><title>Clipshare</title>
        <form method="post" action="http://127.0.0.1:{port}/callback">
        <input type="hidden" name="token" value="{html.escape(new_token)}">
        <input type="hidden" name="state" value="{html.escape(client_state)}">
        <noscript><button>Dokončit přihlášení v aplikaci</button></noscript>
        </form>
        <script>document.forms[0].submit()</script>"""
        return page, 200, {"Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store", "Referrer-Policy": "no-referrer"}

    if request.method == "POST":
        response = jsonify({
            "authenticated": True,
            "user": {
                "id": discord_user["id"],
                "username": discord_user.get("username"),
                "global_name": discord_user.get("global_name"),
                "avatar_url": discord_avatar_url(discord_user["id"], avatar_hash),
            },
        })
    else:
        response = redirect(config.SPA_PAGE_URL)
    # Discord Activity (POST /callback) runs in an iframe on {client_id}.discordsays.com
    # inside discord.com -> the cookie has to be SameSite=None; Secure; Partitioned,
    # otherwise the browser won't save it (it throws away SameSite=None without Secure).
    response.set_cookie(
        key="relace",
        value=new_token,
        httponly=True,
        samesite="None" if is_activity else "Lax",
        secure=is_activity or config.COOKIE_SECURE,
        partitioned=is_activity,
        max_age=config.SESSION_DELKA_HODIN * 60 * 60,
    )
    # The secret from /login did its job, we don't need it anymore.
    if not is_activity:
        response.delete_cookie(key="login_state", samesite="Lax", httponly=True, secure=config.COOKIE_SECURE)

    return response


if __name__ == "__main__":
    print("\n")
    print("░█▀▀░█░░░▀█▀░█▀█░█▀▀░█░█░█▀█░█▀▄░█▀▀")
    print("░█░░░█░░░░█░░█▀▀░▀▀█░█▀█░█▀█░█▀▄░█▀▀")
    print("░▀▀▀░▀▀▀░▀▀▀░▀░░░▀▀▀░▀░▀░▀░▀░▀░▀░▀▀▀")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain('cert.pem', 'key.pem')
    app.run(
    debug=True,
    host='127.0.0.1',
    ssl_context=context,
    threaded=True,
    port=8080
    )