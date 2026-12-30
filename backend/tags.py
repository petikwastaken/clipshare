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
    """Returns a list of all tags with their links (`links`, empty = none)."""
    with config.pool.connection() as c:
        tags = c.execute("""
            SELECT t.id, t.label, t.category, t.text_color, t.background_color,
                   -- Tag links as a JSON list: [{"id", "kind", "external_id"}].
                   -- FILTER: a tag without links would have [null] otherwise.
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
    """Creates a new tag."""
    data = request.json or {}

    label = data.get("label")
    category = data.get("category")
    text_color = data.get("text_color")
    background_color = data.get("background_color")

    # 1. Check the required fields
    if not isinstance(label, str) or not label.strip():
        return jsonify({"error": "invalid_label"}), 400

    if not isinstance(category, str) or not category.strip():
        return jsonify({"error": "invalid_category"}), 400

    if not isinstance(text_color, str) or not text_color.strip():
        return jsonify({"error": "invalid_color"}), 400

    if not isinstance(background_color, str) or not background_color.strip():
        return jsonify({"error": "invalid_color"}), 400

    label = label.strip()
    category = category.strip().lower()
    text_color = text_color.strip().lower()
    background_color = background_color.strip().lower()

    # 2. Check the length and allowed category
    if len(label) > 32:
        return jsonify({"error": "label_too_long"}), 400

    if category not in config.ALLOWED_TAG_CATEGORIES:
        return jsonify({
            "error": "invalid_category"
        }), 400

    # 3. Check the colors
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
                "error": "invalid_color"
            }), 400

    # 4. Insert into the database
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
            "error": "tag_exists"
        }), 409

    except Exception:
        current_app.logger.exception("Nepodařilo se vytvořit tag.")
        return jsonify({
            "error": "internal_error"
        }), 500


@bp.route("/api/tag", methods=["GET"])
@login_required
def tag_get():
    """Returns info about one tag."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "invalid_tag_id"
        }), 400

    with config.pool.connection() as c:
        tag = c.execute("""
            SELECT id, label, category, text_color, background_color
            FROM tags
            WHERE id = %s
        """, (tag_id,)).fetchone()

    if tag is None:
        return jsonify({"error": "tag_not_found"}), 404

    return jsonify(tag), 200


@bp.route("/api/tag", methods=["PUT"])
@login_required
def tag_update():
    """Edits an existing tag."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "invalid_tag_id"
        }), 400

    data = request.json or {}

    label = data.get("label")
    category = data.get("category")
    text_color = data.get("text_color")
    background_color = data.get("background_color")

    # 1. Check the required fields
    if not isinstance(label, str) or not label.strip():
        return jsonify({"error": "invalid_label"}), 400

    if not isinstance(category, str) or not category.strip():
        return jsonify({"error": "invalid_category"}), 400

    if not isinstance(text_color, str) or not text_color.strip():
        return jsonify({"error": "invalid_color"}), 400

    if not isinstance(background_color, str) or not background_color.strip():
        return jsonify({"error": "invalid_color"}), 400

    label = label.strip()
    category = category.strip().lower()
    text_color = text_color.strip().lower()
    background_color = background_color.strip().lower()

    # 2. Check the length and allowed category
    if len(label) > 32:
        return jsonify({"error": "label_too_long"}), 400

    if category not in config.ALLOWED_TAG_CATEGORIES:
        return jsonify({
            "error": "invalid_category"
        }), 400

    # 3. Check the colors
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
                "error": "invalid_color"
            }), 400

    # 4. Update in the database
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
            # Links that don't belong to the new category (e.g. a person on a tag
            # that is no longer members) get deleted. Auto-tagging would keep using them otherwise.
            allowed_kinds = []
            for kind, settings in config.TAG_LINK_KINDS.items():
                if settings["category"] == category:
                    allowed_kinds.append(kind)

            # "kind <> ALL(list)" = kind is nothing from the list
            c.execute(
                "DELETE FROM tag_links WHERE tag_id = %s AND kind <> ALL(%s)",
                (tag_id, allowed_kinds),
            )

        if tag is None:
            return jsonify({"error": "tag_not_found"}), 404

        return jsonify(tag), 200

    except UniqueViolation:
        return jsonify({
            "error": "tag_exists"
        }), 409

    except Exception:
        current_app.logger.exception("Nepodařilo se upravit tag.")
        return jsonify({
            "error": "internal_error"
        }), 500


@bp.route("/api/tag", methods=["DELETE"])
@login_required
def tag_delete():
    """Deletes a tag and all its links to clips."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "invalid_tag_id"
        }), 400

    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 1. First delete the links in clips_tags
                c.execute(
                    "DELETE FROM clips_tags WHERE tag_id = %s",
                    (tag_id,),
                )

                # 2. Then the tag itself
                deleted = c.execute(
                    "DELETE FROM tags WHERE id = %s RETURNING id",
                    (tag_id,),
                ).fetchone()

    except Exception:
        current_app.logger.exception("Nepodařilo se smazat tag.")
        return jsonify({
            "error": "internal_error"
        }), 500

    if deleted is None:
        return jsonify({"error": "tag_not_found"}), 404

    return jsonify({
        "message": "Tag byl smazán.",
        "id": tag_id,
    }), 200


@bp.route("/api/clip/tags", methods=["POST"])
@login_required
def clip_tags_set():
    """Replaces the clip's tags. An empty array removes the tags."""
    data = request.json or {}
    public_id = data.get("public_id")
    tag_ids = data.get("tag_ids")

    if not public_id:
        return jsonify({"error": "invalid_public_id"}), 400

    try:
        public_id = str(UUID(public_id))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "invalid_public_id"}), 400

    if not isinstance(tag_ids, list):
        return jsonify({"error": "invalid_tag_id"}), 400

    # Convert the IDs to numbers and remove duplicates
    clean_tag_ids = []
    for tag_id in tag_ids:
        try:
            tag_id = int(tag_id)
        except (TypeError, ValueError):
            return jsonify({
                "error": "invalid_tag_id"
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
                return jsonify({"error": "clip_not_found"}), 404

            # Check that all the tags exist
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
                        "error": "tag_not_found",
                        "tag_ids": missing,
                    }), 400

            with c.transaction():
                # 1. Delete the clip's old links
                c.execute(
                    "DELETE FROM clips_tags WHERE clip_id = %s",
                    (clip["id"],),
                )

                # 2. Insert the new links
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
            "error": "internal_error"
        }), 500

# ==============================================================================
# Linking tags with Discord (table tag_links)
# ==============================================================================
# Auto-tagging looks for the linked tag: when a person or game was in a report
# from the bot, the clip gets the tag that belongs to them.
# Kinds of links and their categories are in config.TAG_LINK_KINDS.
# One thing belongs to at most one tag (UNIQUE in the database). A tag has
# at most one person, but it can have more games (e.g. CS:GO and CS2).

def clean_external_id(kind, external_id):
    """Returns external_id the way it gets saved, or None when it's invalid.

    Every kind of link has its own check here. When you add a new kind
    to config.TAG_LINK_KINDS, add here what its ID looks like.
    """
    if not isinstance(external_id, str):
        return None
    external_id = external_id.strip()

    if kind == "user" or kind == "game":
        # Discord ID of a person / game
        if not is_discord_id(external_id):
            return None
        return external_id

    if kind == "game_name":
        # We compare names case-insensitively ("VALORANT" = "Valorant").
        external_id = external_id.lower()
        if len(external_id) == 0 or len(external_id) > 400:
            return None
        return external_id

    # A kind that has no check here yet: better to reject it.
    return None


@bp.route("/api/discord/members", methods=["GET"])
@login_required
def discord_members_get():
    """Returns the Discord server members (list from the bot) for picking a person for a tag.

    Each one also has `tag_id`: the tag the person is linked to (or null).
    The frontend does the search by name itself, the list is small.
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
    """Links a tag to a person or game from Discord.

    Input: {"tag_id": 5, "kind": "user", "external_id": "123...", "force": false}

    When the thing already belongs to another tag, it returns 409 and that tag, so the
    frontend can ask "Move it from tag X?". With "force": true it moves it here.
    """
    data = request.get_json(silent=True) or {}
    tag_id = data.get("tag_id")
    kind = data.get("kind")
    force = data.get("force") is True

    # 1. Check the input
    if not isinstance(tag_id, int):
        return jsonify({"error": "invalid_tag_id"}), 400

    if kind not in config.TAG_LINK_KINDS:
        return jsonify({
            "error": "invalid_link_kind"
        }), 400

    external_id = clean_external_id(kind, data.get("external_id"))
    if external_id is None:
        return jsonify({"error": "invalid_external_id"}), 400

    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 2. The tag has to exist and have the right category
                #    (a person only for members, a game only for games).
                tag = c.execute(
                    "SELECT id, category FROM tags WHERE id = %s",
                    (tag_id,),
                ).fetchone()

                if tag is None:
                    return jsonify({"error": "tag_not_found"}), 404

                required_category = config.TAG_LINK_KINDS[kind]["category"]
                if tag["category"] != required_category:
                    return jsonify({
                        "error": "wrong_tag_category",
                        "category": required_category,
                    }), 400

                # 3. The person has to be on the Discord server (based on the list from the bot).
                if kind == "user":
                    member = c.execute(
                        "SELECT 1 FROM discord_members WHERE discord_uid = %s",
                        (external_id,),
                    ).fetchone()

                    if member is None:
                        return jsonify({"error": "member_not_on_server"}), 400

                # 4. Does the thing already belong to some tag?
                existing = c.execute("""
                    SELECT l.id, l.tag_id, t.label
                    FROM tag_links l
                    JOIN tags t ON t.id = l.tag_id
                    WHERE l.kind = %s AND l.external_id = %s
                """, (kind, external_id)).fetchone()

                if existing and existing["tag_id"] == tag_id:
                    # It's already linked to this tag, nothing to change.
                    return jsonify({
                        "id": existing["id"],
                        "tag_id": tag_id,
                        "kind": kind,
                        "external_id": external_id,
                    }), 200

                if existing and not force:
                    return jsonify({
                        "error": "link_taken",
                        "tag": {"id": existing["tag_id"], "label": existing["label"]},
                    }), 409

                # 5. A kind the tag can only have one link of (person):
                #    remove the tag's previous link of this kind.
                if config.TAG_LINK_KINDS[kind]["one_per_tag"]:
                    c.execute(
                        "DELETE FROM tag_links WHERE tag_id = %s AND kind = %s",
                        (tag_id, kind),
                    )

                # 6. Save it. With force we move the link from the other tag here.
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
        # Someone else linked the same thing at the same moment.
        return jsonify({
            "error": "link_conflict"
        }), 409

    except Exception:
        current_app.logger.exception("Nepodařilo se propojit tag.")
        return jsonify({"error": "internal_error"}), 500


@bp.route("/api/tag/link", methods=["DELETE"])
@login_required
def tag_link_delete():
    """Removes one link of the tag (the tag itself stays)."""
    link_id = request.args.get("id", type=int)

    if not link_id:
        return jsonify({"error": "invalid_link_id"}), 400

    with config.pool.connection() as c:
        deleted = c.execute(
            "DELETE FROM tag_links WHERE id = %s RETURNING id",
            (link_id,),
        ).fetchone()

    if deleted is None:
        return jsonify({"error": "link_not_found"}), 404

    return jsonify({"message": "Propojení bylo zrušeno.", "id": link_id}), 200

# ==============================================================================
# Moving clips from one tag to another (tag migration)
# ==============================================================================
# All clips with the source tag get the target tag and lose the source one.
# Links with Discord are moved too (only the ones that fit the target tag).
# The source tag stays (empty). The frontend can delete it afterwards with
# DELETE /api/tag when the user checks "Delete the tag after moving".

@bp.route("/api/tag/migrate", methods=["GET"])
@login_required
def tag_migrate_preview():
    """Preview of the move: how many clips will move and how many the target tag will have then.

    Parameters: ?from=<source tag>&to=<target tag>
    The frontend shows the numbers before confirming. Nothing changes.
    """
    source_id = request.args.get("from", type=int)
    target_id = request.args.get("to", type=int)

    if not source_id or not target_id or source_id == target_id:
        return jsonify({"error": "same_tag"}), 400

    with config.pool.connection() as c:
        found = c.execute(
            "SELECT count(*) AS n FROM tags WHERE id IN (%s, %s)",
            (source_id, target_id),
        ).fetchone()

        if found["n"] != 2:
            return jsonify({"error": "tag_not_found"}), 404

        counts = c.execute("""
            SELECT
                -- clips with the source tag (these will move)
                count(*) FILTER (WHERE tag_id = %(source)s) AS source_clips,
                -- clips that already have the target tag now
                count(*) FILTER (WHERE tag_id = %(target)s) AS target_clips,
                -- clips with the target tag after the move: a clip with both tags
                -- is only counted once
                count(DISTINCT clip_id) AS target_clips_after
            FROM clips_tags
            WHERE tag_id IN (%(source)s, %(target)s)
        """, {"source": source_id, "target": target_id}).fetchone()

    return jsonify(counts), 200


@bp.route("/api/tag/migrate", methods=["POST"])
@login_required
def tag_migrate():
    """Moves clips (and links with Discord) from the source tag to the target one.

    Input: {"from": 4, "to": 7}
    Everything runs in one transaction: either everything moves or nothing.
    """
    data = request.get_json(silent=True) or {}
    source_id = data.get("from")
    target_id = data.get("to")

    # 1. Check the input
    if not isinstance(source_id, int) or not isinstance(target_id, int) or source_id == target_id:
        return jsonify({"error": "same_tag"}), 400

    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 2. Both tags have to exist
                source = c.execute("SELECT id FROM tags WHERE id = %s", (source_id,)).fetchone()
                target = c.execute("SELECT id, category FROM tags WHERE id = %s", (target_id,)).fetchone()

                if source is None or target is None:
                    return jsonify({"error": "tag_not_found"}), 404

                # 3. Add the target tag to the clips with the source tag. A clip that already
                #    has the target tag is skipped (ON CONFLICT), so nothing gets doubled.
                c.execute("""
                    INSERT INTO clips_tags (clip_id, tag_id)
                    SELECT clip_id, %s FROM clips_tags WHERE tag_id = %s
                    ON CONFLICT DO NOTHING
                """, (target_id, source_id))

                # 4. Remove the source tag from the clips. rowcount = how many clips had it.
                moved_clips = c.execute(
                    "DELETE FROM clips_tags WHERE tag_id = %s",
                    (source_id,),
                ).rowcount

                # 5. Move the links with Discord too, but only the ones
                #    that fit the target tag. The others stay on the source tag
                #    (and disappear when the tag is deleted).
                links = c.execute(
                    "SELECT id, kind FROM tag_links WHERE tag_id = %s",
                    (source_id,),
                ).fetchall()

                moved_links = 0
                for link in links:
                    settings = config.TAG_LINK_KINDS.get(link["kind"])

                    # Another category (e.g. a person and the target tag is a game): leave it.
                    if settings is None or settings["category"] != target["category"]:
                        continue

                    # The target tag already has a person: we don't add a second one.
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
        return jsonify({"error": "internal_error"}), 500