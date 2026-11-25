from uuid import UUID

from flask import Blueprint, current_app, jsonify, request
from psycopg.errors import UniqueViolation

import config
from auth_helpers import login_required
from bot import is_discord_id

bp = Blueprint("tags", __name__)


@bp.route("/api/tags", methods=["GET"])
@login_required
def tags_get():
    """Vrátí seznam všech tagů."""
    """Vrátí seznam všech tagů i s jejich propojeními (`links`, prázdné = žádné)."""
    with config.pool.connection() as c:
        tags = c.execute("""
            SELECT t.id, t.label, t.category, t.text_color, t.background_color,
                   -- Propojení tagu jako JSON seznam: [{"id", "kind", "external_id"}].
                   -- FILTER: tag bez propojení by jinak měl [null].
                   COALESCE(
                       json_agg(
                           json_build_object('id', l.id, 'kind', l.kind, 'external_id', l.external_id)
                           ORDER BY l.id
                       ) FILTER (WHERE l.id IS NOT NULL),
                       '[]'
                   ) AS links
            FROM tags t
            LEFT JOIN tag_links l ON l.tag_id = t.id
            GROUP BY t.id
            ORDER BY t.category, t.label
        """).fetchall()
    return jsonify(tags), 200


@bp.route("/api/tags", methods=["POST"])
@login_required
def tag_create():
    """Vytvoří nový tag."""
    data = request.json or {}

    label = data.get("label")
    category = data.get("category")
    text_color = data.get("text_color")
    background_color = data.get("background_color")

    # 1. Kontrola povinných údajů
    if not isinstance(label, str) or not label.strip():
        return jsonify({"error": "Chybí povinný parametr: label"}), 400

    if not isinstance(category, str) or not category.strip():
        return jsonify({"error": "Chybí povinný parametr: category"}), 400

    if not isinstance(text_color, str) or not text_color.strip():
        return jsonify({"error": "Chybí povinný parametr: text_color"}), 400

    if not isinstance(background_color, str) or not background_color.strip():
        return jsonify({"error": "Chybí povinný parametr: background_color"}), 400

    label = label.strip()
    category = category.strip().lower()
    text_color = text_color.strip().lower()
    background_color = background_color.strip().lower()

    # 2. Kontrola délky a povolené kategorie
    if len(label) > 32:
        return jsonify({"error": "Label může mít maximálně 32 znaků."}), 400

    if category not in config.ALLOWED_TAG_CATEGORIES:
        return jsonify({
            "error": f"Kategorie musí být jedna z: {config.ALLOWED_TAG_CATEGORIES} "
        }), 400

    # 3. Kontrola barev
    for color_name, color_value in (
        ("text_color", text_color),
        ("background_color", background_color),
    ):
        if (
            len(color_value) != 7
            or not color_value.startswith("#")
            or any(ch not in "0123456789abcdef" for ch in color_value[1:])
        ):
            return jsonify({
                "error": f"{color_name} musí být ve formátu #RRGGBB."
            }), 400

    # 4. Vložení do databáze
    try:
        with config.pool.connection() as c:
            tag = c.execute("""
                INSERT INTO tags (label, category, text_color, background_color)
                VALUES (%s, %s, %s, %s)
                RETURNING id, label, category, text_color, background_color
            """, (label, category, text_color, background_color)).fetchone()

        return jsonify(tag), 201

    except UniqueViolation:
        return jsonify({
            "error": "Tag s tímto názvem už existuje."
        }), 409

    except Exception:
        current_app.logger.exception("Nepodařilo se vytvořit tag.")
        return jsonify({
            "error": "Tag se nepodařilo vytvořit."
        }), 500


@bp.route("/api/tag", methods=["GET"])
@login_required
def tag_get():
    """Vrátí info o jednom tagu."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "Chybí nebo je neplatný parametr: t"
        }), 400

    with config.pool.connection() as c:
        tag = c.execute("""
            SELECT id, label, category, text_color, background_color
            FROM tags
            WHERE id = %s
        """, (tag_id,)).fetchone()

    if tag is None:
        return jsonify({"error": "Tag nebyl nalezen."}), 404

    return jsonify(tag), 200


@bp.route("/api/tag", methods=["PUT"])
@login_required
def tag_update():
    """Upraví existující tag."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "Chybí nebo je neplatný parametr: t"
        }), 400

    data = request.json or {}

    label = data.get("label")
    category = data.get("category")
    text_color = data.get("text_color")
    background_color = data.get("background_color")

    # 1. Kontrola povinných údajů
    if not isinstance(label, str) or not label.strip():
        return jsonify({"error": "Chybí povinný parametr: label"}), 400

    if not isinstance(category, str) or not category.strip():
        return jsonify({"error": "Chybí povinný parametr: category"}), 400

    if not isinstance(text_color, str) or not text_color.strip():
        return jsonify({"error": "Chybí povinný parametr: text_color"}), 400

    if not isinstance(background_color, str) or not background_color.strip():
        return jsonify({"error": "Chybí povinný parametr: background_color"}), 400

    label = label.strip()
    category = category.strip().lower()
    text_color = text_color.strip().lower()
    background_color = background_color.strip().lower()

    # 2. Kontrola délky a povolené kategorie
    if len(label) > 32:
        return jsonify({"error": "Label může mít maximálně 32 znaků."}), 400

    if category not in config.ALLOWED_TAG_CATEGORIES:
        return jsonify({
            "error": f"Kategorie musí být jedna z: {config.ALLOWED_TAG_CATEGORIES}"
        }), 400

    # 3. Kontrola barev
    for color_name, color_value in (
        ("text_color", text_color),
        ("background_color", background_color),
    ):
        if (
            len(color_value) != 7
            or not color_value.startswith("#")
            or any(ch not in "0123456789abcdef" for ch in color_value[1:])
        ):
            return jsonify({
                "error": f"{color_name} musí být ve formátu #RRGGBB."
            }), 400

    # 4. Úprava v databázi
    try:
        with config.pool.connection() as c:
            tag = c.execute("""
                UPDATE tags
                SET label = %s,
                    category = %s,
                    text_color = %s,
                    background_color = %s
                WHERE id = %s
                RETURNING id, label, category, text_color, background_color
            """, (label, category, text_color, background_color, tag_id)).fetchone()
            # Propojení, která k nové kategorii nepatří (např. člověk u tagu,
            # který už není members), smažeme. Auto-tagging by je jinak dál používal.
            allowed_kinds = []
            for kind, settings in config.TAG_LINK_KINDS.items():
                if settings["category"] == category:
                    allowed_kinds.append(kind)

            # "kind <> ALL(seznam)" = kind není nic ze seznamu
            c.execute(
                "DELETE FROM tag_links WHERE tag_id = %s AND kind <> ALL(%s)",
                (tag_id, allowed_kinds),
            )

        if tag is None:
            return jsonify({"error": "Tag nebyl nalezen."}), 404

        return jsonify(tag), 200

    except UniqueViolation:
        return jsonify({
            "error": "Tag s tímto názvem už existuje."
        }), 409

    except Exception:
        current_app.logger.exception("Nepodařilo se upravit tag.")
        return jsonify({
            "error": "Tag se nepodařilo upravit."
        }), 500


@bp.route("/api/tag", methods=["DELETE"])
@login_required
def tag_delete():
    """Smaže tag a všechny jeho vazby na klipy."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "Chybí nebo je neplatný parametr: t"
        }), 400

    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 1. Nejdřív smažeme vazby v clips_tags
                c.execute(
                    "DELETE FROM clips_tags WHERE tag_id = %s",
                    (tag_id,),
                )

                # 2. Potom samotný tag
                deleted = c.execute(
                    "DELETE FROM tags WHERE id = %s RETURNING id",
                    (tag_id,),
                ).fetchone()

    except Exception:
        current_app.logger.exception("Nepodařilo se smazat tag.")
        return jsonify({
            "error": "Tag se nepodařilo smazat."
        }), 500

    if deleted is None:
        return jsonify({"error": "Tag nebyl nalezen."}), 404

    return jsonify({
        "message": "Tag byl smazán.",
        "id": tag_id,
    }), 200


@bp.route("/api/clip/tags", methods=["POST"])
@login_required
def clip_tags_set():
    """Nahradí tagy klipu. Prázdné pole tagy odebere."""
    data = request.json or {}
    public_id = data.get("public_id")
    tag_ids = data.get("tag_ids")

    if not public_id:
        return jsonify({"error": "Chybí povinný parametr: public_id"}), 400

    try:
        public_id = str(UUID(public_id))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "Neplatné nebo chybějící public_id."}), 400

    if not isinstance(tag_ids, list):
        return jsonify({"error": "Parametr 'tag_ids' musí být pole."}), 400

    # Převedeme ID na čísla a odstraníme duplicity
    clean_tag_ids = []
    for tag_id in tag_ids:
        try:
            tag_id = int(tag_id)
        except (TypeError, ValueError):
            return jsonify({
                "error": "Všechny hodnoty v 'tag_ids' musí být čísla."
            }), 400

        if tag_id not in clean_tag_ids:
            clean_tag_ids.append(tag_id)

    try:
        with config.pool.connection() as c:
            clip = c.execute(
                "SELECT id FROM clips WHERE public_id = %s",
                (public_id,),
            ).fetchone()

            if clip is None:
                return jsonify({"error": "Klip nebyl nalezen."}), 404

            # Ověříme, že všechny tagy existují
            if clean_tag_ids:
                found = c.execute(
                    "SELECT id FROM tags WHERE id = ANY(%s)",
                    (clean_tag_ids,),
                ).fetchall()
                found_ids = {row["id"] for row in found}
                missing = [
                    tag_id for tag_id in clean_tag_ids
                    if tag_id not in found_ids
                ]

                if missing:
                    return jsonify({
                        "error": f"Tagy neexistují: {', '.join(str(tag_id) for tag_id in missing)}"
                    }), 400

            with c.transaction():
                # 1. Smažeme staré vazby klipu
                c.execute(
                    "DELETE FROM clips_tags WHERE clip_id = %s",
                    (clip["id"],),
                )

                # 2. Vložíme nové vazby
                for tag_id in clean_tag_ids:
                    c.execute(
                        "INSERT INTO clips_tags (clip_id, tag_id) VALUES (%s, %s)",
                        (clip["id"], tag_id),
                    )

        return jsonify({
            "message": "Tagy klipu byly uloženy.",
            "public_id": public_id,
            "tag_ids": clean_tag_ids,
        }), 200

    except Exception:
        current_app.logger.exception("Nepodařilo se uložit tagy klipu.")
        return jsonify({
            "error": "Tagy klipu se nepodařilo uložit."
        }), 500

# ==============================================================================
# Propojení tagů s Discordem (tabulka tag_links)
# ==============================================================================
# Propojený tag najde auto-tagging: když byl člověk nebo hra v reportu
# od bota, dostane klip tag, který k nim patří.
# Druhy propojení a jejich kategorie jsou v config.TAG_LINK_KINDS.
# Jedna věc patří nejvýš jednomu tagu (UNIQUE v databázi). Člověk je
# u tagu nejvýš jeden, her může mít tag víc (např. CS:GO i CS2).

def clean_external_id(kind, external_id):
    """Vrátí external_id v podobě, v jaké se ukládá, nebo None, když je neplatné.

    Každý druh propojení tu má svoji kontrolu. Při přidání nového druhu
    do config.TAG_LINK_KINDS sem doplň, jak vypadá jeho ID.
    """
    if not isinstance(external_id, str):
        return None
    external_id = external_id.strip()

    if kind == "user" or kind == "game":
        # Discord ID člověka / hry
        if not is_discord_id(external_id):
            return None
        return external_id

    if kind == "game_name":
        # Názvy porovnáváme bez ohledu na velikost písmen ("VALORANT" = "Valorant").
        external_id = external_id.lower()
        if len(external_id) == 0 or len(external_id) > 400:
            return None
        return external_id

    # Druh, který tu ještě nemá kontrolu: radši odmítneme.
    return None


@bp.route("/api/discord/members", methods=["GET"])
@login_required
def discord_members_get():
    """Vrátí členy Discord serveru (seznam od bota) pro výběr člověka u tagu.

    U každého je i `tag_id`: tag, se kterým je člověk propojený (nebo null).
    Hledání podle jména dělá frontend sám, seznam je malý.
    """
    with config.pool.connection() as c:
        members = c.execute("""
            SELECT m.discord_uid, m.username, m.nickname, m.avatar_url, l.tag_id
            FROM discord_members m
            LEFT JOIN tag_links l
                ON l.kind = 'user' AND l.external_id = m.discord_uid
            ORDER BY lower(m.nickname)
        """).fetchall()
    return jsonify(members), 200


@bp.route("/api/tag/link", methods=["POST"])
@login_required
def tag_link_create():
    """Propojí tag s člověkem nebo hrou z Discordu.

    Vstup: {"tag_id": 5, "kind": "user", "external_id": "123…", "force": false}

    Když už věc patří jinému tagu, vrátí 409 a ten tag, aby se frontend
    mohl zeptat „Přesunout z tagu X?“. S "force": true ji přesune sem.
    """
    data = request.get_json(silent=True) or {}
    tag_id = data.get("tag_id")
    kind = data.get("kind")
    force = data.get("force") is True

    # 1. Kontrola vstupu
    if not isinstance(tag_id, int):
        return jsonify({"error": "Chybí nebo je neplatný parametr: tag_id"}), 400

    if kind not in config.TAG_LINK_KINDS:
        return jsonify({
            "error": f"kind musí být jeden z: {list(config.TAG_LINK_KINDS)}"
        }), 400

    external_id = clean_external_id(kind, data.get("external_id"))
    if external_id is None:
        return jsonify({"error": "Chybí nebo je neplatný parametr: external_id"}), 400

    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 2. Tag musí existovat a mít správnou kategorii
                #    (člověk jen k members, hra jen ke games).
                tag = c.execute(
                    "SELECT id, category FROM tags WHERE id = %s",
                    (tag_id,),
                ).fetchone()

                if tag is None:
                    return jsonify({"error": "Tag nebyl nalezen."}), 404

                required_category = config.TAG_LINK_KINDS[kind]["category"]
                if tag["category"] != required_category:
                    return jsonify({
                        "error": f"Tohle propojení jde jen u tagů kategorie {required_category}."
                    }), 400

                # 3. Člověk musí být na Discord serveru (podle seznamu od bota).
                if kind == "user":
                    member = c.execute(
                        "SELECT 1 FROM discord_members WHERE discord_uid = %s",
                        (external_id,),
                    ).fetchone()

                    if member is None:
                        return jsonify({"error": "Tenhle člověk není na Discord serveru."}), 400

                # 4. Patří už ta věc nějakému tagu?
                existing = c.execute("""
                    SELECT l.id, l.tag_id, t.label
                    FROM tag_links l
                    JOIN tags t ON t.id = l.tag_id
                    WHERE l.kind = %s AND l.external_id = %s
                """, (kind, external_id)).fetchone()

                if existing and existing["tag_id"] == tag_id:
                    # Už je propojená s tímhle tagem, není co měnit.
                    return jsonify({
                        "id": existing["id"],
                        "tag_id": tag_id,
                        "kind": kind,
                        "external_id": external_id,
                    }), 200

                if existing and not force:
                    return jsonify({
                        "error": "Tohle už je propojené s jiným tagem.",
                        "tag": {"id": existing["tag_id"], "label": existing["label"]},
                    }), 409

                # 5. Druh, kterého smí mít tag jen jedno propojení (člověk):
                #    předchozí propojení tohohle druhu u tagu zrušíme.
                if config.TAG_LINK_KINDS[kind]["one_per_tag"]:
                    c.execute(
                        "DELETE FROM tag_links WHERE tag_id = %s AND kind = %s",
                        (tag_id, kind),
                    )

                # 6. Uložení. S force propojení přesuneme z jiného tagu sem.
                if existing:
                    link = c.execute("""
                        UPDATE tag_links
                        SET tag_id = %s, created_at = now()
                        WHERE id = %s
                        RETURNING id, tag_id, kind, external_id
                    """, (tag_id, existing["id"])).fetchone()
                else:
                    link = c.execute("""
                        INSERT INTO tag_links (tag_id, kind, external_id)
                        VALUES (%s, %s, %s)
                        RETURNING id, tag_id, kind, external_id
                    """, (tag_id, kind, external_id)).fetchone()

        return jsonify(link), 201

    except UniqueViolation:
        # Stejnou věc ve stejnou chvíli propojil někdo jiný.
        return jsonify({
            "error": "Tohle mezitím propojil někdo jiný. Zkus to znovu."
        }), 409

    except Exception:
        current_app.logger.exception("Nepodařilo se propojit tag.")
        return jsonify({"error": "Tag se nepodařilo propojit."}), 500


@bp.route("/api/tag/link", methods=["DELETE"])
@login_required
def tag_link_delete():
    """Zruší jedno propojení tagu (tag samotný zůstane)."""
    link_id = request.args.get("id", type=int)

    if not link_id:
        return jsonify({"error": "Chybí nebo je neplatný parametr: id"}), 400

    with config.pool.connection() as c:
        deleted = c.execute(
            "DELETE FROM tag_links WHERE id = %s RETURNING id",
            (link_id,),
        ).fetchone()

    if deleted is None:
        return jsonify({"error": "Propojení nebylo nalezeno."}), 404

    return jsonify({"message": "Propojení bylo zrušeno.", "id": link_id}), 200

# ==============================================================================
# Přesun klipů z jednoho tagu do druhého (migrace tagu)
# ==============================================================================
# Všechny klipy se zdrojovým tagem dostanou cílový tag a zdrojový ztratí.
# Propojení s Discordem se přesunou taky (jen ta, která k cílovému tagu pasují).
# Zdrojový tag zůstane (prázdný). Smazat ho může frontend potom přes
# DELETE /api/tag, když uživatel zaškrtne „Po přesunu tag smazat“.

@bp.route("/api/tag/migrate", methods=["GET"])
@login_required
def tag_migrate_preview():
    """Náhled přesunu: kolik klipů se přesune a kolik jich pak bude mít cílový tag.

    Parametry: ?from=<zdrojový tag>&to=<cílový tag>
    Frontend čísla ukáže před potvrzením. Nic se nemění.
    """
    source_id = request.args.get("from", type=int)
    target_id = request.args.get("to", type=int)

    if not source_id or not target_id or source_id == target_id:
        return jsonify({"error": "Zadej dva různé tagy: from a to."}), 400

    with config.pool.connection() as c:
        found = c.execute(
            "SELECT count(*) AS n FROM tags WHERE id IN (%s, %s)",
            (source_id, target_id),
        ).fetchone()

        if found["n"] != 2:
            return jsonify({"error": "Tag nebyl nalezen."}), 404

        counts = c.execute("""
            SELECT
                -- klipy se zdrojovým tagem (ty se přesunou)
                count(*) FILTER (WHERE tag_id = %(source)s) AS source_clips,
                -- klipy, které už teď mají cílový tag
                count(*) FILTER (WHERE tag_id = %(target)s) AS target_clips,
                -- klipy s cílovým tagem po přesunu: klip, který má oba tagy,
                -- se počítá jen jednou
                count(DISTINCT clip_id) AS target_clips_after
            FROM clips_tags
            WHERE tag_id IN (%(source)s, %(target)s)
        """, {"source": source_id, "target": target_id}).fetchone()

    return jsonify(counts), 200


@bp.route("/api/tag/migrate", methods=["POST"])
@login_required
def tag_migrate():
    """Přesune klipy (a propojení s Discordem) ze zdrojového tagu do cílového.

    Vstup: {"from": 4, "to": 7}
    Všechno proběhne v jedné transakci: buď se přesune všechno, nebo nic.
    """
    data = request.get_json(silent=True) or {}
    source_id = data.get("from")
    target_id = data.get("to")

    # 1. Kontrola vstupu
    if not isinstance(source_id, int) or not isinstance(target_id, int) or source_id == target_id:
        return jsonify({"error": "Zadej dva různé tagy: from a to."}), 400

    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 2. Oba tagy musí existovat
                source = c.execute("SELECT id FROM tags WHERE id = %s", (source_id,)).fetchone()
                target = c.execute("SELECT id, category FROM tags WHERE id = %s", (target_id,)).fetchone()

                if source is None or target is None:
                    return jsonify({"error": "Tag nebyl nalezen."}), 404

                # 3. Klipům se zdrojovým tagem přidáme cílový. Klip, který cílový
                #    tag už má, se přeskočí (ON CONFLICT), takže se nic nezdvojí.
                c.execute("""
                    INSERT INTO clips_tags (clip_id, tag_id)
                    SELECT clip_id, %s FROM clips_tags WHERE tag_id = %s
                    ON CONFLICT DO NOTHING
                """, (target_id, source_id))

                # 4. Zdrojový tag z klipů odebereme. rowcount = kolik klipů ho mělo.
                moved_clips = c.execute(
                    "DELETE FROM clips_tags WHERE tag_id = %s",
                    (source_id,),
                ).rowcount

                # 5. Propojení s Discordem přesuneme taky, ale jen ta, která
                #    k cílovému tagu pasují. Ostatní zůstanou u zdrojového tagu
                #    (a se smazáním tagu zmizí).
                links = c.execute(
                    "SELECT id, kind FROM tag_links WHERE tag_id = %s",
                    (source_id,),
                ).fetchall()

                moved_links = 0
                for link in links:
                    settings = config.TAG_LINK_KINDS.get(link["kind"])

                    # Jiná kategorie (např. člověk a cílový tag je hra): nechat.
                    if settings is None or settings["category"] != target["category"]:
                        continue

                    # Cílový tag už má člověka: druhého mu nepřidáme.
                    if settings["one_per_tag"]:
                        already = c.execute(
                            "SELECT 1 FROM tag_links WHERE tag_id = %s AND kind = %s",
                            (target_id, link["kind"]),
                        ).fetchone()
                        if already:
                            continue

                    c.execute(
                        "UPDATE tag_links SET tag_id = %s WHERE id = %s",
                        (target_id, link["id"]),
                    )
                    moved_links += 1

        return jsonify({"moved_clips": moved_clips, "moved_links": moved_links}), 200

    except Exception:
        current_app.logger.exception("Nepodařilo se přesunout klipy mezi tagy.")
        return jsonify({"error": "Klipy se nepodařilo přesunout."}), 500