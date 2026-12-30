import hashlib

from flask import Blueprint, current_app, jsonify, request
from psycopg.errors import UniqueViolation

import config
from auth_helpers import clear_session_cookie, discord_avatar_url, login_required

bp = Blueprint("users", __name__)
NEZNAMY_UZIVATEL = "Uživatel se ještě nepřihlásil"

@bp.route("/api/me", methods=["GET"])
@login_required
def get_me():
    """
    Checks if the user is logged in.
    The frontend calls this endpoint right after the page loads.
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

    discord_uid = str(session["discord_uid"])

    user_data = {
        "id": discord_uid,
        "username": user["username"],
        "global_name": user.get("global_name"),
        "avatar_url": discord_avatar_url(
            discord_uid,
            user.get("avatar_hash"),
        ),
        "is_admin": discord_uid == config.ADMIN_UID,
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
        return jsonify({"error": "user_not_found"}), 404

    return jsonify({
        "id": user["discord_uid"],
        "username": user["username"],
        "global_name": user.get("global_name"),
        "avatar_url": discord_avatar_url(user["discord_uid"], user.get("avatar_hash")),
    }), 200

@bp.route("/api/user", methods=["POST"])
@login_required
def create_user():
    """
    Adds a user to the whitelist by Discord UID.
    Only the admin set in the env variable ADMIN_UID can do it.
    """
    # 1. Check that the logged in user is the admin
    client_token = request.cookies.get("relace")
    token_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()

    with config.pool.connection() as c:
        session = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (token_hash,),
        ).fetchone()
    if session is None:
        return jsonify({"error": "unauthenticated"}), 401

    if str(session["discord_uid"]) != config.ADMIN_UID:
        return jsonify({"error": "admin_only"}), 403

    data = request.get_json(silent=True) or {}
    discord_uid = data.get("discord_uid")

    # 2. Validate discord_uid. A Discord snowflake is a number, in JSON it can come as an int too.
    if isinstance(discord_uid, int) and not isinstance(discord_uid, bool):
        discord_uid = str(discord_uid)

    if not isinstance(discord_uid, str) or not discord_uid.strip():
        return jsonify({"error": "invalid_discord_uid"}), 400

    discord_uid = discord_uid.strip()

    if not discord_uid.isdigit() or len(discord_uid) > 32:
        return jsonify({"error": "invalid_discord_uid"}), 400

    # 3. We don't know the name and avatar yet, /callback fills them in on the first login.
#    Until then username is NULL (= invited member).
    try:
        with config.pool.connection() as c:
            user = c.execute("""
                INSERT INTO users (discord_uid)
                VALUES (%s)
                ON CONFLICT (discord_uid) DO UPDATE
                SET banned_at = NULL
                WHERE users.banned_at IS NOT NULL
                RETURNING discord_uid, username, global_name, avatar_hash
            """, (discord_uid,)).fetchone()
        if user is None:
            return jsonify({"error": "user_exists"}), 409
        return jsonify({
            "message": "Uživatel byl přidán.",
            "user": {
                "id": user["discord_uid"],
                "username": user["username"],
                "global_name": user.get("global_name"),
                "avatar_url": discord_avatar_url(user["discord_uid"], user.get("avatar_hash")),
            },
        }), 201

    except UniqueViolation:
        return jsonify({"error": "user_exists"}), 409

    except Exception:
        return jsonify({"error": "internal_error"}), 500

@bp.route("/api/user/logouteverywhere", methods=["POST"])
@login_required
def logout_everywhere():
    """Logs the user out on all devices."""
    client_token = request.cookies.get("relace")
    token_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()

    with config.pool.connection() as c:
        # 1. Get the logged in user's UID from the session
        session = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (token_hash,),
        ).fetchone()

        if session is None:
            return jsonify({"error": "unauthenticated"}), 401

        discord_uid = str(session["discord_uid"])

        # 2. Delete all sessions of this user
        deleted = c.execute(
            """
            DELETE FROM sessions
            WHERE discord_uid = %s
            RETURNING token_hash
            """,
            (discord_uid,),
        ).fetchall()

    # 3. Delete the cookie in this browser too
    response = jsonify({
        "message": "Byli jste odhlášeni ze všech zařízení.",
        "discord_uid": discord_uid,
        "revoked_sessions": len(deleted),
    })
    clear_session_cookie(response)
    return response, 200

@bp.route("/api/users", methods=["GET"])
@login_required
def get_users():
    """
    Returns a list of all users.
    Every logged in user can use it.
    """
    with config.pool.connection() as c:
        users = c.execute("""
            SELECT discord_uid, username, global_name, avatar_hash
            FROM users WHERE banned_at IS NULL
            ORDER BY username, discord_uid
        """).fetchall()

    result = []
    for user in users:
        result.append({
            "id": user["discord_uid"],
            "username": user["username"],
            "global_name": user.get("global_name"),
            "avatar_url": discord_avatar_url(user["discord_uid"], user.get("avatar_hash")),
        })

    return jsonify(result), 200

@bp.route("/api/user/ban", methods=["POST"])
@login_required
def ban_user():
    """
    Bans a user and cancels all their sessions right away.
    The user disappears from GET /api/users, but their clips and other data stay.
    Only the admin can do it and ADMIN_UID can't be banned.
    """
    # 1. Check that the admin is calling this.
    client_token = request.cookies.get("relace")
    token_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()

    with config.pool.connection() as c:
        session = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (token_hash,),
        ).fetchone()

    if session is None:
        return jsonify({"error": "unauthenticated"}), 401

    if str(session["discord_uid"]) != config.ADMIN_UID:
        return jsonify({"error": "admin_only"}), 403

    # 2. Load and validate the target Discord UID.
    data = request.get_json(silent=True) or {}
    discord_uid = data.get("discord_uid")

    if isinstance(discord_uid, int) and not isinstance(discord_uid, bool):
        discord_uid = str(discord_uid)

    if not isinstance(discord_uid, str) or not discord_uid.strip():
        return jsonify({"error": "invalid_discord_uid"}), 400

    discord_uid = discord_uid.strip()

    if not discord_uid.isdigit() or len(discord_uid) > 32:
        return jsonify({"error": "invalid_discord_uid"}), 400

    # 3. The admin can't be banned.
    if discord_uid == config.ADMIN_UID:
        return jsonify({"error": "cannot_ban_admin"}), 403

    # 4. Ban and delete the sessions in one transaction.
    with config.pool.connection() as c:
        target = c.execute(
            "SELECT discord_uid, banned_at FROM users WHERE discord_uid = %s",
            (discord_uid,),
        ).fetchone()

        if target is None:
            return jsonify({"error": "user_not_found"}), 404

        # If they're already banned, just delete any leftover sessions to be sure.
        if target["banned_at"] is not None:
            deleted = c.execute(
                "DELETE FROM sessions WHERE discord_uid = %s RETURNING token_hash",
                (discord_uid,),
            ).fetchall()
            return jsonify({
                "message": "Uživatel už byl zabanován.",
                "discord_uid": discord_uid,
                "revoked_sessions": len(deleted),
            }), 200

        # Set banned_at, which removes them from the whitelist and from login.
        c.execute(
            "UPDATE users SET banned_at = now() WHERE discord_uid = %s",
            (discord_uid,),
        )

        # Cancel all their existing sessions.
        deleted = c.execute(
            "DELETE FROM sessions WHERE discord_uid = %s RETURNING token_hash",
            (discord_uid,),
        ).fetchall()

    return jsonify({
        "message": "Uživatel byl zabanován.",
        "discord_uid": discord_uid,
        "revoked_sessions": len(deleted),
    }), 200