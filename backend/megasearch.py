"""
Megasearch – jeden endpoint pro výpis, hledání a filtrování klipů.

GET /api/clips/search
    q              text; fuzzy hledání (překlepy, bez diakritiky) v názvu,
                   tagech, jménu vlastníka a popisu
    tags           ID tagů oddělená čárkou; NEfiltrují, jen řadí výš klipy,
                   které jich mají víc (klip bez žádného z nich vypadne)
    owners         Discord ID vlastníků oddělená čárkou (tvrdý filtr)
    has_tags       ID tagů oddělená čárkou; tvrdý filtr, klip musí mít
                   všechny (stránka tagu); na rozdíl od `tags` neřadí
    clipped_from, clipped_to     rozsah data klipu (ISO s časovou zónou;
    uploaded_from, uploaded_to   „from“ včetně, „to“ bez)
    multipov       1 = jen klipy v momentu, 0 = jen mimo moment
    status         uploaded | ready  (uploaded = ještě neupravený)
    trimmed        1 = oříznutý, 0 = neoříznutý
    visibility     public | private  (podle can_be_public)
    sort           relevance | uploaded | clipped
                   (výchozí: relevance, když je q nebo tags, jinak uploaded)
    order          desc | asc   (jen pro uploaded/clipped; výchozí desc)
    count          1–32 (výchozí 24)
    cursor         `next_cursor` z předchozí stránky
    total          1 = přidat `total` (počet všech výsledků; jen bez kurzoru)
    facets         tags,owners = přidat počty klipů po tagech / autorech
                   pro stejné filtry (na počty u tagů a lidí bez stahování
                   všech klipů); s count=0 se klipy vůbec nenačítají

Odpověď: {"clips": [...], "next_cursor": "..." | null,
          "total": 123, "facets": {"tags": {"3": 21}, "owners": {"<uid>": 34}}}
(`total` a `facets` jen když se o ně požádá)

Stránkování:
  - uploaded/clipped: kurzor = poslední hodnota řazení + public_id
    (klip nahraný mezitím nahoru nezpůsobí duplicity)
  - relevance: kurzor = počet už vrácených klipů (offset); výsledky nejsou
    seřazené podle času, takže „starší než X“ by přeskakovalo
Kurzor je pro frontend neprůhledný řetězec, jen ho pošle zpátky.

Vyžaduje extenze pg_trgm, unaccent a funkci cs_fold
(deploy/migrations/2026-12-03_megasearch.sql).
"""

import base64
import json
import re
from datetime import datetime
from uuid import UUID

from botocore.exceptions import BotoCoreError, ClientError
from flask import Blueprint, current_app, jsonify, request

import config
from auth_helpers import discord_avatar_url, login_required

bp = Blueprint("megasearch", __name__)

DEFAULT_COUNT = 24
MAX_COUNT = 32
MAX_WORDS = 8
MAX_TAGS = 50
MAX_OWNERS = 50

# Slovo dotazu se počítá jako shoda, když je aspoň takhle podobné
# (word_similarity: 1 = přesně obsažené, 0 = nic společného).
# Nižší = víc výsledků i při hrubých překlepech, ale víc šumu.
WORD_THRESHOLD = 0.3

# Váhy polí: shoda v názvu nebo tagu je víc než shoda v popisu.
W_TITLE = 1.0
W_TAGS = 1.0
W_OWNER = 0.9
W_DESC = 0.7

# Oříznutí: start/konec se liší od celé délky aspoň o tolik sekund
# (časy jsou float, takže ne přesné porovnání).
TRIM_EPSILON = 0.05

SORTS = ("relevance", "uploaded", "clipped")
FACETS = ("tags", "owners")


class BadRequest(Exception):
    pass


# ==============================================================================
# Parsování parametrů
# ==============================================================================
def _arg(name):
    value = request.args.get(name)
    return value.strip() if value and value.strip() else None


def _parse_time(name):
    value = _arg(name)
    if value is None:
        return None
    try:
        parsed = datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        parsed = None
    if parsed is None or parsed.tzinfo is None:
        raise BadRequest(f"Parametr '{name}' musí být platný ISO čas včetně časové zóny.")
    return parsed


def _parse_bool(name):
    value = _arg(name)
    if value is None:
        return None
    if value in ("1", "true"):
        return True
    if value in ("0", "false"):
        return False
    raise BadRequest(f"Parametr '{name}' musí být 1 nebo 0.")


def _parse_list(name, limit, cast):
    value = _arg(name)
    if value is None:
        return []
    items = []
    for part in value.split(","):
        part = part.strip()
        if not part:
            continue
        try:
            items.append(cast(part))
        except ValueError:
            raise BadRequest(f"Parametr '{name}' obsahuje neplatnou hodnotu.")
    if len(items) > limit:
        raise BadRequest(f"Parametr '{name}' může mít nejvýš {limit} hodnot.")
    return list(dict.fromkeys(items))


def _parse_discord_uid(value):
    if not value.isdigit():
        raise ValueError()
    return value


def _parse_words(q):
    if not q:
        return []
    # Slova bez interpunkce; normalizaci (diakritika, velikost) dělá DB přes cs_fold.
    words = [w for w in re.split(r"[\s,.;:!?\"'()\[\]{}]+", q) if w]
    # Jednopísmenná slova by se shodovala skoro se vším; nechá se jen samotné.
    if len(words) > 1:
        words = [w for w in words if len(w) > 1] or words
    return list(dict.fromkeys(words))[:MAX_WORDS]


def _encode_cursor(data):
    raw = json.dumps(data, separators=(",", ":")).encode()
    return base64.urlsafe_b64encode(raw).decode().rstrip("=")


def _decode_cursor(value, sort):
    try:
        raw = base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))
        data = json.loads(raw)
        if not isinstance(data, dict) or data.get("s") != sort:
            raise ValueError()
        if sort == "relevance":
            offset = int(data["o"])
            if offset < 0:
                raise ValueError()
            return {"offset": offset}
        when = datetime.fromisoformat(data["t"])
        if when.tzinfo is None:
            raise ValueError()
        return {"time": when, "public_id": str(UUID(data["id"]))}
    except (ValueError, KeyError, TypeError, json.JSONDecodeError):
        raise BadRequest("Neplatný kurzor (změnilo se řazení?). Načti výsledky znovu.")


def _parse_params():
    facets = _parse_list("facets", len(FACETS), str)
    if any(f not in FACETS for f in facets):
        raise BadRequest("Parametr 'facets' může obsahovat jen tags a owners.")
    want_total = _parse_bool("total") and not _arg("cursor")
    try:
        # count=0 jen když se chce total nebo facets (klipy samotné se nenačtou).
        count = max(0 if facets or want_total else 1, min(MAX_COUNT, int(request.args.get("count", DEFAULT_COUNT))))
    except (ValueError, TypeError):
        raise BadRequest("Parametr 'count' musí být platné číslo.")

    words = _parse_words(_arg("q"))
    tag_ids = _parse_list("tags", MAX_TAGS, int)
    owners = _parse_list("owners", MAX_OWNERS, _parse_discord_uid)
    has_tags = _parse_list("has_tags", MAX_TAGS, int)

    sort = _arg("sort") or ("relevance" if words or tag_ids else "uploaded")
    if sort not in SORTS:
        raise BadRequest("Parametr 'sort' musí být relevance, uploaded nebo clipped.")
    # Relevance bez hledání nemá podle čeho řadit → nejnovější.
    if sort == "relevance" and not words and not tag_ids:
        sort = "uploaded"

    order = _arg("order") or "desc"
    if order not in ("desc", "asc"):
        raise BadRequest("Parametr 'order' musí být desc nebo asc.")

    status = _arg("status")
    if status is not None and status not in ("uploaded", "ready"):
        raise BadRequest("Parametr 'status' musí být uploaded nebo ready.")

    visibility = _arg("visibility")
    if visibility is not None and visibility not in ("public", "private"):
        raise BadRequest("Parametr 'visibility' musí být public nebo private.")

    cursor = _arg("cursor")
    return {
        "count": count,
        "words": words,
        "tag_ids": tag_ids,
        "owners": owners,
        "has_tags": has_tags,
        "clipped_from": _parse_time("clipped_from"),
        "clipped_to": _parse_time("clipped_to"),
        "uploaded_from": _parse_time("uploaded_from"),
        "uploaded_to": _parse_time("uploaded_to"),
        "multipov": _parse_bool("multipov"),
        "status": status,
        "trimmed": _parse_bool("trimmed"),
        "visibility": visibility,
        "total": want_total,
        "facets": facets,
        "sort": sort,
        "order": order,
        "cursor": _decode_cursor(cursor, sort) if cursor else None,
    }


# ==============================================================================
# SQL
# ==============================================================================
# Jeden dotaz = jeden round-trip do DB (na Azure ~40 ms), proto jsou tagy
# přibalené rovnou jako JSON a ne druhým dotazem.
#
# `base`   – klipy po tvrdých filtrech + normalizované texty pro hledání
# `scored` – skóre textu (součet nejlepší shody každého slova přes pole)
#            a počet shodných tagů
CTE_SQL = """
WITH base AS (
    SELECT
        c.id, c.public_id, c.owner_discord_uid, c.title, c.description,
        c.duration, c.start_time, c.end_time, c.clipped_at, c.uploaded_at,
        c.filename, c.status, c.can_be_public, c.thumbnail_key,
        COALESCE(c.clipped_at, c.uploaded_at) AS clipped_sort,
        u.username AS owner_username, u.global_name AS owner_global_name,
        u.avatar_hash AS owner_avatar_hash,
        mc.moment_id,
        (SELECT count(*) FROM moment_clips m2 WHERE m2.moment_id = mc.moment_id) AS pov_count,
        COALESCE(tg.tags, '[]'::json) AS tags,
        COALESCE(tg.tag_ids, ARRAY[]::bigint[]) AS tag_ids,
        public.cs_fold(COALESCE(c.title, '')) AS f_title,
        public.cs_fold(COALESCE(c.description, '')) AS f_desc,
        public.cs_fold(COALESCE(tg.labels, '')) AS f_tags,
        public.cs_fold(concat_ws(' ', u.global_name, u.username, dm.nickname, dm.username)) AS f_owner
    FROM clips c
    LEFT JOIN users u ON u.discord_uid = c.owner_discord_uid
    LEFT JOIN discord_members dm ON dm.discord_uid = c.owner_discord_uid
    LEFT JOIN moment_clips mc ON mc.clip_id = c.id
    LEFT JOIN LATERAL (
        SELECT
            json_agg(json_build_object(
                'id', t.id, 'label', t.label, 'category', t.category,
                'text_color', t.text_color, 'background_color', t.background_color
            ) ORDER BY t.category, t.label) AS tags,
            array_agg(t.id) AS tag_ids,
            string_agg(t.label, ' ') AS labels
        FROM clips_tags ct
        JOIN tags t ON t.id = ct.tag_id
        WHERE ct.clip_id = c.id
    ) tg ON true
    WHERE {filters}
),
scored AS (
    SELECT
        b.*,
        (
            SELECT COALESCE(sum(best) FILTER (WHERE best >= %(threshold)s), 0)
            FROM (
                SELECT greatest(
                    public.word_similarity(w, b.f_title) * %(w_title)s,
                    public.word_similarity(w, b.f_tags) * %(w_tags)s,
                    public.word_similarity(w, b.f_owner) * %(w_owner)s,
                    public.word_similarity(w, b.f_desc) * %(w_desc)s
                ) AS best
                FROM (SELECT public.cs_fold(x) AS w FROM unnest(%(words)s::text[]) AS x) ws
            ) s
        ) AS text_score,
        cardinality(ARRAY(
            SELECT unnest(b.tag_ids) INTERSECT SELECT unnest(%(tag_ids)s::bigint[])
        )) AS tag_hits
    FROM base b
)
"""

LIST_SQL = CTE_SQL + """
SELECT *,{total}
    -- Obě části 0–1: podíl nalezených slov a podíl shodných tagů
    (text_score / GREATEST(cardinality(%(words)s::text[]), 1)
     + tag_hits::float / GREATEST(cardinality(%(tag_ids)s::bigint[]), 1)) AS score
FROM scored
WHERE {match}
ORDER BY {order_by}
LIMIT %(limit)s {offset}
"""

# Počty po tagech / autorech pro stejné filtry a shodu (bez kurzoru a limitu).
FACET_SQL = {
    "tags": CTE_SQL + """
SELECT t AS key, count(*) AS n FROM scored, unnest(tag_ids) AS t
WHERE {match} GROUP BY t
""",
    "owners": CTE_SQL + """
SELECT owner_discord_uid AS key, count(*) AS n FROM scored
WHERE {match} GROUP BY owner_discord_uid
""",
}


def _build_query(p):
    filters = ["true"]
    params = {
        "threshold": WORD_THRESHOLD,
        "w_title": W_TITLE,
        "w_tags": W_TAGS,
        "w_owner": W_OWNER,
        "w_desc": W_DESC,
        # Slova normalizuje až SQL (cs_fold), stejně jako texty klipů.
        "words": p["words"],
        "tag_ids": p["tag_ids"],
        "limit": p["count"] + 1,  # +1 = poznáme, jestli je další stránka
    }

    if p["owners"]:
        filters.append("c.owner_discord_uid = ANY(%(owners)s)")
        params["owners"] = p["owners"]
    if p["has_tags"]:
        filters.append("COALESCE(tg.tag_ids, ARRAY[]::bigint[]) @> %(has_tags)s::bigint[]")
        params["has_tags"] = p["has_tags"]
    for field, column in (("clipped", "COALESCE(c.clipped_at, c.uploaded_at)"), ("uploaded", "c.uploaded_at")):
        if p[f"{field}_from"]:
            filters.append(f"{column} >= %({field}_from)s")
            params[f"{field}_from"] = p[f"{field}_from"]
        if p[f"{field}_to"]:
            filters.append(f"{column} < %({field}_to)s")
            params[f"{field}_to"] = p[f"{field}_to"]
    if p["multipov"] is not None:
        filters.append("mc.moment_id IS NOT NULL" if p["multipov"] else "mc.moment_id IS NULL")
    if p["status"]:
        filters.append("c.status = %(status)s")
        params["status"] = p["status"]
    if p["trimmed"] is not None:
        trimmed = (
            "(c.start_time > %(eps)s OR (c.duration IS NOT NULL AND c.end_time IS NOT NULL"
            " AND c.end_time < c.duration - %(eps)s))"
        )
        filters.append(trimmed if p["trimmed"] else f"NOT {trimmed}")
        params["eps"] = TRIM_EPSILON
    if p["visibility"] == "public":
        filters.append("c.can_be_public IS NOT FALSE")
    elif p["visibility"] == "private":
        filters.append("c.can_be_public IS FALSE")

    # Při hledání musí klip odpovídat aspoň jednomu slovu nebo mít aspoň jeden tag.
    match = []
    if p["words"]:
        match.append("text_score > 0")
    if p["tag_ids"]:
        match.append("tag_hits > 0")
    match_sql = "(" + " OR ".join(match) + ")" if match else "true"
    facet_sql = {f: FACET_SQL[f].format(filters=" AND ".join(filters), match=match_sql) for f in p["facets"]}

    offset_sql = ""
    if p["sort"] == "relevance":
        order_by = "score DESC, uploaded_at DESC, public_id DESC"
        if p["cursor"]:
            offset_sql = "OFFSET %(offset)s"
            params["offset"] = p["cursor"]["offset"]
    else:
        col = "uploaded_at" if p["sort"] == "uploaded" else "clipped_sort"
        direction = "DESC" if p["order"] == "desc" else "ASC"
        order_by = f"{col} {direction}, public_id {direction}"
        if p["cursor"]:
            op = "<" if p["order"] == "desc" else ">"
            match_sql += f" AND ({col}, public_id) {op} (%(c_time)s, %(c_id)s::uuid)"
            params["c_time"] = p["cursor"]["time"]
            params["c_id"] = p["cursor"]["public_id"]

    sql = LIST_SQL.format(
        filters=" AND ".join(filters),
        match=match_sql,
        order_by=order_by,
        offset=offset_sql,
        # Počet všech výsledků (okno přes celý výsledek před LIMIT).
        total="\n    count(*) OVER () AS total_count," if p["total"] else "",
    )
    return sql, params, facet_sql


# ==============================================================================
# Výstup
# ==============================================================================
def _thumbnail_url(clip):
    if not clip["thumbnail_key"]:
        return config.DEFAULT_THUMBNAIL_URL
    try:
        return config.s3_client.generate_presigned_url(
            "get_object",
            Params={"Bucket": config.S3_BUCKET, "Key": clip["thumbnail_key"]},
            ExpiresIn=3600,
        )
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se vygenerovat thumbnail URL.")
        return config.DEFAULT_THUMBNAIL_URL if clip["can_be_public"] else config.PRIVATE_PLACEHOLDER_URL


def _format_clip(row):
    return {
        "public_id": str(row["public_id"]),
        "owner_discord_uid": row["owner_discord_uid"],
        "title": row["title"],
        "description": row["description"],
        "duration": row["duration"],
        "start_time": row["start_time"],
        "end_time": row["end_time"],
        "clipped_at": row["clipped_at"].isoformat() if row["clipped_at"] else None,
        "uploaded_at": row["uploaded_at"].isoformat() if row["uploaded_at"] else None,
        "filename": row["filename"],
        "status": row["status"],
        "can_be_public": row["can_be_public"],
        "tags": row["tags"],
        # Multi-POV: jen ID momentu a počet pohledů (na štítek „3 POV“ v seznamu)
        "moment": None if row["moment_id"] is None else {"id": row["moment_id"], "pov_count": row["pov_count"]},
        "owner": {
            "discord_uid": row["owner_discord_uid"],
            "username": row["owner_username"],
            "global_name": row["owner_global_name"],
            "avatar_url": discord_avatar_url(row["owner_discord_uid"], row["owner_avatar_hash"]),
        },
        "thumbnail_url": _thumbnail_url(row),
    }


def _next_cursor(p, rows):
    last = rows[-1]
    if p["sort"] == "relevance":
        done = p["cursor"]["offset"] if p["cursor"] else 0
        return _encode_cursor({"s": "relevance", "o": done + len(rows)})
    when = last["uploaded_at"] if p["sort"] == "uploaded" else last["clipped_sort"]
    return _encode_cursor({"s": p["sort"], "t": when.isoformat(), "id": str(last["public_id"])})


# ==============================================================================
# Endpoint
# ==============================================================================
@bp.route("/api/clips/search", methods=["GET"])
@login_required
def clips_search():
    try:
        p = _parse_params()
    except BadRequest as e:
        return jsonify({"error": "invalid_param", "detail": str(e)}), 400

    sql, params, facet_sql = _build_query(p)
    facets = {}
    with config.pool.connection() as c:
        raw = c.execute(sql, params).fetchall() if p["count"] or p["total"] else []
        for name, fsql in facet_sql.items():
            facets[name] = {str(r["key"]): r["n"] for r in c.execute(fsql, params).fetchall()}

    has_more = p["count"] > 0 and len(raw) > p["count"]
    rows = raw[: p["count"]]

    out = {
        "clips": [_format_clip(r) for r in rows],
        "next_cursor": _next_cursor(p, rows) if has_more else None,
    }
    if p["total"]:
        out["total"] = raw[0]["total_count"] if raw else 0
    if facets:
        out["facets"] = facets
    return jsonify(out), 200
