"""
Auto-tagging: navrhne tagy pro klip podle reportů z Discord bota.

Endpoint:
  POST /api/autotag
  vstup:  {"discord_uid": "<autor klipu>",
           "start": "2026-11-27T18:24:00Z", "end": "2026-11-27T18:25:00Z"}
  výstup: {"tags": [{"id", "label", "category", "text_color", "background_color"}, …]}

Na klip nic neukládá: frontend vrácené tagy jen předvyplní, jako by je tam
dal autor sám. Chybějící tagy ale vytvoří a propojí hned (ušetří to práci,
i kdyby je autor nakonec nepoužil).

Postup (každý krok je jedna funkce níž):
  1. load_reports       reporty v rozsahu + poslední report před ním
  2. build_segments     úseky: každý report platí do dalšího
  3. find_author_game   hra, kterou autor hrál nejdéle
  4. find_people        kdo byl s autorem ve stejném kanálu
  5. pick_people        koho z nich tagovat
  6. resolve_tag        najít / propojit / vytvořit tag

Když nic nenajde (bot neběžel, rozsah je starší než 5 dní, autor nebyl
ve voicu), vrátí prázdný seznam.
"""

from datetime import datetime, timedelta

from flask import Blueprint, current_app, jsonify, request
from psycopg.errors import UniqueViolation

import config
from auth_helpers import login_required
from bot import is_discord_id

bp = Blueprint("autotag", __name__)

# Jak starý smí být poslední report před začátkem klipu, aby ještě platil.
# Bot posílá stav nejpozději každých 5 minut, +1 minuta rezerva na zpoždění.
# Starší report znamená, že bot neběžel, a takovému stavu nevěříme.
LOOKBACK = timedelta(minutes=6)

# Pojistka: nejdelší povolený rozsah. Klipy jsou krátké; delší rozsah by
# zbytečně načítal tisíce reportů.
MAX_RANGE = timedelta(hours=1)

TAG_LABEL_MAX = 32


# ==============================================================================
# Pomocné funkce
# ==============================================================================
def parse_time(value):
    """Převede text "2026-11-27T18:25:00Z" na datum a čas, nebo vrátí None.

    Čas musí obsahovat časové pásmo (Z = UTC, nebo +01:00), jinak by nebylo
    jasné, kterou hodinu frontend myslí.
    """
    if not isinstance(value, str):
        return None
    try:
        moment = datetime.fromisoformat(value)
    except ValueError:
        return None
    if moment.tzinfo is None:
        return None
    return moment


def find_user(users, discord_uid):
    """Najde člověka v reportu podle Discord ID, nebo vrátí None (není ve voicu)."""
    for user in users:
        if user["discord_uid"] == discord_uid:
            return user
    return None


def same_game(a, b):
    """Je to stejná hra? Podle ID, nebo podle názvu (Discord ID někdy nepošle)."""
    if a["id"] and b["id"]:
        return a["id"] == b["id"]
    return a["name"].lower() == b["name"].lower()


def is_ignored_game(game):
    """Je hra v config.AUTOTAG_IGNORED_GAMES? Shoda podle ID nebo názvu."""
    for ignored in config.AUTOTAG_IGNORED_GAMES:
        if ignored.get("id") and ignored["id"] == game["id"]:
            return True
        if ignored.get("name") and ignored["name"].lower() == game["name"].lower():
            return True
    return False


# ==============================================================================
# 1.–2. Reporty a úseky
# ==============================================================================
def load_reports(start, end):
    """Reporty v rozsahu klipu + poslední report před ním (nejvýš LOOKBACK starý).

    Ten před klipem je potřeba, aby bylo jasné, kdo byl ve voicu hned od
    začátku klipu (report platí, dokud nepřijde další).
    """
    with config.pool.connection() as c:
        return c.execute("""
            (SELECT reported_at, data FROM activity_reports
             WHERE reported_at <= %(start)s AND reported_at > %(lookback)s
             ORDER BY reported_at DESC
             LIMIT 1)
            UNION ALL
            (SELECT reported_at, data FROM activity_reports
             WHERE reported_at > %(start)s AND reported_at <= %(end)s)
            ORDER BY reported_at
        """, {"start": start, "end": end, "lookback": start - LOOKBACK}).fetchall()


def build_segments(reports, start, end):
    """Rozdělí klip na úseky: [(délka v sekundách, lidé ve voicu), …].

    Každý report platí od svého času (nejdřív od začátku klipu) do dalšího
    reportu (nejdéle do konce klipu). Příklad pro klip 18:24:00–18:25:00:
        report 18:20:00 → úsek 18:24:00–18:24:30 (30 s)
        report 18:24:30 → úsek 18:24:30–18:25:00 (30 s)
    """
    segments = []
    for i, report in enumerate(reports):
        segment_start = max(report["reported_at"], start)
        if i + 1 < len(reports):
            segment_end = min(reports[i + 1]["reported_at"], end)
        else:
            segment_end = end
        seconds = (segment_end - segment_start).total_seconds()
        if seconds > 0:
            segments.append((seconds, report["data"]["users"]))
    return segments


# ==============================================================================
# 3. Hra autora
# ==============================================================================
def find_author_game(segments, author_uid):
    """Hra, kterou autor hrál nejdéle (kromě ignorovaných), nebo None.

    Při shodě vyhraje ta hraná později. Úseky, kdy autor nebyl ve voicu,
    se nepočítají (bot o nich nic neví).
    """
    played = []  # [{"game": hra, "seconds": jak dlouho, "last": poslední úsek}]

    for index, (seconds, users) in enumerate(segments):
        author = find_user(users, author_uid)
        if author is None:
            continue

        for game in author["games"]:
            if is_ignored_game(game):
                continue
            entry = next((p for p in played if same_game(p["game"], game)), None)
            if entry is None:
                entry = {"game": game, "seconds": 0, "last": 0}
                played.append(entry)
            entry["seconds"] += seconds
            entry["last"] = index

    if not played:
        return None
    longest = max(played, key=lambda p: (p["seconds"], p["last"]))
    return longest["game"]


# ==============================================================================
# 4.–5. Lidé
# ==============================================================================
def find_people(segments, author_uid):
    """Kdo byl s autorem ve stejném kanálu (v kterémkoliv úseku), včetně autora.

    Vrací {discord_uid: {"games": [hry], "mic_on": True/False}}.
    Kanál se porovnává v každém úseku zvlášť: když autor během klipu přejde
    do jiného kanálu, počítají se lidé z obou. Úseky, kdy autor nebyl
    ve voicu, se přeskočí (nikdo v nich nebyl „s ním“).
    """
    people = {}

    for seconds, users in segments:
        author = find_user(users, author_uid)
        if author is None:
            continue

        for user in users:
            if user["channel_id"] != author["channel_id"]:
                continue
            person = people.setdefault(user["discord_uid"], {"games": [], "mic_on": False})
            person["games"].extend(user["games"])
            if not user["muted"]:
                person["mic_on"] = True

    return people


def pick_people(people, author_uid, game):
    """Koho z lidí s autorem tagovat (autor první).

    - autor hrál hru: ty, kdo tu hru kdykoliv hráli
    - autor nehrál nic: ty, kdo aspoň chvíli měli zapnutý mikrofon
    - autor vždy (pokud byl ve voicu)
    """
    chosen = []
    for uid, person in people.items():
        if uid == author_uid:
            chosen.insert(0, uid)
        elif game is not None:
            if any(same_game(game, g) for g in person["games"]):
                chosen.append(uid)
        elif person["mic_on"]:
            chosen.append(uid)
    return chosen


# ==============================================================================
# 6. Tagy
# ==============================================================================
TAG_COLUMNS = "t.id, t.label, t.category, t.text_color, t.background_color"


def find_linked_tag(c, links):
    """Tag propojený s některou z věcí v links [(kind, external_id)], nebo None."""
    for kind, external_id in links:
        tag = c.execute(f"""
            SELECT {TAG_COLUMNS}
            FROM tag_links l JOIN tags t ON t.id = l.tag_id
            WHERE l.kind = %s AND l.external_id = %s
        """, (kind, external_id)).fetchone()
        if tag:
            return tag
    return None


def find_tag_by_label(c, label):
    """Tag se stejným názvem (bez ohledu na velikost písmen), nebo None."""
    return c.execute(
        f"SELECT {TAG_COLUMNS} FROM tags t WHERE lower(t.label) = lower(%s)",
        (label,),
    ).fetchone()


def belongs_to_someone_else(c, tag, links):
    """Má tag už propojení, kterého smí mít jen jedno (člověka)?"""
    for kind, _ in links:
        if not config.TAG_LINK_KINDS[kind]["one_per_tag"]:
            continue
        taken = c.execute(
            "SELECT 1 FROM tag_links WHERE tag_id = %s AND kind = %s",
            (tag["id"], kind),
        ).fetchone()
        if taken:
            return True
    return False


def create_tag(c, category, label):
    """Vytvoří nový tag v barvách kategorie (config.AUTOTAG_TAG_COLORS)."""
    colors = config.AUTOTAG_TAG_COLORS[category]
    return c.execute("""
        INSERT INTO tags (label, category, text_color, background_color)
        VALUES (%s, %s, %s, %s)
        RETURNING id, label, category, text_color, background_color
    """, (label, category, colors["text"], colors["background"])).fetchone()


def link_tag(c, tag, links):
    """Propojí tag s věcmi v links (co už propojené je, přeskočí)."""
    for kind, external_id in links:
        c.execute("""
            INSERT INTO tag_links (tag_id, kind, external_id)
            VALUES (%s, %s, %s)
            ON CONFLICT (kind, external_id) DO NOTHING
        """, (tag["id"], kind, external_id))


def resolve_tag(c, category, label, links):
    """Vrátí id tagu pro hru / člověka, nebo None (pak se tiše přeskočí).

    1. Tag propojený s tou věcí → použít.
    2. Tag se stejným názvem ve stejné kategorii, který nepatří nikomu
       jinému → propojit a použít.
    3. Žádný tag s tím názvem → vytvořit a propojit.
    Přeskočí se: neznámé jméno (člověk už není na serveru), stejný název
    v jiné kategorii, stejnojmenný tag jiného člověka.
    """
    tag = find_linked_tag(c, links)
    if tag:
        return tag

    label = label.strip()[:TAG_LABEL_MAX].strip()
    if not label:
        return None

    tag = find_tag_by_label(c, label)
    if tag is None:
        tag = create_tag(c, category, label) # VYTVARENI TAGU
    elif tag["category"] != category or belongs_to_someone_else(c, tag, links):
        return None

    link_tag(c, tag, links)
    return tag


def wanted_tags(c, game, people):
    """Seznam tagů k vyřešení: [(kategorie, název, propojení), …], hra první."""
    wanted = []

    if game is not None:
        links = [("game_name", game["name"].lower())]
        if game["id"]:
            links.insert(0, ("game", game["id"]))
        wanted.append(("games", game["name"], links))

    # Jména lidí bereme ze seznamu členů serveru (posílá ho bot).
    rows = c.execute(
        "SELECT discord_uid, nickname FROM discord_members WHERE discord_uid = ANY(%s)",
        (people,),
    ).fetchall()
    nicknames = {row["discord_uid"]: row["nickname"] for row in rows}
    for uid in people:
        wanted.append(("members", nicknames.get(uid, ""), [("user", uid)]))

    return wanted


# ==============================================================================
# Endpoint
# ==============================================================================
@bp.route("/api/autotag", methods=["POST"])
@login_required
def autotag():
    """Navrhne tagy pro klip: hru autora a lidi, kteří s ním byli ve voicu."""
    data = request.get_json(silent=True) or {}
    author_uid = data.get("discord_uid")
    start = parse_time(data.get("start"))
    end = parse_time(data.get("end"))
    # 1. Kontrola vstupu (chyby jako kódy, frontend je přeloží)
    if not is_discord_id(author_uid):
        return jsonify({"error": "invalid_discord_uid"}), 400
    if start is None or end is None:
        return jsonify({"error": "invalid_time"}), 400
    if not start < end <= start + MAX_RANGE:
        return jsonify({"error": "invalid_range"}), 400
    
    # 2. Výpočet: hra a lidé
    segments = build_segments(load_reports(start, end), start, end)
    game = find_author_game(segments, author_uid)
    people = pick_people(find_people(segments, author_uid), author_uid, game)

    # 3. Tagy. Každý tag má vlastní transakci: když se jeden nepovede
    #    (třeba ho ve stejnou chvíli vytvořil někdo jiný), ostatní se uloží.
    tags = []
    try:
        with config.pool.connection() as c:
            for category, label, links in wanted_tags(c, game, people):
                try:
                    with c.transaction():
                        tag = resolve_tag(c, category, label, links)
                except UniqueViolation:
                    continue
                if tag and all(t["id"] != tag["id"] for t in tags):
                    tags.append(tag)

    except Exception:
        current_app.logger.exception("Auto-tagging selhal.")
        return jsonify({"error": "autotagging_failed"}), 500

    return jsonify({"tags": tags}), 200