import hashlib
from uuid import UUID

from botocore.exceptions import BotoCoreError, ClientError
from flask import Blueprint, current_app, jsonify, request

import config
import moments
from auth_helpers import login_required

bp = Blueprint("clips", __name__)


@bp.route("/api/clip/stream", methods=["GET"])
@login_required
def stream_clip():
    try:
        public_clip_id = str(UUID(request.args.get("c", "")))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "invalid_public_id"}), 400

    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT id, storage_key, start_time, end_time, duration FROM clips WHERE public_id = %s",
            [public_clip_id],
        ).fetchone()

        if not clip:
            return jsonify({"error": "clip_not_found"}), 404

    try:
        url = config.s3_client.generate_presigned_url(
            "get_object",
            Params={
                "Bucket": config.S3_BUCKET,
                "Key": clip["storage_key"],
                # Overrides the saved Content-Type, so even old clips go out as video.
                "ResponseContentType": "video/webm" if clip["storage_key"].endswith(".webm") else "video/mp4",
                "ResponseContentDisposition": "inline",
            },
            ExpiresIn=300,
        )
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se vygenerovat stream URL.")
        return jsonify({"error": "storage_error"}), 500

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

    # The clip ID has to be a valid UUID
    try:
        public_id = str(UUID(data.get("public_id", "")))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "invalid_public_id"}), 400

    allowed_fields = ["title", "description", "can_be_public", "start_time", "end_time", "clipped_at"]

    updates = []
    values = []

    # Go through the allowed fields and build a dynamic SQL update
    for field in allowed_fields:
        if field in data:
            updates.append(f"{field} = %s")
            values.append(data[field])

    if not updates:
        return jsonify({"error": "no_changes"}), 400

    # The backend manages the status, we hardcode it to 'ready'
    updates.append("status = %s")
    values.append("ready")

    values.append(public_id)
    query = "UPDATE clips SET " + ", ".join(updates) + " WHERE public_id = %s"

    try:
        with config.pool.connection() as c:
            cursor = c.execute(query, values)
            if cursor.rowcount == 0:
                return jsonify({"error": "clip_not_found"}), 404
        return jsonify({"message": "Klip byl úspěšně aktualizován"}), 200
    except Exception:
        current_app.logger.exception("Nepodařilo se upravit klip.")
        return jsonify({"error": "internal_error"}), 500


@bp.route("/api/clip/info", methods=["GET"])
@login_required
def clip_info():
    # 1. Get and validate public_id from the URL
    try:
        public_id = UUID(request.args.get("c", ""))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "invalid_public_id"}), 400

    # 2. Load the clip info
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
                status,
                size_bytes
            FROM clips
            WHERE public_id = %s
        """, (public_id,)).fetchone()

        # 3. If the clip doesn't exist
        if clip is None:
            return jsonify({"error": "clip_not_found"}), 404

        # 4. Load the clip's tags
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

        # 4b. Multi-POV: the moment the clip is in (or None), and candidates.
        #     Has to run before clipped_at is converted to text (step 5).
        moment, moment_clip_ids = moments.moment_for_clip(c, clip["id"])
        clip["moment"] = moment
        clip["candidates"] = moments.candidates_for_clip(c, clip, moment_clip_ids)

    # 5. We don't send the internal clip ID in the response
    clip.pop("id", None)
    # Convert the date to iso format
    for field in ("uploaded_at", "clipped_at"):
        if clip.get(field):
            clip[field] = clip[field].isoformat()
        
    return jsonify(clip), 200


@bp.route("/api/clip/delete", methods=["DELETE"])
@login_required
def clip_delete():
    # 1. Get and validate public_id
    try:
        public_id = str(UUID(request.args.get("c", "")))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "invalid_public_id"}), 400

    # 2. Get the logged in user's discord_uid from the session cookie
    client_token = request.cookies.get("relace")
    session_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()
    with config.pool.connection() as c:
        session_row = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (session_hash,),
        ).fetchone()

    if session_row is None:
        return jsonify({"error": "unauthenticated"}), 401

    discord_uid = str(session_row["discord_uid"])

    # 3. Load the clip from the database
    with config.pool.connection() as c:
        clip = c.execute("""
            SELECT id, owner_discord_uid, storage_key, thumbnail_key
            FROM clips
            WHERE public_id = %s
        """, (public_id,)).fetchone()

    if clip is None:
        return jsonify({"error": "clip_not_found"}), 404

    # 4. Only the clip owner or the admin can delete the clip
    is_owner = str(clip["owner_discord_uid"]) == discord_uid
    is_admin = discord_uid == config.ADMIN_UID
    if not is_owner and not is_admin:
        return jsonify({"error": "not_owner"}), 403

    # 4b. A clip in a multi-POV can't be deleted, the FE has to remove it from the moment first.
    #     This check has to be BEFORE the files get deleted from R2.
    with config.pool.connection() as c:
        link = c.execute(
            "SELECT moment_id FROM moment_clips WHERE clip_id = %s",
            (clip["id"],),
        ).fetchone()
    if link is not None:
        return jsonify({"error": "clip_in_moment", "moment_id": link["moment_id"]}), 409

    # 5. Delete the video and thumbnail from Cloudflare R2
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

    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se smazat klip z R2.")
        return jsonify({
            "error": "storage_error",
        }), 502

    # 6. Delete the links and the record from the database
    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 6a. First delete the links in clips_tags
                c.execute(
                    "DELETE FROM clips_tags WHERE clip_id = %s",
                    (clip["id"],),
                )

                # 6b. Then the clip itself
                deleted = c.execute("""
                    DELETE FROM clips
                    WHERE public_id = %s
                      AND owner_discord_uid = %s
                    RETURNING public_id
                """, (public_id, clip["owner_discord_uid"])).fetchone()

    except Exception:
        current_app.logger.exception("Nepodařilo se smazat klip z databáze.")
        return jsonify({
            "error": "delete_incomplete",
        }), 500

    if deleted is None:
        return jsonify({
            "error": "clip_changed",
        }), 409

    return jsonify({
        "message": "Klip byl úspěšně smazán.",
        "public_id": public_id,
    }), 200
