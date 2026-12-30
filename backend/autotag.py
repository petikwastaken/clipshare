"""
Auto-tagging: suggests tags for a clip based on reports from the Discord bot.

Endpoint:
  POST /api/autotag
  input:  {"discord_uid": "<clip author>",
           "start": "2026-11-27T18:24:00Z", "end": "2026-11-27T18:25:00Z"}
  output: {"tags": [{"id", "label", "category", "text_color", "background_color"}, ...]}

It doesn't save anything to the clip: the frontend only prefills the returned tags,
as if the author put them there. Missing tags do get created and linked right away
though (saves work, even if the author doesn't use them in the end).

Steps (each one is a function below):
  1. load_reports       reports in the range + the last report before it
  2. build_segments     segments: each report is valid until the next one
  3. find_author_game   the game the author played the longest
  4. find_people        who was in the same channel as the author
  5. pick_people        which of them to tag
  6. resolve_tag        find / link / create the tag

When it finds nothing (the bot wasn't running, the range is older than 5 days,
the author wasn't in voice), it returns an empty list.
"""

from datetime import datetime, timedelta

from flask import Blueprint, current_app, jsonify, request
from psycopg.errors import UniqueViolation

import config
from auth_helpers import login_required
from bot import is_discord_id

bp = Blueprint("autotag", __name__)

# How old the last report before the clip can be to still count.
# The bot sends its state at least every 5 minutes, +1 minute in case of a delay.
# An older report means the bot wasn't running, so we don't trust it.
LOOKBACK = timedelta(minutes=6)

# Safety limit: the longest allowed range. Clips are short, a longer range
# would just load thousands of reports for nothing.
MAX_RANGE = timedelta(hours=1)

TAG_LABEL_MAX = 32


# ==============================================================================
# Helper functions
# ==============================================================================
def parse_time(value):
    """Turns the text "2026-11-27T18:25:00Z" into a datetime, or returns None.

    The time has to include a timezone (Z = UTC, or +01:00), otherwise we wouldn't
    know which hour the frontend means.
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
    """Finds a person in the report by Discord ID, or returns None (not in voice)."""
    for user in users:
        if user["discord_uid"] == discord_uid:
            return user
    return None


def same_game(a, b):
    """Is it the same game? By ID, or by name (Discord sometimes doesn't send the ID)."""
    if a["id"] and b["id"]:
        return a["id"] == b["id"]
    return a["name"].lower() == b["name"].lower()


def is_ignored_game(game):
    """Is the game in config.AUTOTAG_IGNORED_GAMES? Matches by ID or name."""
    for ignored in config.AUTOTAG_IGNORED_GAMES:
        if ignored.get("id") and ignored["id"] == game["id"]:
            return True
        if ignored.get("name") and ignored["name"].lower() == game["name"].lower():
            return True
    return False


# ==============================================================================
# 1.-2. Reports and segments
# ==============================================================================
def load_reports(start, end):
    """Reports in the clip's range + the last report before it (at most LOOKBACK old).

    We need the one before the clip to know who was in voice right from
    the start of the clip (a report is valid until the next one comes).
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
    """Splits the clip into segments: [(length in seconds, people in voice), ...].

    Each report is valid from its own time (at the earliest from the clip start) until
    the next report (at the latest until the clip end). Example for a clip 18:24:00-18:25:00:
        report 18:20:00 -> segment 18:24:00-18:24:30 (30 s)
        report 18:24:30 -> segment 18:24:30-18:25:00 (30 s)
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
# 3. Author's game
# ==============================================================================
def find_author_game(segments, author_uid):
    """The game the author played the longest (except ignored ones), or None.

    On a tie the one played later wins. Segments where the author wasn't in voice
    don't count (the bot knows nothing about them).
    """
    played = []  # [{"game": game, "seconds": how long, "last": last segment}]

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
# 4.-5. People
# ==============================================================================
def find_people(segments, author_uid):
    """Who was in the same channel as the author (in any segment), including the author.

    Returns {discord_uid: {"games": [games], "mic_on": True/False}}.
    The channel is compared in each segment separately: when the author moves to
    another channel during the clip, people from both count. Segments where the author
    wasn't in voice are skipped (nobody was "with them" there).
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


def voice_summary(segments, author_uid):
    """What the author had in common with the others in voice.

    The Windows client uses it to decide if it uploads the clip by itself:
      with_others  someone else was in the same channel
      listening    someone else was there and the author wasn't deafened
      same_game    someone else there played the same game as the author
    """
    voice = {"with_others": False, "listening": False, "same_game": False}

    for seconds, users in segments:
        author = find_user(users, author_uid)
        if author is None:
            continue

        # Everyone else in the same channel
        others = []
        for user in users:
            if user["discord_uid"] != author_uid and user["channel_id"] == author["channel_id"]:
                others.append(user)
        if not others:
            continue

        voice["with_others"] = True
        if not author["deafened"]:
            voice["listening"] = True

        for author_game in author["games"]:
            if is_ignored_game(author_game):
                continue
            for user in others:
                for game in user["games"]:
                    if same_game(author_game, game):
                        voice["same_game"] = True

    return voice


def pick_people(people, author_uid, game):
    """Which of the people with the author to tag (author first).

    - the author played a game: those who played that game at any point
    - the author played nothing: those who had their mic on at least for a while
    - the author always (if they were in voice)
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
# 6. Tags
# ==============================================================================
TAG_COLUMNS = "t.id, t.label, t.category, t.text_color, t.background_color"


def find_linked_tag(c, links):
    """Tag linked to one of the things in links [(kind, external_id)], or None."""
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
    """Tag with the same name (case doesn't matter), or None."""
    return c.execute(
        f"SELECT {TAG_COLUMNS} FROM tags t WHERE lower(t.label) = lower(%s)",
        (label,),
    ).fetchone()


def belongs_to_someone_else(c, tag, links):
    """Does the tag already have a link of the kind it can only have one of (a person)?"""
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
    """Creates a new tag in the colors of its category (config.AUTOTAG_TAG_COLORS)."""
    colors = config.AUTOTAG_TAG_COLORS[category]
    return c.execute("""
        INSERT INTO tags (label, category, text_color, background_color)
        VALUES (%s, %s, %s, %s)
        RETURNING id, label, category, text_color, background_color
    """, (label, category, colors["text"], colors["background"])).fetchone()


def link_tag(c, tag, links):
    """Links the tag to the things in links (skips what is already linked)."""
    for kind, external_id in links:
        c.execute("""
            INSERT INTO tag_links (tag_id, kind, external_id)
            VALUES (%s, %s, %s)
            ON CONFLICT (kind, external_id) DO NOTHING
        """, (tag["id"], kind, external_id))


def resolve_tag(c, category, label, links):
    """Returns the tag id for a game / person, or None (then it's silently skipped).

    1. A tag linked to that thing -> use it.
    2. A tag with the same name in the same category that doesn't belong to
       anyone else -> link it and use it.
    3. No tag with that name -> create it and link it.
    Skipped: unknown name (the person is no longer on the server), the same name
    in another category, another person's tag with the same name.
    """
    tag = find_linked_tag(c, links)
    if tag:
        return tag

    label = label.strip()[:TAG_LABEL_MAX].strip()
    if not label:
        return None

    tag = find_tag_by_label(c, label)
    if tag is None:
        tag = create_tag(c, category, label) # CREATING THE TAG
    elif tag["category"] != category or belongs_to_someone_else(c, tag, links):
        return None

    link_tag(c, tag, links)
    return tag


def wanted_tags(c, game, people):
    """List of tags to resolve: [(category, name, links), ...], game first."""
    wanted = []

    if game is not None:
        links = [("game_name", game["name"].lower())]
        if game["id"]:
            links.insert(0, ("game", game["id"]))
        wanted.append(("games", game["name"], links))

    # People's names come from the server member list (the bot sends it).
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
    """Suggests tags for a clip: the author's game and the people who were in voice with them."""
    data = request.get_json(silent=True) or {}
    author_uid = data.get("discord_uid")
    start = parse_time(data.get("start"))
    end = parse_time(data.get("end"))
    # 1. Check the input (errors as codes, the frontend translates them)
    if not is_discord_id(author_uid):
        return jsonify({"error": "invalid_discord_uid"}), 400
    if start is None or end is None:
        return jsonify({"error": "invalid_time"}), 400
    if not start < end <= start + MAX_RANGE:
        return jsonify({"error": "invalid_range"}), 400
    
    # 2. Work out the game and people
    segments = build_segments(load_reports(start, end), start, end)
    game = find_author_game(segments, author_uid)
    people = pick_people(find_people(segments, author_uid), author_uid, game)

    # 3. Tags. Each tag has its own transaction: when one fails
    #    (for example someone else created it at the same moment), the others still get saved.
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

    return jsonify({"tags": tags, "voice": voice_summary(segments, author_uid)}), 200