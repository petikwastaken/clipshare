"""
Endpointy pro Discord bota (složka bot/).

Bot je jediný, kdo sem smí posílat data. Pozná se klíčem v hlavičce
`Authorization: Bearer …` (viz `bot_required` v auth_helpers.py).
Uživatelé z webu tyhle endpointy volat nemůžou (klíč bota nemají)
a bot zase nikdy nevolá uživatelské /api/… endpointy.

Endpointy:
  POST /bot/reportactivity   stav hlasových kanálů → tabulka activity_reports
  POST /bot/members          seznam členů serveru → tabulka discord_members

Popis JSONu je v bot/README.md.
"""
from flask import Blueprint, jsonify, request
from psycopg.types.json import Jsonb

import config
from auth_helpers import bot_required

bp = Blueprint("activity", __name__)

# Pojistky proti nesmyslně velkým datům (bot je důvěryhodný, ale chyba
# v botovi nesmí zaplnit databázi).
MAX_USERS = 1000          # lidí ve voicu v jednom reportu
MAX_GAMES = 10            # her u jednoho člověka
MAX_MEMBERS = 25000       # členů serveru
MAX_TEXT = 400            # délka názvu hry, jména apod.

# Profilovky smí mířit jen na CDN Discordu. Frontend je zobrazuje
# v <img>, takže tam nesmí projít libovolná adresa.
AVATAR_URL_PREFIX = "https://cdn.discordapp.com/"


def is_discord_id(value) -> bool:
    """Discord ID je číslo posílané jako text, např. "123456789012345678"."""
    return isinstance(value, str) and value.isascii() and value.isdigit() and len(value) <= 20

def is_short_text(value) -> bool:
    return isinstance(value, str) and 0 < len(value) <= MAX_TEXT


def clean_game(game):
    """Ověří jednu hru {"id": "…" | None, "name": "…"}. Vrátí ji, nebo None."""
    if not isinstance(game, dict):
        return None
    game_id = game.get("id")
    if game_id is not None and not is_discord_id(game_id):
        return None
    if not is_short_text(game.get("name")):
        return None
    return {"id": game_id, "name": game["name"]}


def clean_voice_user(user):
    """Ověří jednoho člověka z reportu. Vrátí nový slovník jen se známými
    poli (do DB se tak nedostane nic navíc), nebo None, když je špatně."""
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
    """Uloží stav všech hlasových kanálů (kdo je kde, mikrofon, ohlušení, hry).

    Každý report je celý stav serveru, ne jen změna. Čas uložení doplní
    databáze (`reported_at DEFAULT now()`) a staré reporty (5 dní) maže
    sama triggerem, takže tady stačí jeden INSERT.
    """
    data = request.get_json(silent=True)
    if not isinstance(data, dict):
        return jsonify({"error": "Očekávám JSON objekt."}), 400

    # 1. Kontrola seznamu lidí
    users = data.get("users")
    if not isinstance(users, list) or len(users) > MAX_USERS:
        return jsonify({"error": "Pole users musí být seznam."}), 400

    cleaned_users = [clean_voice_user(user) for user in users]
    if None in cleaned_users:
        return jsonify({"error": "Neplatný záznam v users."}), 400

    # 2. Uložení (Jsonb = psycopg pošle slovník jako PostgreSQL jsonb)
    with config.pool.connection() as c:
        c.execute(
            "INSERT INTO activity_reports (data) VALUES (%s)",
            (Jsonb({"users": cleaned_users}),),
        )

    return jsonify({"ok": True}), 200


@bp.route("/bot/members", methods=["POST"])
@bot_required
def members_update():
    """Přepíše seznam členů Discord serveru (bot posílá vždy celý seznam).

    Smazání a vložení proběhne v jedné transakci: kdo zrovna čte seznam
    (např. otevřený dialog tagu), uvidí buď starý, nebo nový, nikdy prázdný.
    """
    data = request.get_json(silent=True)
    if not isinstance(data, dict):
        return jsonify({"error": "Očekávám JSON objekt."}), 400

    # 1. Kontrola seznamu členů
    members = data.get("members")
    if not isinstance(members, list) or len(members) > MAX_MEMBERS:
        return jsonify({"error": "Pole members musí být seznam."}), 400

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
            return jsonify({"error": "Neplatný záznam v members."}), 400
        rows.append((member["discord_uid"], member["username"], member["nickname"], member["avatar_url"]))

    # 2. Přepsání tabulky v jedné transakci (`with … as c` na konci potvrdí
    #    obojí naráz, při chybě se nestane nic). ON CONFLICT: kdyby bot poslal
    #    někoho dvakrát, nespadne to.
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
    """Statistiky pro příkaz /clipshare v Discordu: kolik je na Clipshare klipů."""
    with config.pool.connection() as c:
        row = c.execute("SELECT count(*) AS clips FROM clips").fetchone()

    return jsonify({"clips": row["clips"]}), 200