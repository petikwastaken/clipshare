import hashlib
from datetime import datetime, timedelta, timezone
from functools import wraps
import hmac

from flask import jsonify, request

import config


def clear_session_cookie(response):
    """Deletes both variants of the `relace` cookie.

    The web has the cookie with SameSite=Lax, Discord Activity with SameSite=None; Secure; Partitioned.
    The browser keeps them as two different cookies and only deletes the one whose
    attributes match (mainly Partitioned), so we send both deletions.
    """
    response.delete_cookie(key="relace", path="/", samesite="Lax", httponly=True, secure=config.COOKIE_SECURE)
    response.delete_cookie(key="relace", path="/", samesite="None", httponly=True, secure=True, partitioned=True)


def discord_avatar_url(discord_uid, avatar_hash):
    if avatar_hash:
        return f"https://cdn.discordapp.com/avatars/{discord_uid}/{avatar_hash}.png?size=256"
    index = (int(discord_uid) >> 22) % 6
    return f"https://cdn.discordapp.com/embed/avatars/{index}.png"


def login_required(f):
    @wraps(f)
    def decorated_function(*args, **kwargs):
        client_token = request.cookies.get("relace")
        termination = False
        session_hash = None
        new_expires = datetime.now(timezone.utc) + timedelta(hours=config.SESSION_DELKA_HODIN)

        if client_token:
            session_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()
            with config.pool.connection() as c:
                user = c.execute(
                    "SELECT * FROM sessions WHERE token_hash = %s",
                    (session_hash,),
                ).fetchone()

            if user:
                if datetime.fromisoformat(str(user["expires_at"])) < datetime.now(timezone.utc):
                    termination = True
                else:
                    with config.pool.connection() as c:
                        c.execute(
                            "UPDATE sessions SET last_used_at = %s, expires_at = %s WHERE token_hash = %s",
                            (datetime.now(timezone.utc), new_expires, session_hash),
                        )
            else:
                termination = True
        else:
            termination = True

        if termination:
            if session_hash is not None:
                with config.pool.connection() as c:
                    c.execute("DELETE FROM sessions WHERE token_hash = %s", (session_hash,))
            response = jsonify({"authenticated": False})
            clear_session_cookie(response)
            return response, 401

        return f(*args, **kwargs)

    return decorated_function

def bot_required(f):
    """Only lets through requests from the Discord bot (the bot/ folder).

    The bot sends `Authorization: Bearer <BOT_API_TOKEN>` in the header. The backend
    doesn't have the key itself, only its SHA-256 hash (`BOT_API_TOKEN_HASH` in .env),
    same as with user sessions. If someone stole the backend's .env,
    they wouldn't get the bot's key from it.
    """
    @wraps(f)
    def decorated_function(*args, **kwargs):
        # Without a hash in .env the bot is turned off: reject everything.
        if not config.BOT_API_TOKEN_HASH:
            return jsonify({"error": "unauthenticated"}), 401
        header = request.headers.get("Authorization", "")
        if not header.startswith("Bearer "):
            return jsonify({"error": "unauthenticated"}), 401
        token = header.removeprefix("Bearer ")
        token_hash = hashlib.sha256(token.encode("utf-8")).hexdigest()

        # compare_digest instead of ==: the comparison always takes the same time,
        # so the key can't be guessed from how long the response takes.
        if not hmac.compare_digest(token_hash, config.BOT_API_TOKEN_HASH):
            return jsonify({"error": "unauthenticated"}), 401
        return f(*args, **kwargs)

    return decorated_function