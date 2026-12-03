"""
Multi-POV: moment = víc klipů stejné chvíle natočené z různých pohledů.

Tabulky (viz deploy/initdb/schema.sql):
  moments          jeden řádek = jeden moment (+ střih zvuku `audio_marks`)
  moment_clips     které klipy v momentu jsou, kde na ose začínají, hlasitost
  moment_dismissed odmítnutí kandidáti („Nepatří do tohoto momentu“)

Endpointy (všechny jen pro přihlášené, upravovat smí kdokoli přihlášený):
  POST   /api/moment              založit moment
  PUT    /api/moment?id=<id>      přepsat celý moment (klipy, posuny, zvuk)
  DELETE /api/moment?id=<id>      zrušit moment (klipy samotné zůstanou)
  POST   /api/moment/dismiss      odmítnout kandidáty
  DELETE /api/moment/dismiss      vrátit odmítnuté kandidáty

Pro /api/clip/info (clips.py) jsou tu dvě pomocné funkce:
  moment_for_clip(c, clip_id)                   moment, ve kterém klip je
  candidates_for_clip(c, clip, moment_clip_ids) klipy, které by do něj mohly patřit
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
# Pomocné funkce
# ==============================================================================

# Sloupce klipu, které frontend potřebuje pro multi-POV: název, autor
# (jméno + avatar), délka, ořez a čas klipnutí. Náhled (thumbnail_url)
# si frontend vezme ze seznamu klipů z /api/clips/latest.
# `c` = tabulka clips, `u` = tabulka users (LEFT JOIN podle majitele).
CLIP_COLUMNS = """
    c.id, c.public_id, c.title, c.filename, c.duration,
    c.start_time, c.end_time, c.clipped_at, c.uploaded_at,
    c.can_be_public, c.owner_discord_uid,
    u.username    AS owner_username,
    u.global_name AS owner_global_name,
    u.avatar_hash AS owner_avatar_hash
"""


def clip_summary(row):
    """Řádek z DB (se sloupci CLIP_COLUMNS) → slovník pro JSON odpověď."""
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
    """True pro obyčejné konečné číslo (ne True/False, ne NaN, ne nekonečno)."""
    if isinstance(value, bool):
        return False
    return isinstance(value, (int, float)) and math.isfinite(value)


def parse_public_id(value):
    """Text → public_id jako text. Neplatné UUID → None."""
    try:
        return str(UUID(str(value)))
    except (ValueError, TypeError, AttributeError):
        return None


def time_range(row):
    """Kdy klip běžel: (začátek, konec) jako datetime, nebo None.

    `clipped_at` je okamžik, kdy se klip uložil = konec videa.
    Začátek je tedy `clipped_at − délka videa` (ořez se nepočítá).
    """
    if row["clipped_at"] is None or row["duration"] is None:
        return None
    end = row["clipped_at"]
    start = end - timedelta(seconds=row["duration"])
    return start, end


def anchor_ids_for(c, clip_id):
    """Klipy, vůči kterým se hledají a odmítají kandidáti.

    Když je klip v momentu, jsou to všechny klipy momentu.
    Jinak jen klip sám.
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
# Pro /api/clip/info
# ==============================================================================

def moment_for_clip(c, clip_id):
    """Moment, ve kterém je klip. Vrací (moment pro JSON, moment_clip_ids).

    moment_clip_ids = interní ID (clips.id) všech klipů momentu, včetně
    klipu `clip_id`. Jsou to klipy, ne lidé – majitele si z nich
    candidates_for_clip zjistí sám.
    Když klip v žádném momentu není, vrací (None, []).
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
    """Klipy jiných lidí, které se časem překrývají s klipem (nebo momentem).

    clip            = řádek klipu z /api/clip/info (stačí mu `id`)
    moment_clip_ids = interní ID (clips.id) klipů momentu, ve kterém klip je,
                      z moment_for_clip ([] když klip v momentu není).
                      Klipy, ne lidé: lidi (`owners`) se z nich zjistí v kroku 1.

    Pravidla:
      - jen klipy se `status = 'ready'` (do první úpravy má klip jako
        `clipped_at` čas nahrání, takže by se párovaly podle špatného času),
      - jen klipy jiných lidí, než kteří už v momentu jsou,
      - časy se musí překrývat, s rezervou config.MOMENT_CANDIDATE_WINDOW_SEC
        na obě strany (hodiny v počítačích nejdou úplně přesně),
      - klip v momentu: kandidáti jsou jen klipy, které v žádném momentu nejsou,
        klip mimo moment: kandidáti můžou být i z momentu (`moment_id`), FE pak
        nabídne „Přidat do multi-POV“,
      - odmítnuté se vrací taky, ale s `dismissed: true` (FE je ukáže
        v seznamu „Skryté“, odkud jdou vrátit).
    """
    in_moment = bool(moment_clip_ids)
    # „Kotvy“ = klipy, vůči kterým hledáme: celý moment, nebo jen klip sám.
    anchor_ids = moment_clip_ids if in_moment else [clip["id"]]

    # 1. Časové úseky kotev a jejich majitelé (lidé, kteří už v momentu jsou)
    anchors = c.execute(
        "SELECT id, owner_discord_uid, clipped_at, duration FROM clips WHERE id = ANY(%s)",
        (anchor_ids,),
    ).fetchall()
    ranges = [time_range(a) for a in anchors]
    ranges = [r for r in ranges if r is not None]
    if not ranges:
        return []
    owners = list({a["owner_discord_uid"] for a in anchors})
    window = timedelta(seconds=config.MOMENT_CANDIDATE_WINDOW_SEC)

    # 2. Hrubý výběr z DB podle `clipped_at` (rychlé díky indexu clips_clipped_at_idx).
    #    Kandidát končí (`clipped_at`) nejdřív na začátku nejstaršího úseku
    #    a nejpozději na konci nejnovějšího + délka kandidáta. Klipy delší
    #    než hodinu nečekáme, proto + 1 hodina.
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
          AND c.owner_discord_uid <> ALL(%s)
        ORDER BY c.clipped_at
    """, (earliest, latest, anchor_ids, owners)).fetchall()

    # 3. Odmítnutí vůči klipům momentu (v obou směrech dvojice)
    dismissed_rows = c.execute("""
        SELECT clip_id, candidate_id
        FROM moment_dismissed
        WHERE clip_id = ANY(%s) OR candidate_id = ANY(%s)
    """, (anchor_ids, anchor_ids)).fetchall()
    dismissed_ids = set()
    for d in dismissed_rows:
        # Z dvojice nás zajímá ten klip, který NENÍ v momentu.
        other = d["candidate_id"] if d["clip_id"] in anchor_ids else d["clip_id"]
        dismissed_ids.add(other)

    # 4. Přesná kontrola překryvu (s rezervou) a sestavení odpovědi.
    #    Krok 2 vybral klipy jen hrubě: z celého rozsahu od nejstarší do
    #    nejnovější kotvy (+ hodina), takže tu můžou být i klipy, které se
    #    s žádnou kotvou nepřekrývají (třeba mezera mezi dvěma kotvami).
    #    Tady se ověří každá kotva zvlášť.
    #    Nejde o totéž co load_and_check_clips: tady se hledá podle
    #    `clipped_at` (odhad skutečného času, ještě nic není srovnané),
    #    load_and_check_clips při uložení kontroluje posuny z editoru.
    candidates = []
    for row in rows:
        if in_moment and row["moment_id"] is not None:
            continue  # klip patří k jinému momentu – slučování momentů zatím neumíme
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
# Kontrola těla POST / PUT
# ==============================================================================

def read_moment_body():
    """Přečte a zkontroluje JSON pro založení / přepsání momentu.

    Očekávaný tvar:
      {
        "clips": [{"public_id": "...", "offset": 0.0, "volume": 100}, ...],
        "audio_marks": [{"t": 8.4, "c": "<public_id>"}, ...]
      }
    Vrací (clips, audio_marks, None) nebo (None, None, (chyba, status, navíc)).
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
            # Značka zvuku smí ukazovat jen na klip z tohoto momentu.
            return None, None, ("invalid_audio_marks", 400, {})
        marks.append({"t": float(mark["t"]), "c": public_id})
    marks.sort(key=lambda m: m["t"])

    return clips, marks, None


def load_and_check_clips(c, clips):
    """Doplní ke klipům interní ID a zkontroluje, že se časově překrývají.

    Překryv se počítá z posunů od frontendu (ne z clipped_at) a z ořezu
    klipu: každý klip se musí s aspoň jedním dalším překrývat
    o config.MOMENT_MIN_OVERLAP_SEC sekund.
    Vrací None (vše v pořádku) nebo (chyba, status, navíc).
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
        # Úsek na ose momentu, který se v multi-POV přehrává (po ořezu)
        clip["from"] = clip["offset"] + (row["start_time"] or 0)
        clip["to"] = clip["offset"] + end_time

    for clip in clips:
        overlaps = any(
            min(clip["to"], other["to"]) - max(clip["from"], other["from"]) >= config.MOMENT_MIN_OVERLAP_SEC
            for other in clips
            if other is not clip
        )
        if not overlaps:
            return "no_overlap", 400, {"clip": clip["public_id"]}
    return None


def insert_clips(c, moment_id, clips):
    """Vloží klipy do momentu. Klip už v jiném momentu → UniqueViolation."""
    for clip in clips:
        c.execute("""
            INSERT INTO moment_clips (clip_id, moment_id, offset_sec, volume)
            VALUES (%s, %s, %s, %s)
        """, (clip["id"], moment_id, clip["offset"], clip["volume"]))


def error_response(error):
    code, status, extra = error
    return jsonify({"error": code, **extra}), status


# ==============================================================================
# Endpointy
# ==============================================================================

@bp.route("/api/moment", methods=["POST"])
@login_required
def moment_create():
    """Založit moment.

    Tělo (JSON):
      {"clips": [{"public_id": "...", "offset": 0.0, "volume": 100}, ...],
       "audio_marks": [{"t": 8.4, "c": "<public_id>"}, ...]}
    Úspěch: 201 {"id": <id momentu>}
    Chyby:  400 (špatné tělo, viz read_moment_body / load_and_check_clips),
            404 clip_not_found,
            409 clip_in_moment – některý klip už je v jiném momentu
                (typicky ho někdo propojil chvíli před námi).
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
            # Klip už je v jiném momentu: moment_clips.clip_id je primární
            # klíč, takže druhý INSERT stejného klipu spadne. Transakce se
            # vrátila celá (nevznikne ani prázdný moment). FE si pak stav
            # načte znovu přes /api/clip/info, víc informací nepotřebuje.
            return jsonify({"error": "clip_in_moment"}), 409

    return jsonify({"id": moment["id"]}), 201


@bp.route("/api/moment", methods=["PUT"])
@login_required
def moment_update():
    """Přepsat celý moment (klipy, posuny, hlasitosti, střih zvuku).

    Query: ?id=<id momentu>, tělo stejné jako u POST.
    Klipy, které v těle nejsou, z momentu vypadnou. Bez verzí a kontroly
    souběhu: kdo uloží poslední, ten vyhrává (dva lidi naráz skoro nehrozí).
    Úspěch: 200 {"id": <id>}
    Chyby:  400 invalid_moment_id / špatné tělo, 404 moment_not_found /
            clip_not_found, 409 clip_in_moment (nový klip je v jiném momentu).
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
                # FOR UPDATE: dva PUTy na stejný moment se seřadí za sebe.
                exists = c.execute(
                    "SELECT id FROM moments WHERE id = %s FOR UPDATE",
                    (moment_id,),
                ).fetchone()
                if exists is None:
                    return jsonify({"error": "moment_not_found"}), 404
                # Přepsání = smazat staré klipy momentu a vložit nové.
                c.execute("DELETE FROM moment_clips WHERE moment_id = %s", (moment_id,))
                insert_clips(c, moment_id, clips)
                c.execute(
                    "UPDATE moments SET audio_marks = %s, updated_at = now() WHERE id = %s",
                    (Jsonb(marks), moment_id),
                )
        except psycopg.errors.UniqueViolation:
            # Některý z nových klipů je v jiném momentu (vrátilo se všechno,
            # moment zůstal jako před požadavkem).
            return jsonify({"error": "clip_in_moment"}), 409

    return jsonify({"id": moment_id}), 200


@bp.route("/api/moment", methods=["DELETE"])
@login_required
def moment_delete():
    """Zrušit moment. Klipy samotné zůstanou, jen přestanou být propojené.

    Query: ?id=<id momentu>
    Úspěch: 200 {"id": <id>}
    Chyby:  400 invalid_moment_id, 404 moment_not_found
    """
    try:
        moment_id = int(request.args.get("id", ""))
    except ValueError:
        return jsonify({"error": "invalid_moment_id"}), 400

    with config.pool.connection() as c:
        # moment_clips se smažou samy (ON DELETE CASCADE)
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
    """Odmítnout kandidáty („Nepatří do tohoto momentu“).

    Tělo: {"clip": "<public_id>", "candidates": ["<public_id>", ...]}
      clip       = klip, na který se uživatel dívá
      candidates = klipy, které k němu (nebo k jeho momentu) nepatří
    Uloží se dvojice (clip, kandidát). Kandidát se pak nenabízí, když je
    odmítnutý vůči kterémukoli klipu momentu (viz candidates_for_clip).
    Úspěch: 200 {"dismissed": [...]}
    Chyby:  400 invalid_request, 404 clip_not_found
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
                # ON CONFLICT DO NOTHING: odmítnout dvakrát není chyba.
                c.execute("""
                    INSERT INTO moment_dismissed (clip_id, candidate_id)
                    VALUES (%s, %s)
                    ON CONFLICT DO NOTHING
                """, (ids[clip_public_id], ids[public_id]))

    return jsonify({"dismissed": candidate_public_ids}), 200


@bp.route("/api/moment/dismiss", methods=["DELETE"])
@login_required
def moment_undismiss():
    """Vrátit odmítnuté kandidáty (tlačítko „Vrátit“).

    Query: ?clip=<public_id>&candidate=<public_id>&candidate=...
    Smaže odmítnutí kandidátů vůči klipu i vůči všem ostatním klipům jeho
    momentu (kandidát mohl být odmítnutý z pohledu jiného klipu momentu).
    Úspěch: 200 {"restored": [...]}
    Chyby:  400 invalid_request, 404 clip_not_found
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