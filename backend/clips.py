import hashlib
from datetime import datetime
from uuid import UUID

from botocore.exceptions import BotoCoreError, ClientError
from flask import Blueprint, current_app, jsonify, request

import config
from auth_helpers import discord_avatar_url, login_required

bp = Blueprint("clips", __name__)


@bp.route("/api/clips/latest", methods=["GET"])
@login_required
def clips_get():
    # 1. Validace počtu
    try:
        count = max(1, min(32, int(request.args.get("count", 10))))
    except (ValueError, TypeError):
        return jsonify({"error": "Parametr 'count' musí být platné číslo."}), 400

    # 2. Zpracování časového kurzoru
    cursor_time = None
    created_before = request.args.get("created_before")
    if created_before:
        try:
            cursor_time = datetime.fromisoformat(created_before)
            if cursor_time.tzinfo is None:
                raise ValueError()
        except (ValueError, TypeError):
            return jsonify({
                "error": "Parametr 'created_before' musí být platný ISO čas včetně časové zóny."
            }), 400

    # 3. Načtení klipů, jejich tagů a informací o majiteli
    query = """
        SELECT
            c.id, c.public_id, c.owner_discord_uid, c.title, c.description,
            c.duration, c.start_time, c.end_time, c.clipped_at, c.uploaded_at, c.filename, c.status, c.can_be_public, c.thumbnail_key,
            u.username AS owner_username, u.global_name AS owner_global_name, u.avatar_hash AS owner_avatar_hash
        FROM clips c
        LEFT JOIN users u ON u.discord_uid = c.owner_discord_uid
        WHERE (%s::timestamptz IS NULL OR c.uploaded_at < %s)
        ORDER BY c.uploaded_at DESC
        LIMIT %s
    """

    with config.pool.connection() as c:
        clips = c.execute(query, (cursor_time, cursor_time, count)).fetchall()

        tags_by_clip = {}

        if clips:
            clip_ids = [clip["id"] for clip in clips]

            tag_rows = c.execute("""
                SELECT
                    ct.clip_id,
                    t.id,
                    t.label,
                    t.category,
                    t.text_color,
                    t.background_color
                FROM clips_tags ct
                JOIN tags t ON t.id = ct.tag_id
                WHERE ct.clip_id = ANY(%s)
                ORDER BY ct.clip_id, t.category, t.label
            """, (clip_ids,)).fetchall()

            for tag in tag_rows:
                clip_id = tag.pop("clip_id")
                tags_by_clip.setdefault(clip_id, []).append(tag)

    # 4. Úprava formátu pro JSON výstup
    for clip in clips:
        clip["public_id"] = str(clip["public_id"])

        for field in ("uploaded_at", "clipped_at"):
            if clip[field]:
                clip[field] = clip[field].isoformat()

        clip["tags"] = tags_by_clip.get(clip["id"], [])

        clip["owner"] = {
            "discord_uid": clip["owner_discord_uid"],
            "username": clip.get("owner_username"),
            "global_name": clip.get("owner_global_name"),
            "avatar_url": discord_avatar_url(
                clip["owner_discord_uid"],
                clip.get("owner_avatar_hash"),
            ),
        }

        if clip["thumbnail_key"]:
            try:
                clip["thumbnail_url"] = config.s3_client.generate_presigned_url(
                    "get_object",
                    Params={"Bucket": config.S3_BUCKET, "Key": clip["thumbnail_key"]},
                    ExpiresIn=3600,
                )
            except (BotoCoreError, ClientError):
                current_app.logger.exception("Nepodařilo se vygenerovat thumbnail URL.")
                clip["thumbnail_url"] = (
                    config.DEFAULT_THUMBNAIL_URL
                    if clip["can_be_public"]
                    else config.PRIVATE_PLACEHOLDER_URL
                )
        else:
            clip["thumbnail_url"] = config.DEFAULT_THUMBNAIL_URL

        clip.pop("id", None)
        clip.pop("thumbnail_key", None)
        clip.pop("owner_username", None)
        clip.pop("owner_global_name", None)
        clip.pop("owner_avatar_hash", None)

    return jsonify(clips), 200


@bp.route("/api/clip/stream", methods=["GET"])
@login_required
def stream_clip():
    public_clip_id = request.args.get("c")
    if not public_clip_id:
        return jsonify({"error": "Parametr 'c' je povinný"}), 400

    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT id,storage_key, start_time, end_time, duration FROM clips WHERE public_id = %s",
            [public_clip_id],
        ).fetchone()
        
        if not clip:
            return jsonify({"error": "Klip s timto public_id neexistuje"}), 404

    try:
        url = config.s3_client.generate_presigned_url(
            "get_object",
            Params={"Bucket": config.S3_BUCKET, "Key": clip["storage_key"]},
            ExpiresIn=300,
        )
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se vygenerovat stream URL.")
        return jsonify({"error": "Stream není dostupný."}), 500
    
    if request.args.get("play") == "1":
        try:
            with config.pool.connection() as c2:
                session_hash = hashlib.sha256(
                    request.cookies.get("relace").encode("utf-8")
                ).hexdigest()
                session_row = c2.execute(
                    "SELECT discord_uid FROM sessions WHERE token_hash = %s",
                    (session_hash,),
                ).fetchone()

                if session_row is not None:
                    c2.execute(
                        """
                        INSERT INTO clip_views (clip_id, discord_uid)
                        SELECT %s, %s
                        WHERE NOT EXISTS (
                            SELECT 1 FROM clip_views
                            WHERE clip_id = %s
                              AND discord_uid = %s
                              AND viewed_at > now() - interval '30 minutes'
                        )
                        """,
                        (
                            clip["id"],
                            session_row["discord_uid"],
                            clip["id"],
                            session_row["discord_uid"],
                        ),
                    )
        except Exception:
            current_app.logger.exception("Nepodařilo se zapsat zhlédnutí.")
            
    return jsonify({
        "stream_url": url,
        "start_time": clip["start_time"],
        "end_time": clip["end_time"],
        "duration": clip["duration"],
    }), 200


@bp.route("/api/clip/edit", methods=["POST"])
@login_required
def edit_clip():
    data = request.get_json(silent=True) or {}
    public_id = data.get("public_id")

    if not public_id:
        return jsonify({"error": "Parametr 'public_id' je povinný"}), 400

    allowed_fields = ["title", "description", "can_be_public", "start_time", "end_time", "clipped_at"]

    updates = []
    values = []

    # Projdeme povolená pole a připravíme dynamický SQL update
    for field in allowed_fields:
        if field in data:
            updates.append(f"{field} = %s")
            values.append(data[field])

    if not updates:
        return jsonify({"error": "Nebyla poskytnuta žádná data k úpravě"}), 400

    # Stav spravuje backend, nastavíme ho natvrdo na 'ready'
    updates.append("status = %s")
    values.append("ready")

    values.append(public_id)
    query = "UPDATE clips SET " + ", ".join(updates) + " WHERE public_id = %s"

    try:
        with config.pool.connection() as c:
            cursor = c.execute(query, values)
            if cursor.rowcount == 0:
                return jsonify({"error": "Klip s tímto public_id neexistuje"}), 404
        return jsonify({"message": "Klip byl úspěšně aktualizován"}), 200
    except Exception:
        return jsonify({"error": "Nepodařilo se aktualizovat klip"}), 500


@bp.route("/api/clip/info", methods=["GET"])
@login_required
def clip_info():
    # 1. Získání a validace public_id z URL
    try:
        public_id = UUID(request.args.get("c", ""))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "Neplatné nebo chybějící public_id."}), 400

    # 2. Načtení informací o klipu
    with config.pool.connection() as c:
        clip = c.execute("""
            SELECT
                id,
                public_id,
                owner_discord_uid,
                title,
                description,
                duration,
                can_be_public,
                clipped_at,
                uploaded_via,
                uploaded_at,
                start_time,
                end_time,
                filename,
                status
            FROM clips
            WHERE public_id = %s
        """, (public_id,)).fetchone()

        # 3. Pokud klip neexistuje
        if clip is None:
            return jsonify({"error": "Klip nebyl nalezen."}), 404

        # 4. Načtení tagů klipu
        clip["tags"] = c.execute("""
            SELECT
                t.id,
                t.label,
                t.category,
                t.text_color,
                t.background_color
            FROM clips_tags ct
            JOIN tags t ON t.id = ct.tag_id
            WHERE ct.clip_id = %s
            ORDER BY t.category, t.label
        """, (clip["id"],)).fetchall()

    # 5. Interní ID klipu do odpovědi neposíláme
    clip.pop("id", None)
    # Prevod datumu na iso format 
    for field in ("uploaded_at", "clipped_at"):
        if clip.get(field):
            clip[field] = clip[field].isoformat()
        
    return jsonify(clip), 200


@bp.route("/api/clip/delete", methods=["DELETE"])
@login_required
def clip_delete():
    # 1. Získání a validace public_id
    try:
        public_id = str(UUID(request.args.get("c", "")))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "Neplatné nebo chybějící public_id."}), 400

    # 2. Získání discord_uid přihlášeného uživatele z cookie relace
    client_token = request.cookies.get("relace")
    session_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()
    with config.pool.connection() as c:
        session_row = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (session_hash,),
        ).fetchone()

    if session_row is None:
        return jsonify({"error": "Session nebyla nalezena."}), 401

    discord_uid = str(session_row["discord_uid"])

    # 3. Načtení klipu z databáze
    with config.pool.connection() as c:
        clip = c.execute("""
            SELECT id, owner_discord_uid, storage_key, thumbnail_key
            FROM clips
            WHERE public_id = %s
        """, (public_id,)).fetchone()

    if clip is None:
        return jsonify({"error": "Klip nebyl nalezen."}), 404

    # 4. Kontrola, jestli klip patří přihlášenému uživateli
    if str(clip["owner_discord_uid"]) != discord_uid:
        return jsonify({"error": "Nemáš oprávnění tento klip smazat."}), 403

    # 5. Smazání videa a thumbnailu z Cloudflare R2
    try:
        config.s3_client.delete_object(
            Bucket=config.S3_BUCKET,
            Key=clip["storage_key"],
        )

        if clip["thumbnail_key"]:
            config.s3_client.delete_object(
                Bucket=config.S3_BUCKET,
                Key=clip["thumbnail_key"],
            )

    except ClientError:
        current_app.logger.exception("Nepodařilo se smazat klip z R2.")
        return jsonify({
            "error": "Nepodařilo se smazat soubory z úložiště.",
        }), 502

    # 6. Smazání vazeb a záznamu z databáze
    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 6a. Nejdřív smažeme vazby v clips_tags
                c.execute(
                    "DELETE FROM clips_tags WHERE clip_id = %s",
                    (clip["id"],),
                )

                # 6b. Potom samotný klip
                deleted = c.execute("""
                    DELETE FROM clips
                    WHERE public_id = %s
                      AND owner_discord_uid = %s
                    RETURNING public_id
                """, (public_id, discord_uid)).fetchone()

    except Exception:
        current_app.logger.exception("Nepodařilo se smazat klip z databáze.")
        return jsonify({
            "error": (
                "Soubory byly odstraněny z úložiště, "
                "ale databázový záznam se nepodařilo smazat."
            ),
        }), 500

    if deleted is None:
        return jsonify({
            "error": "Klip už neexistuje nebo změnil vlastníka.",
        }), 409

    return jsonify({
        "message": "Klip byl úspěšně smazán.",
        "public_id": public_id,
    }), 200
