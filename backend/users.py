import hashlib

from flask import Blueprint, jsonify, request

import config
from auth_helpers import discord_avatar_url, login_required

bp = Blueprint("users", __name__)


@bp.route("/api/me", methods=["GET"])
@login_required
def get_me():
    """
    Ověření stavu přihlášení uživatele.
    Frontend tento endpoint volá hned po načtení stránky.
    """

    client_token = request.cookies.get("relace")
    token_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()
    with config.pool.connection() as c:
        session = c.execute(
            "SELECT * FROM sessions WHERE token_hash = %s",
            (token_hash,),
        ).fetchone()
        user = c.execute(
            "SELECT * FROM users WHERE discord_uid = %s",
            (session["discord_uid"],),
        ).fetchone()

    user_data = {
        "id": session["discord_uid"],
        "username": user["username"],
        "global_name": user.get("global_name"),
        "avatar_url": discord_avatar_url(session["discord_uid"], user.get("avatar_hash")),
    }

    return jsonify({
        "authenticated": True,
        "user": user_data,
    }), 200


@bp.route("/api/user/<discord_uid>", methods=["GET"])
@login_required
def get_user_by_uid(discord_uid):
    with config.pool.connection() as c:
        user = c.execute(
            """
            SELECT discord_uid, username, global_name, avatar_hash
            FROM users
            WHERE discord_uid = %s
            """,
            (discord_uid,),
        ).fetchone()

    if user is None:
        return jsonify({"error": "Uživatel neexistuje."}), 404

    return jsonify({
        "id": user["discord_uid"],
        "username": user["username"],
        "global_name": user.get("global_name"),
        "avatar_url": discord_avatar_url(user["discord_uid"], user.get("avatar_hash")),
    }), 200
