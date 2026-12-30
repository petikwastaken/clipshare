import hashlib
import json
import secrets
from urllib.parse import quote
from uuid import UUID

from botocore.exceptions import BotoCoreError, ClientError
from flask import (
    Blueprint,
    current_app,
    jsonify,
    make_response,
    redirect,
    render_template,
    request,
)
from psycopg.errors import UniqueViolation

import config
from auth_helpers import login_required

bp = Blueprint("shares", __name__)

# A bigger video doesn't go into the Discord preview (its limit is 50 MB and 10 s).
EMBED_VIDEO_MAX_BYTES = 40 * 1024 * 1024


@bp.route("/api/clip/share", methods=["POST"])
@login_required
def clip_share():
    # 1. Validate public_id from the JSON body
    data = request.get_json(silent=True) or {}
    try:
        public_id = UUID(data.get("public_id", ""))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "invalid_public_id"}), 400

    token = None

    with config.pool.connection() as c:
        # 2. Check that the clip exists.
        clip = c.execute("""
            SELECT id
            FROM clips
            WHERE public_id = %s
            FOR UPDATE
        """, (public_id,)).fetchone()

        if clip is None:
            return jsonify({"error": "clip_not_found"}), 404

        # 3. Try to find an existing share link
        existing_token = c.execute("""
            SELECT token
            FROM share_links
            WHERE clip_id = %s
            ORDER BY created_at DESC, id DESC
            LIMIT 1
        """, (clip["id"],)).fetchone()

        if existing_token:
            token = existing_token["token"]
        else:
            # 4. Create a new token, retry on a collision
            for _ in range(10):
                candidate = secrets.token_urlsafe(7)

                try:
                    with c.transaction():
                        token = c.execute("""
                            INSERT INTO share_links (clip_id, token)
                            VALUES (%s, %s)
                            RETURNING token
                        """, (clip["id"], candidate)).fetchone()["token"]
                    break
                except UniqueViolation:
                    token = None

    if token is None:
        return jsonify({"error": "internal_error"}), 500

    return jsonify({
        "public_id": str(public_id),
        "token": token,
        "share_url": f"{config.PUBLIC_BASE_URL}/s/{token}",
    }), 200


@bp.route("/api/clip/share", methods=["DELETE"])
@login_required
def clip_share_delete():
    """Cancels all share links for the clip. Only the clip owner can do it."""
    try:
        public_id = str(UUID(request.args.get("c", "")))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "invalid_public_id"}), 400

    client_token = request.cookies.get("relace")
    session_hash = hashlib.sha256(client_token.encode("utf-8")).hexdigest()

    try:
        with config.pool.connection() as c:
            session_row = c.execute(
                "SELECT discord_uid FROM sessions WHERE token_hash = %s",
                (session_hash,),
            ).fetchone()

            if session_row is None:
                return jsonify({"error": "unauthenticated"}), 401

            discord_uid = str(session_row["discord_uid"])

            clip = c.execute(
                """
                SELECT id, owner_discord_uid
                FROM clips
                WHERE public_id = %s
                FOR UPDATE
                """,
                (public_id,),
            ).fetchone()

            if clip is None:
                return jsonify({"error": "clip_not_found"}), 404

            if str(clip["owner_discord_uid"]) != discord_uid:
                return jsonify({
                    "error": "not_owner"
                }), 403

            deleted = c.execute(
                """
                DELETE FROM share_links
                WHERE clip_id = %s
                RETURNING token
                """,
                (clip["id"],),
            ).fetchall()

    except Exception:
        current_app.logger.exception("Nepodařilo se zrušit share odkaz.")
        return jsonify({
            "error": "internal_error"
        }), 500

    if not deleted:
        return jsonify({
            "public_id": public_id,
            "revoked": False,
            "message": "Klip nemá aktivní share odkaz.",
        }), 200

    return jsonify({
        "public_id": public_id,
        "revoked": True,
        "revoked_count": len(deleted),
        "message": "Share odkaz byl zrušen.",
    }), 200


@bp.route("/s/<token>/info", methods=["GET"])
def share_info(token):
    # the token from the URL is not the clip's public_id.
    # It's a random share token from the share_links table.
    # It tells us which clip it belongs to and if it exists at all.
    with config.pool.connection() as c:
        clip = c.execute(
            """
            SELECT
                c.id AS clip_id,
                c.public_id,
                c.title,
                c.description,
                c.duration,
                c.clipped_at,
                c.start_time,
                c.end_time,
                c.can_be_public
            FROM share_links sl
            JOIN clips c ON c.id = sl.clip_id
            WHERE sl.token = %s
            """,
            (token,),
        ).fetchone()

        # We only send tags for a public clip.
        # With a private one the tag name could give away what's in it.
        if clip is not None and clip["can_be_public"]:
            tags = c.execute(
                """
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
                """,
                (clip["clip_id"],),
            ).fetchall()
        else:
            tags = []

    # When the token isn't in the database, we return 404.
    # We don't want to return empty JSON or a 500 error.
    if clip is None:
        response = jsonify({"error": "share_not_found"})
        response.status_code = 404
        response.headers["Cache-Control"] = "no-store"
        return response

    # can_be_public says if the clip is marked as public.
    # storage_key is NOT NULL in the DB, so a public clip can always be streamed.
    # That's why checking only can_be_public is enough.
    is_public = bool(clip["can_be_public"])

    # We build the addresses right here so you can see exactly what the route returns.
    share_url = f"{config.PUBLIC_BASE_URL}/s/{token}"
    stream_url = f"{config.PUBLIC_BASE_URL}/s/{token}/stream" if is_public else None
    thumbnail_url = f"{config.PUBLIC_BASE_URL}/s/{token}/thumbnail"

    # A public clip can show its normal title and description.
    # A private clip doesn't give away its length on purpose.
    # A logged in user then loads the full data through /api/clip/info anyway.
    if is_public:
        title = clip["title"] or "ClipShare klip"
        description = clip["description"]
        duration = clip["duration"]
        start_time = clip["start_time"]
        end_time = clip["end_time"]
        clipped_at = clip["clipped_at"].isoformat() if clip["clipped_at"] else None
    else:
        title = clip["title"] or "ClipShare klip"
        description = "Soukromý klip, přihlaš se pro přehrání."
        duration = None
        start_time = None
        end_time = None
        clipped_at = clip["clipped_at"].isoformat() if clip["clipped_at"] else None

    # We convert public_id to string because a UUID can't be turned into JSON directly.
    # We send it for a private clip too. The FE only uses it after login
    # for a normal playClip(public_id). Ownership isn't checked.
    public_id = str(clip["public_id"])
    response = jsonify({
        "token": token,
        "public_id": public_id,
        "is_public": is_public,
        "title": title,
        "description": description,
        "duration": duration,
        "start_time": start_time,
        "end_time": end_time,
        "clipped_at": clipped_at,
        "share_url": share_url,
        "stream_url": stream_url,
        "thumbnail_url": thumbnail_url,
        "tags": tags,
    })

    # The info can change with the state of the clip, so we don't want to cache it.
    response.headers["Cache-Control"] = "no-store"
    return response


# what happens when someone opens the share link
@bp.route("/s/<token>", methods=["GET"])
def share_page(token):
    # 1. Find the clip by the share token.
    # token is not public_id. It's a random token from the share_links table.
    with config.pool.connection() as c:
        clip = c.execute(
            """
            SELECT
                c.id AS clip_id,
                c.public_id,
                c.title,
                c.description,
                c.duration,
                c.clipped_at,
                c.can_be_public,
                c.size_bytes
            FROM share_links sl
            JOIN clips c ON c.id = sl.clip_id
            WHERE sl.token = %s
            """,
            (token,),
        ).fetchone()

    # 2. The token doesn't exist or the clip was deleted.
    # The backend doesn't render anything. It sends the user to the frontend 404.
    if clip is None:
        response = redirect(f"{config.SPA_REDIRECT_URL}/404.html", code=302)
        response.headers["Cache-Control"] = "no-store, max-age=0"
        response.headers["X-Robots-Tag"] = "noindex"
        return response

    # 3. storage_key is NOT NULL in the DB, so a public clip can always be streamed.
    # That's why checking can_be_public is enough.
    is_public = bool(clip["can_be_public"])

    # 4. We build the addresses right here so you can see what the SSR uses.
    share_url = f"{config.PUBLIC_BASE_URL}/s/{token}"
    placeholder_url = f"{config.SPA_REDIRECT_URL}/private-placeholder.jpg"

    # 5. Instant redirect to the SPA.
    # Discord doesn't run JavaScript, so it only sees the metadata in <head>.
    # The browser runs the JavaScript and jumps to the FE right away.
    redirect_url = f"{config.SPA_PAGE_URL}?s={quote(token)}"
    if request.args.get("no_redirect") == "1":
        redirect_url = None

    # 6. Texts for Discord and the preview.
    if is_public:
        page_title = clip["title"] or "ClipShare klip"
        page_description = clip["description"] or "Klip nasdílený přes ClipShare."
    else:
        page_title = clip["title"] or "Soukromý klip"
        page_description = "Tento klip je soukromý. Pro přehrání se přihlas na ClipShare."

    # 7. Nice looking date for the text in Discord.
    if clip["clipped_at"]:
        dt = clip["clipped_at"].astimezone(config.EMBED_TIMEZONE)
        clipped_at_text = (
            f"{dt.day}.{dt.month}.{dt.year % 100} "
            f"v {dt.hour:02d}:{dt.minute:02d}"
        )
    else:
        clipped_at_text = "neznámé datum"

    # 8. URL for the video and thumbnail.
    # For the embed we return backend endpoints. The S3 presigned URL is only generated in them.
    # Discord downloads the whole video for the preview and a big one breaks the whole preview.
    # So for a big clip we only send an image (GIF). NULL = we don't know the size.
    too_big = clip["size_bytes"] is not None and clip["size_bytes"] > EMBED_VIDEO_MAX_BYTES
    if is_public:
        stream_url = None if too_big else f"{config.PUBLIC_BASE_URL}/s/{token}/stream"
        thumbnail_url = f"{config.PUBLIC_BASE_URL}/s/{token}/thumbnail"
    else:
        stream_url = None
        thumbnail_url = placeholder_url

    # 9. Discord component embed.
    if is_public:
        content = (
            f"# **{page_title}**\n"
            f"{clip['description'] or ''}\n\n"
            f"`Klipnuto {clipped_at_text}`"
        )
        media_url = stream_url or thumbnail_url
        accent_color = config.EMBED_ACCENT_COLOR_PUBLIC
    else:
        content = (
            f"# **{page_title}**\n"
            "Tento klip je soukromý. Pro přehrání se přihlas na ClipShare.\n\n"
            f"`Klipnuto {clipped_at_text}`"
        )
        media_url = placeholder_url
        accent_color = config.EMBED_ACCENT_COLOR_PRIVATE

    component_payload = {
        "component": {
            "type": 17,
            "accent_color": accent_color,
            "components": [
                {
                    "type": 10,
                    "content": content,
                },
                {
                    "type": 12,
                    "items": [
                        {
                            "media": {
                                "url": media_url,
                            }
                        }
                    ],
                },
                {
                    "type": 1,
                    "components": [
                        {
                            "type": 2,
                            "style": 5,
                            "label": "Otevřít ClipShare",
                            "url": share_url,
                        }
                    ],
                },
            ],
        }
    }

    # The JSON goes into <script>. Replacing </ protects us from a clip title
    # that could contain </script> and break the HTML.
    component_embed_json = json.dumps(
        component_payload,
        ensure_ascii=False,
        separators=(",", ":"),
    ).replace("</", "<\\/")

    # 10. Return the HTML. The browser redirects from it to the SPA right away.
    response = make_response(
        render_template(
            "share.html",
            page_title=page_title,
            description=page_description,
            share_url=share_url,
            og_video_url=stream_url,
            thumbnail_url=thumbnail_url,
            component_embed_json=component_embed_json,
            redirect_url=redirect_url,
        )
    )
    response.headers["Cache-Control"] = "no-store, max-age=0"
    response.headers["X-Robots-Tag"] = "noindex"
    return response


@bp.route("/s/<token>/stream", methods=["GET"])
def share_stream(token):
    with config.pool.connection() as c:
        clip = c.execute(
            """
            SELECT c.storage_key, c.can_be_public
            FROM share_links sl
            JOIN clips c ON c.id = sl.clip_id
            WHERE sl.token = %s
            """,
            (token,),
        ).fetchone()

    if clip is None or not clip["can_be_public"]:
        return jsonify({"error": "share_not_found"}), 404

    try:
        url = config.s3_client.generate_presigned_url(
            "get_object",
            Params={
                "Bucket": config.S3_BUCKET,
                "Key": clip["storage_key"],
                "ResponseContentType": "video/mp4",
                "ResponseContentDisposition": "inline",
            },
            ExpiresIn=config.PRESIGN_TTL,
        )
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se vygenerovat stream URL.")
        return jsonify({"error": "storage_error"}), 500

    response = redirect(url, code=302)
    response.headers["Cache-Control"] = "no-store, max-age=0"
    return response


@bp.route("/s/<token>/thumbnail", methods=["GET"])
def share_thumbnail(token):
    with config.pool.connection() as c:
        clip = c.execute(
            """
            SELECT c.thumbnail_key, c.can_be_public
            FROM share_links sl
            JOIN clips c ON c.id = sl.clip_id
            WHERE sl.token = %s
            """,
            (token,),
        ).fetchone()

    if clip is None:
        return jsonify({"error": "share_not_found"}), 404

    if not clip["can_be_public"]:
        return redirect(config.PRIVATE_PLACEHOLDER_URL, code=302)

    if not clip["thumbnail_key"]:
        return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)

    try:
        url = config.s3_client.generate_presigned_url(
            "get_object",
            Params={
                "Bucket": config.S3_BUCKET,
                "Key": clip["thumbnail_key"],
            },
            ExpiresIn=config.PRESIGN_TTL,
        )
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se vygenerovat thumbnail URL.")
        return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)

    response = redirect(url, code=302)
    response.headers["Cache-Control"] = "no-store, max-age=0"
    return response
