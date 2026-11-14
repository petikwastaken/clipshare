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
        return jsonify({"error": "Uživatel neexistuje."}), 404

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
    Přidá uživatele do whitelistu podle Discord UID.
    Smí to jen admin nastavený v env proměnné ADMIN_UID.
    """
    # 1. Ověření, že přihlášený uživatel je admin
    client_token = request.cookies.get("relace")
    token_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()

    with config.pool.connection() as c:
        session = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (token_hash,),
        ).fetchone()
    if session is None:
        return jsonify({"error": "Session nebyla nalezena."}), 401

    if str(session["discord_uid"]) != config.ADMIN_UID:
        return jsonify({"error": "Tuto akci může provést jen admin."}), 403

    data = request.get_json(silent=True) or {}
    discord_uid = data.get("discord_uid")

    # 2. Validace discord_uid. Discord snowflake je číslo, v JSONu může přijít i jako int.
    if isinstance(discord_uid, int) and not isinstance(discord_uid, bool):
        discord_uid = str(discord_uid)

    if not isinstance(discord_uid, str) or not discord_uid.strip():
        return jsonify({"error": "Chybí povinný parametr: discord_uid"}), 400

    discord_uid = discord_uid.strip()

    if not discord_uid.isdigit() or len(discord_uid) > 32:
        return jsonify({"error": "discord_uid musí být číselné Discord ID."}), 400

    # 3. username i global_name jsou NOT NULL, proto tam zatím uložíme dočasný text.
    # Při prvním přihlášení je /callback přepíše skutečnými údaji z Discordu.
    try:
        with config.pool.connection() as c:
            user = c.execute("""
                INSERT INTO users (discord_uid, username, global_name)
                VALUES (%s, %s, %s)
                ON CONFLICT (discord_uid) DO UPDATE
                SET banned_at = NULL
                WHERE users.banned_at IS NOT NULL
                RETURNING discord_uid, username, global_name, avatar_hash
            """, (discord_uid, NEZNAMY_UZIVATEL, NEZNAMY_UZIVATEL)).fetchone()
        if user is None:
            return jsonify({"error": "Uživatel už existuje."}), 409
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
        return jsonify({"error": "Uživatel už existuje."}), 409

    except Exception:
        return jsonify({"error": "Uživatele se nepodařilo přidat."}), 500

@bp.route("/api/user/logouteverywhere", methods=["POST"])
@login_required
def logout_everywhere():
    """Odhlásí přihlášeného uživatele ze všech zařízení."""
    client_token = request.cookies.get("relace")
    token_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()

    with config.pool.connection() as c:
        # 1. Zjistíme UID přihlášeného uživatele ze session
        session = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (token_hash,),
        ).fetchone()

        if session is None:
            return jsonify({"error": "Session nebyla nalezena."}), 401

        discord_uid = str(session["discord_uid"])

        # 2. Smažeme všechny sessions tohoto uživatele
        deleted = c.execute(
            """
            DELETE FROM sessions
            WHERE discord_uid = %s
            RETURNING token_hash
            """,
            (discord_uid,),
        ).fetchall()

    # 3. Smažeme cookie i v tomto prohlížeči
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
    Vrátí seznam všech uživatelů.
    Dostupný je všem přihlášeným uživatelům.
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
    Zabanuje uživatele a okamžitě mu zruší všechny přihlášené sessions.
    Uživatel zmizí z GET /api/users, ale jeho klipy a ostatní data zůstanou.
    Akci může provést jen admin a nelze zabanovat ADMIN_UID.
    """
    # 1. Ověříme, že akci volá admin.
    client_token = request.cookies.get("relace")
    token_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()

    with config.pool.connection() as c:
        session = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (token_hash,),
        ).fetchone()

    if session is None:
        return jsonify({"error": "Session nebyla nalezena."}), 401

    if str(session["discord_uid"]) != config.ADMIN_UID:
        return jsonify({"error": "Tuto akci může provést jen admin."}), 403

    # 2. Načteme a zvalidujeme cílové Discord UID.
    data = request.get_json(silent=True) or {}
    discord_uid = data.get("discord_uid")

    if isinstance(discord_uid, int) and not isinstance(discord_uid, bool):
        discord_uid = str(discord_uid)

    if not isinstance(discord_uid, str) or not discord_uid.strip():
        return jsonify({"error": "Chybí povinný parametr: discord_uid"}), 400

    discord_uid = discord_uid.strip()

    if not discord_uid.isdigit() or len(discord_uid) > 32:
        return jsonify({"error": "discord_uid musí být číselné Discord ID."}), 400

    # 3. Admina samotného zabanovat nelze.
    if discord_uid == config.ADMIN_UID:
        return jsonify({"error": "Admina nelze zabanovat."}), 403

    # 4. Ban a smazání sessions provedeme v jedné transakci.
    with config.pool.connection() as c:
        target = c.execute(
            "SELECT discord_uid, banned_at FROM users WHERE discord_uid = %s",
            (discord_uid,),
        ).fetchone()

        if target is None:
            return jsonify({"error": "Uživatel neexistuje."}), 404

        # Pokud už je banovaný, jen pro jistotu smažeme případné sessions.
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

        # Nastavíme banned_at a tím ho vyřadíme z whitelistu i z loginu.
        c.execute(
            "UPDATE users SET banned_at = now() WHERE discord_uid = %s",
            (discord_uid,),
        )

        # Zrušíme všechny jeho existující sessions.
        deleted = c.execute(
            "DELETE FROM sessions WHERE discord_uid = %s RETURNING token_hash",
            (discord_uid,),
        ).fetchall()

    return jsonify({
        "message": "Uživatel byl zabanován.",
        "discord_uid": discord_uid,
        "revoked_sessions": len(deleted),
    }), 200