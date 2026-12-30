"""
Endpoints for the Discord bot (the bot/ folder).

The bot is the only one allowed to send data here. It's recognized by the key in the
`Authorization: Bearer ...` header (see `bot_required` in auth_helpers.py).
Web users can't call these endpoints (they don't have the bot's key)
and the bot never calls the user /api/... endpoints.

Endpoints:
  POST /bot/reportactivity   state of voice channels -> table activity_reports
  POST /bot/members          list of server members -> table discord_members

The JSON is described in bot/README.md.
"""
from flask import Blueprint, jsonify, request
from psycopg.types.json import Jsonb

import config
from auth_helpers import bot_required

bp = Blueprint("activity", __name__)

# Limits against absurdly large data (we trust the bot, but a bug
# in it must not fill up the database).
MAX_USERS = 1000          # people in voice in one report
MAX_GAMES = 10            # games per person
MAX_MEMBERS = 25000       # server members
MAX_TEXT = 400            # length of a game name, person's name etc.

# Avatars can only point to Discord's CDN. The frontend shows them
# in <img>, so a random address must not get through here.
AVATAR_URL_PREFIX = "https://cdn.discordapp.com/"


def is_discord_id(value) -> bool:
    """A Discord ID is a number sent as text, e.g. "123456789012345678"."""
    return isinstance(value, str) and value.isascii() and value.isdigit() and len(value) <= 20

def is_short_text(value) -> bool:
    return isinstance(value, str) and 0 < len(value) <= MAX_TEXT


def clean_game(game):
    """Checks one game {"id": "..." | None, "name": "..."}. Returns it, or None."""
    if not isinstance(game, dict):
        return None
    game_id = game.get("id")
    if game_id is not None and not is_discord_id(game_id):
        return None
    if not is_short_text(game.get("name")):
        return None
    return {"id": game_id, "name": game["name"]}


def clean_voice_user(user):
    """Checks one person from the report. Returns a new dict with only the known
    fields (so nothing extra gets into the DB), or None when it's wrong."""
    if not isinstance(user, dict):
        return None
    if not is_discord_id(user.get("discord_uid")) or not is_discord_id(user.get("channel_id")):
        return None
    if not isinstance(user.get("muted"), bool) or not isinstance(user.get("deafened"), bool):
        return None

    games = user.get("games")
    if not isinstance(games, list) or len(games) > MAX_GAMES:
        return None
    cleaned_games = [clean_game(game) for game in games]
    if None in cleaned_games:
        return None

    return {
        "discord_uid": user["discord_uid"],
        "channel_id": user["channel_id"],
        "muted": user["muted"],
        "deafened": user["deafened"],
        "games": cleaned_games,
    }


@bp.route("/bot/reportactivity", methods=["POST"])
@bot_required
def report_activity():
    """Saves the state of all voice channels (who is where, mic, deafen, games).

    Each report is the whole state of the server, not just a change. The database fills in
    the time (`reported_at DEFAULT now()`) and deletes old reports (5 days)
    by itself with a trigger, so a single INSERT is enough here.
    """
    data = request.get_json(silent=True)
    if not isinstance(data, dict):
        return jsonify({"error": "invalid_json"}), 400

    # 1. Check the list of people
    users = data.get("users")
    if not isinstance(users, list) or len(users) > MAX_USERS:
        return jsonify({"error": "invalid_users"}), 400

    cleaned_users = [clean_voice_user(user) for user in users]
    if None in cleaned_users:
        return jsonify({"error": "invalid_users"}), 400

    # 2. Save it (Jsonb = psycopg sends the dict as PostgreSQL jsonb)
    with config.pool.connection() as c:
        c.execute(
            "INSERT INTO activity_reports (data) VALUES (%s)",
            (Jsonb({"users": cleaned_users}),),
        )

    return jsonify({"ok": True}), 200


@bp.route("/bot/members", methods=["POST"])
@bot_required
def members_update():
    """Overwrites the list of Discord server members (the bot always sends the whole list).

    Delete and insert run in one transaction: whoever is reading the list right now
    (e.g. an open tag dialog) sees either the old or the new one, never an empty one.
    """
    data = request.get_json(silent=True)
    if not isinstance(data, dict):
        return jsonify({"error": "invalid_json"}), 400

    # 1. Check the member list
    members = data.get("members")
    if not isinstance(members, list) or len(members) > MAX_MEMBERS:
        return jsonify({"error": "invalid_members"}), 400

    rows = []
    for member in members:
        if (
            not isinstance(member, dict)
            or not is_discord_id(member.get("discord_uid"))
            or not is_short_text(member.get("username"))
            or not is_short_text(member.get("nickname"))
            or not isinstance(member.get("avatar_url"), str)
            or not member["avatar_url"].startswith(AVATAR_URL_PREFIX)
            or len(member["avatar_url"]) > 500
        ):
            return jsonify({"error": "invalid_members"}), 400
        rows.append((member["discord_uid"], member["username"], member["nickname"], member["avatar_url"]))

    # 2. Overwrite the table in one transaction (`with ... as c` commits both
    #    at once at the end, on an error nothing happens). ON CONFLICT: if the bot sent
    #    someone twice, it won't crash on it.
    with config.pool.connection() as c:
        c.execute("DELETE FROM discord_members")
        with c.cursor() as cursor:
            cursor.executemany(
                """
                INSERT INTO discord_members (discord_uid, username, nickname, avatar_url)
                VALUES (%s, %s, %s, %s)
                ON CONFLICT (discord_uid) DO UPDATE
                SET username = EXCLUDED.username,
                    nickname = EXCLUDED.nickname,
                    avatar_url = EXCLUDED.avatar_url
                """,
                rows,
            )

    return jsonify({"ok": True, "members": len(rows)}), 200

@bp.route("/bot/stats", methods=["GET"])
@bot_required
def stats():
    """Stats for the /clipshare command in Discord: how many clips Clipshare has."""
    with config.pool.connection() as c:
        row = c.execute("SELECT count(*) AS clips FROM clips").fetchone()

    return jsonify({"clips": row["clips"]}), 200