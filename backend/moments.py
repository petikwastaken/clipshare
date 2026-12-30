"""
Multi-POV: a moment = several clips of the same thing recorded from different views.

Tables (see deploy/initdb/schema.sql):
  moments          one row = one moment (+ the audio cut `audio_marks`)
  moment_clips     which clips are in the moment, where they start on the timeline, volume
  moment_dismissed dismissed candidates ("Doesn't belong to this moment")

Endpoints (all only for logged in users, anyone logged in can edit):
  POST   /api/moment              create a moment
  PUT    /api/moment?id=<id>      overwrite the whole moment (clips, offsets, audio)
  DELETE /api/moment?id=<id>      delete the moment (the clips themselves stay)
  POST   /api/moment/dismiss      dismiss candidates
  DELETE /api/moment/dismiss      bring dismissed candidates back

There are two helper functions here for /api/clip/info (clips.py):
  moment_for_clip(c, clip_id)                   the moment the clip is in
  candidates_for_clip(c, clip, moment_clip_ids) clips that could belong to it
"""

import math
from datetime import timedelta
from uuid import UUID

import psycopg
from flask import Blueprint, jsonify, request
from psycopg.types.json import Jsonb

import config
from auth_helpers import discord_avatar_url, login_required

bp = Blueprint("moments", __name__)


# ==============================================================================
# Helper functions
# ==============================================================================

# Clip columns the frontend needs for multi-POV: title, author
# (name + avatar), length, trim and clip time. The frontend takes the thumbnail
# (thumbnail_url) from the clip list from /api/clips/search.
# `c` = table clips, `u` = table users (LEFT JOIN by the owner).
CLIP_COLUMNS = """
    c.id, c.public_id, c.title, c.filename, c.duration,
    c.start_time, c.end_time, c.clipped_at, c.uploaded_at,
    c.can_be_public, c.owner_discord_uid,
    u.username    AS owner_username,
    u.global_name AS owner_global_name,
    u.avatar_hash AS owner_avatar_hash
"""


def clip_summary(row):
    """DB row (with the CLIP_COLUMNS columns) -> dict for the JSON response."""
    return {
        "public_id": str(row["public_id"]),
        "title": row["title"],
        "filename": row["filename"],
        "duration": row["duration"],
        "start_time": row["start_time"],
        "end_time": row["end_time"],
        "clipped_at": row["clipped_at"].isoformat() if row["clipped_at"] else None,
        "uploaded_at": row["uploaded_at"].isoformat() if row["uploaded_at"] else None,
        "can_be_public": row["can_be_public"],
        "owner": {
            "discord_uid": row["owner_discord_uid"],
            "username": row["owner_username"],
            "global_name": row["owner_global_name"],
            "avatar_url": discord_avatar_url(row["owner_discord_uid"], row["owner_avatar_hash"]),
        },
    }


def is_number(value):
    """True for a normal finite number (not True/False, not NaN, not infinity)."""
    if isinstance(value, bool):
        return False
    return isinstance(value, (int, float)) and math.isfinite(value)


def parse_public_id(value):
    """Text -> public_id as text. Invalid UUID -> None."""
    try:
        return str(UUID(str(value)))
    except (ValueError, TypeError, AttributeError):
        return None


def time_range(row):
    """When the clip was happening: (start, end) as datetime, or None.

    `clipped_at` is the moment the clip was saved = the end of the video.
    So the start is `clipped_at - video length` (the trim doesn't count).
    """
    if row["clipped_at"] is None or row["duration"] is None:
        return None
    end = row["clipped_at"]
    start = end - timedelta(seconds=row["duration"])
    return start, end


def anchor_ids_for(c, clip_id):
    """Clips that candidates are searched for and dismissed against.

    When the clip is in a moment, it's all clips of the moment.
    Otherwise just the clip itself.
    """
    rows = c.execute("""
        SELECT clip_id
        FROM moment_clips
        WHERE moment_id = (SELECT moment_id FROM moment_clips WHERE clip_id = %s)
    """, (clip_id,)).fetchall()
    if rows:
        return [r["clip_id"] for r in rows]
    return [clip_id]


# ==============================================================================
# For /api/clip/info
# ==============================================================================

def moment_for_clip(c, clip_id):
    """The moment the clip is in. Returns (moment for JSON, moment_clip_ids).

    moment_clip_ids = internal IDs (clips.id) of all clips in the moment, including
    the clip `clip_id`. These are clips, not people, candidates_for_clip
    finds out the owners by itself.
    When the clip isn't in any moment, it returns (None, []).
    """
    link = c.execute(
        "SELECT moment_id FROM moment_clips WHERE clip_id = %s",
        (clip_id,),
    ).fetchone()
    if link is None:
        return None, []

    moment = c.execute(
        "SELECT id, audio_marks FROM moments WHERE id = %s",
        (link["moment_id"],),
    ).fetchone()

    rows = c.execute(f"""
        SELECT {CLIP_COLUMNS}, mc.offset_sec, mc.volume
        FROM moment_clips mc
        JOIN clips c ON c.id = mc.clip_id
        LEFT JOIN users u ON u.discord_uid = c.owner_discord_uid
        WHERE mc.moment_id = %s
        ORDER BY mc.offset_sec
    """, (moment["id"],)).fetchall()

    clips = []
    for row in rows:
        item = clip_summary(row)
        item["offset"] = row["offset_sec"]
        item["volume"] = row["volume"]
        clips.append(item)

    result = {
        "id": moment["id"],
        "clips": clips,
        "audio_marks": moment["audio_marks"],
    }
    moment_clip_ids = [row["id"] for row in rows]
    return result, moment_clip_ids


def candidates_for_clip(c, clip, moment_clip_ids):
    """Clips that overlap in time with the clip (or the moment).

    clip            = clip row from /api/clip/info (`id` is enough)
    moment_clip_ids = internal IDs (clips.id) of the clips in the moment the clip is in,
                      from moment_for_clip ([] when the clip isn't in a moment).
                      Clips, not people.

    Rules:
      - only clips with `status = 'ready'` (until the first edit a clip has its
        upload time as `clipped_at`, so it would be matched by the wrong time),
      - a candidate can be from the same person too (more clips of one moment),
      - the times have to overlap, with config.MOMENT_CANDIDATE_WINDOW_SEC extra
        on both sides (clocks in computers aren't completely exact),
      - clip in a moment: candidates are only clips that aren't in any moment,
        clip outside a moment: candidates can be from a moment too (`moment_id`), the FE
        then offers "Add to multi-POV",
      - dismissed ones are returned too, but with `dismissed: true` (the FE shows them
        in the "Hidden" list, where they can be brought back).
    """
    in_moment = bool(moment_clip_ids)
    # "Anchors" = clips we search against: the whole moment, or just the clip itself.
    anchor_ids = moment_clip_ids if in_moment else [clip["id"]]

    # 1. Time ranges of the anchors
    anchors = c.execute(
        "SELECT id, clipped_at, duration FROM clips WHERE id = ANY(%s)",
        (anchor_ids,),
    ).fetchall()
    ranges = [time_range(a) for a in anchors]
    ranges = [r for r in ranges if r is not None]
    if not ranges:
        return []
    window = timedelta(seconds=config.MOMENT_CANDIDATE_WINDOW_SEC)

    # 2. Rough selection from the DB by `clipped_at` (fast thanks to the index clips_clipped_at_idx).
    #    A candidate ends (`clipped_at`) at the earliest at the start of the oldest range
    #    and at the latest at the end of the newest one + the candidate's length. We don't
    #    expect clips longer than an hour, so + 1 hour.
    earliest = min(start for start, end in ranges) - window
    latest = max(end for start, end in ranges) + window + timedelta(hours=1)

    rows = c.execute(f"""
        SELECT {CLIP_COLUMNS}, mc.moment_id
        FROM clips c
        LEFT JOIN users u ON u.discord_uid = c.owner_discord_uid
        LEFT JOIN moment_clips mc ON mc.clip_id = c.id
        WHERE c.clipped_at BETWEEN %s AND %s
          AND c.status = 'ready'
          AND c.duration IS NOT NULL
          AND c.id <> ALL(%s)
        ORDER BY c.clipped_at
    """, (earliest, latest, anchor_ids)).fetchall()

    # 3. Dismissals against the clips of the moment (in both directions of the pair)
    dismissed_rows = c.execute("""
        SELECT clip_id, candidate_id
        FROM moment_dismissed
        WHERE clip_id = ANY(%s) OR candidate_id = ANY(%s)
    """, (anchor_ids, anchor_ids)).fetchall()
    dismissed_ids = set()
    for d in dismissed_rows:
        # From the pair we want the clip that is NOT in the moment.
        other = d["candidate_id"] if d["clip_id"] in anchor_ids else d["clip_id"]
        dismissed_ids.add(other)

    # 4. Exact check of the overlap (with the extra time) and building the response.
    #    Step 2 only picked the clips roughly: from the whole range from the oldest to
    #    the newest anchor (+ an hour), so there can be clips that don't
    #    overlap with any anchor (for example in a gap between two anchors).
    #    Here each anchor is checked separately.
    #    This isn't the same as load_and_check_clips: here we search by
    #    `clipped_at` (a guess of the real time, nothing is aligned yet),
    #    load_and_check_clips checks the offsets from the editor when saving.
    candidates = []
    for row in rows:
        if in_moment and row["moment_id"] is not None:
            continue  # the clip belongs to another moment, we can't merge moments yet
        cand = time_range(row)
        overlaps = any(
            cand[0] <= end + window and cand[1] >= start - window
            for start, end in ranges
        )
        if not overlaps:
            continue
        item = clip_summary(row)
        item["moment_id"] = row["moment_id"]
        item["dismissed"] = row["id"] in dismissed_ids
        candidates.append(item)
    return candidates


# ==============================================================================
# Checking the POST / PUT body
# ==============================================================================

def read_moment_body():
    """Reads and checks the JSON for creating / overwriting a moment.

    Expected shape:
      {
        "clips": [{"public_id": "...", "offset": 0.0, "volume": 100}, ...],
        "audio_marks": [{"t": 8.4, "c": "<public_id>"}, ...]
      }
    Returns (clips, audio_marks, None) or (None, None, (error, status, extra)).
    """
    data = request.get_json(silent=True) or {}
    raw_clips = data.get("clips")
    raw_marks = data.get("audio_marks", [])

    if not isinstance(raw_clips, list) or len(raw_clips) < 2:
        return None, None, ("too_few_clips", 400, {})
    if len(raw_clips) > config.MOMENT_MAX_CLIPS:
        return None, None, ("too_many_clips", 400, {"max": config.MOMENT_MAX_CLIPS})

    clips = []
    seen = set()
    for item in raw_clips:
        if not isinstance(item, dict):
            return None, None, ("invalid_clip", 400, {})
        public_id = parse_public_id(item.get("public_id"))
        if public_id is None:
            return None, None, ("invalid_clip", 400, {})
        if public_id in seen:
            return None, None, ("duplicate_clip", 400, {"clip": public_id})
        seen.add(public_id)

        offset = item.get("offset")
        if not is_number(offset) or abs(offset) > 24 * 3600:
            return None, None, ("invalid_offset", 400, {"clip": public_id})

        volume = item.get("volume", 100)
        if isinstance(volume, bool) or not isinstance(volume, int) or not 0 <= volume <= 100:
            return None, None, ("invalid_volume", 400, {"clip": public_id})

        clips.append({"public_id": public_id, "offset": float(offset), "volume": volume})

    if not isinstance(raw_marks, list) or len(raw_marks) > 500:
        return None, None, ("invalid_audio_marks", 400, {})
    marks = []
    for mark in raw_marks:
        if not isinstance(mark, dict) or not is_number(mark.get("t")):
            return None, None, ("invalid_audio_marks", 400, {})
        public_id = parse_public_id(mark.get("c"))
        if public_id not in seen:
            # An audio mark can only point to a clip from this moment.
            return None, None, ("invalid_audio_marks", 400, {})
        marks.append({"t": float(mark["t"]), "c": public_id})
    marks.sort(key=lambda m: m["t"])

    return clips, marks, None


def load_and_check_clips(c, clips):
    """Adds internal IDs to the clips and checks that they follow each other in time.

    Uses the offsets from the frontend (not clipped_at) and the trim of the clip:
    clips can overlap, or there can be a gap between them of at most
    config.MOMENT_MAX_GAP_SEC seconds.
    Returns None (all good) or (error, status, extra).
    """
    public_ids = [clip["public_id"] for clip in clips]
    rows = c.execute("""
        SELECT id, public_id, duration, start_time, end_time
        FROM clips
        WHERE public_id = ANY(%s::uuid[])
    """, (public_ids,)).fetchall()
    by_public_id = {str(r["public_id"]): r for r in rows}

    for clip in clips:
        row = by_public_id.get(clip["public_id"])
        if row is None:
            return "clip_not_found", 404, {"clip": clip["public_id"]}
        end_time = row["end_time"] if row["end_time"] is not None else row["duration"]
        if end_time is None:
            return "clip_not_ready", 400, {"clip": clip["public_id"]}
        clip["id"] = row["id"]
        # The part of the moment's timeline that plays in multi-POV (after the trim)
        clip["from"] = clip["offset"] + (row["start_time"] or 0)
        clip["to"] = clip["offset"] + end_time

    # Clips in order of their start. `covered_to` = how far the previous ones reach.
    ordered = sorted(clips, key=lambda clip: clip["from"])
    covered_to = ordered[0]["to"]
    for clip in ordered[1:]:
        gap = clip["from"] - covered_to
        if gap > config.MOMENT_MAX_GAP_SEC + 0.01:  # 0.01 = rounding of the offsets
            return "gap_too_long", 400, {"clip": clip["public_id"], "max": config.MOMENT_MAX_GAP_SEC}
        covered_to = max(covered_to, clip["to"])
    return None


def insert_clips(c, moment_id, clips):
    """Inserts clips into the moment. Clip already in another moment -> UniqueViolation."""
    for clip in clips:
        c.execute("""
            INSERT INTO moment_clips (clip_id, moment_id, offset_sec, volume)
            VALUES (%s, %s, %s, %s)
        """, (clip["id"], moment_id, clip["offset"], clip["volume"]))


def error_response(error):
    code, status, extra = error
    return jsonify({"error": code, **extra}), status


# ==============================================================================
# Endpoints
# ==============================================================================

@bp.route("/api/moment", methods=["POST"])
@login_required
def moment_create():
    """Create a moment.

    Body (JSON):
      {"clips": [{"public_id": "...", "offset": 0.0, "volume": 100}, ...],
       "audio_marks": [{"t": 8.4, "c": "<public_id>"}, ...]}
    Success: 201 {"id": <moment id>}
    Errors:  400 (bad body, see read_moment_body / load_and_check_clips),
             404 clip_not_found,
             409 clip_in_moment: one of the clips is already in another moment
                 (usually someone linked it a moment before us).
    """
    clips, marks, error = read_moment_body()
    if error:
        return error_response(error)

    with config.pool.connection() as c:
        error = load_and_check_clips(c, clips)
        if error:
            return error_response(error)
        try:
            with c.transaction():
                moment = c.execute(
                    "INSERT INTO moments (audio_marks) VALUES (%s) RETURNING id",
                    (Jsonb(marks),),
                ).fetchone()
                insert_clips(c, moment["id"], clips)
        except psycopg.errors.UniqueViolation:
            # The clip is already in another moment: moment_clips.clip_id is the primary
            # key, so a second INSERT of the same clip fails. The whole transaction
            # got rolled back (not even an empty moment is created). The FE then loads
            # the state again through /api/clip/info, it doesn't need more info.
            return jsonify({"error": "clip_in_moment"}), 409

    return jsonify({"id": moment["id"]}), 201


@bp.route("/api/moment", methods=["PUT"])
@login_required
def moment_update():
    """Overwrite the whole moment (clips, offsets, volumes, audio cut).

    Query: ?id=<moment id>, body same as for POST.
    Clips that aren't in the body drop out of the moment. No versions and no check
    for two people editing: whoever saves last wins (two people at once is unlikely).
    Success: 200 {"id": <id>}
    Errors:  400 invalid_moment_id / bad body, 404 moment_not_found /
             clip_not_found, 409 clip_in_moment (the new clip is in another moment).
    """
    try:
        moment_id = int(request.args.get("id", ""))
    except ValueError:
        return jsonify({"error": "invalid_moment_id"}), 400

    clips, marks, error = read_moment_body()
    if error:
        return error_response(error)

    with config.pool.connection() as c:
        error = load_and_check_clips(c, clips)
        if error:
            return error_response(error)
        try:
            with c.transaction():
                # FOR UPDATE: two PUTs for the same moment wait in line.
                exists = c.execute(
                    "SELECT id FROM moments WHERE id = %s FOR UPDATE",
                    (moment_id,),
                ).fetchone()
                if exists is None:
                    return jsonify({"error": "moment_not_found"}), 404
                # Overwrite = delete the old clips of the moment and insert the new ones.
                c.execute("DELETE FROM moment_clips WHERE moment_id = %s", (moment_id,))
                insert_clips(c, moment_id, clips)
                c.execute(
                    "UPDATE moments SET audio_marks = %s, updated_at = now() WHERE id = %s",
                    (Jsonb(marks), moment_id),
                )
        except psycopg.errors.UniqueViolation:
            # One of the new clips is in another moment (everything got rolled back,
            # the moment stayed as it was before the request).
            return jsonify({"error": "clip_in_moment"}), 409

    return jsonify({"id": moment_id}), 200


@bp.route("/api/moment", methods=["DELETE"])
@login_required
def moment_delete():
    """Delete a moment. The clips themselves stay, they just stop being linked.

    Query: ?id=<moment id>
    Success: 200 {"id": <id>}
    Errors:  400 invalid_moment_id, 404 moment_not_found
    """
    try:
        moment_id = int(request.args.get("id", ""))
    except ValueError:
        return jsonify({"error": "invalid_moment_id"}), 400

    with config.pool.connection() as c:
        # moment_clips get deleted by themselves (ON DELETE CASCADE)
        deleted = c.execute(
            "DELETE FROM moments WHERE id = %s RETURNING id",
            (moment_id,),
        ).fetchone()

    if deleted is None:
        return jsonify({"error": "moment_not_found"}), 404
    return jsonify({"id": moment_id}), 200


@bp.route("/api/moment/dismiss", methods=["POST"])
@login_required
def moment_dismiss():
    """Dismiss candidates ("Doesn't belong to this moment").

    Body: {"clip": "<public_id>", "candidates": ["<public_id>", ...]}
      clip       = the clip the user is looking at
      candidates = clips that don't belong to it (or to its moment)
    Saves pairs (clip, candidate). The candidate is then not offered when it's
    dismissed against any clip of the moment (see candidates_for_clip).
    Success: 200 {"dismissed": [...]}
    Errors:  400 invalid_request, 404 clip_not_found
    """
    data = request.get_json(silent=True) or {}
    clip_public_id = parse_public_id(data.get("clip"))
    raw_candidates = data.get("candidates")
    if clip_public_id is None or not isinstance(raw_candidates, list) or not raw_candidates:
        return jsonify({"error": "invalid_request"}), 400
    candidate_public_ids = [parse_public_id(x) for x in raw_candidates]
    if None in candidate_public_ids or clip_public_id in candidate_public_ids:
        return jsonify({"error": "invalid_request"}), 400

    with config.pool.connection() as c:
        all_ids = [clip_public_id] + candidate_public_ids
        rows = c.execute(
            "SELECT id, public_id FROM clips WHERE public_id = ANY(%s::uuid[])",
            (all_ids,),
        ).fetchall()
        ids = {str(r["public_id"]): r["id"] for r in rows}
        if len(ids) != len(set(all_ids)):
            return jsonify({"error": "clip_not_found"}), 404

        with c.transaction():
            for public_id in candidate_public_ids:
                # ON CONFLICT DO NOTHING: dismissing twice is not an error.
                c.execute("""
                    INSERT INTO moment_dismissed (clip_id, candidate_id)
                    VALUES (%s, %s)
                    ON CONFLICT DO NOTHING
                """, (ids[clip_public_id], ids[public_id]))

    return jsonify({"dismissed": candidate_public_ids}), 200


@bp.route("/api/moment/dismiss", methods=["DELETE"])
@login_required
def moment_undismiss():
    """Bring dismissed candidates back (the "Bring back" button).

    Query: ?clip=<public_id>&candidate=<public_id>&candidate=...
    Deletes the dismissal against the clip and against all other clips of its
    moment (the candidate could have been dismissed from another clip of the moment).
    Success: 200 {"restored": [...]}
    Errors:  400 invalid_request, 404 clip_not_found
    """
    clip_public_id = parse_public_id(request.args.get("clip"))
    candidate_public_ids = [parse_public_id(x) for x in request.args.getlist("candidate")]
    if clip_public_id is None or not candidate_public_ids or None in candidate_public_ids:
        return jsonify({"error": "invalid_request"}), 400

    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT id FROM clips WHERE public_id = %s",
            (clip_public_id,),
        ).fetchone()
        if clip is None:
            return jsonify({"error": "clip_not_found"}), 404

        anchor_ids = anchor_ids_for(c, clip["id"])
        candidate_rows = c.execute(
            "SELECT id FROM clips WHERE public_id = ANY(%s::uuid[])",
            (candidate_public_ids,),
        ).fetchall()
        candidate_ids = [r["id"] for r in candidate_rows]

        c.execute("""
            DELETE FROM moment_dismissed
            WHERE (clip_id = ANY(%s) AND candidate_id = ANY(%s))
               OR (candidate_id = ANY(%s) AND clip_id = ANY(%s))
        """, (anchor_ids, candidate_ids, anchor_ids, candidate_ids))

    return jsonify({"restored": candidate_public_ids}), 200