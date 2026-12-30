"""
Clip thumbnails.

Endpoints:
  POST   /api/clip/thumbnail        uploads a new thumbnail (replaces the old one)
  DELETE /api/clip/thumbnail?c=ID   deletes the thumbnail
  GET    /api/clip/thumbnail?c=ID   redirects to the thumbnail image

We return errors as a code, e.g. {"error": "unsupported_format"}.
The frontend translates the code to the user's language (frontend/js/lang/).
"""

import uuid
from uuid import UUID

from botocore.exceptions import BotoCoreError, ClientError
from flask import Blueprint, current_app, jsonify, redirect, request

import config
from auth_helpers import login_required

bp = Blueprint("thumbnails", __name__)

# Biggest allowed thumbnail: 1 MB. The frontend has the same limit,
# but that's just for the user's comfort. This check is the one that decides.
MAX_THUMBNAIL_BYTES = 1024 * 1024

# The whole request is a bit bigger than the file itself, because the form
# (multipart/form-data) also has public_id and separators in it. 64 KB extra is enough.
MAX_REQUEST_BYTES = MAX_THUMBNAIL_BYTES + 64 * 1024


def error(code, status):
    """Returns an error as {"error": "<code>"} with the given HTTP status."""
    return jsonify({"error": code}), status


def parse_public_id(value):
    """
    Checks that public_id is really a UUID.
    Returns it as text, or None when it's not a UUID.
    """
    try:
        return str(UUID(value))
    except (ValueError, TypeError, AttributeError):
        return None


def detect_image_format(file_bytes):
    """
    Recognizes the image format from the first bytes of the file.

    We can't rely on the extension or on the type the browser sent:
    an attacker could upload an HTML page with a .png extension. But every format
    starts with typical bytes (so called magic bytes), and those we check.

    Returns a pair (extension, content_type), or None when it's not
    an allowed image.
    """
    if file_bytes.startswith(b"\xff\xd8\xff"):
        return "jpg", "image/jpeg"
    if file_bytes.startswith(b"\x89PNG\r\n\x1a\n"):
        return "png", "image/png"
    if file_bytes.startswith(b"GIF87a") or file_bytes.startswith(b"GIF89a"):
        return "gif", "image/gif"
    if file_bytes[0:4] == b"RIFF" and file_bytes[8:12] == b"WEBP":
        return "webp", "image/webp"
    return None


@bp.route("/api/clip/thumbnail", methods=["POST"])
@login_required
def upload_thumbnail():
    """
    Uploads a new clip thumbnail.

    The browser sends a form (multipart/form-data) with two fields:
      public_id  clip ID
      file       image (jpg, png, webp or gif, max 1 MB)

    The backend checks the image, saves it to R2 under its own random
    name and replaces the old thumbnail with the new one in the database.
    """
    # 1. Reject a request that's too big right away, before we start reading it.
    #    content_length is the size of the request body sent by the browser.
    if request.content_length is None or request.content_length > MAX_REQUEST_BYTES:
        return error("thumbnail_too_large", 413)

    # 2. Clip ID from the form.
    public_id = parse_public_id(request.form.get("public_id"))
    if public_id is None:
        return error("invalid_public_id", 400)

    # 3. File from the form.
    uploaded_file = request.files.get("file")
    if uploaded_file is None:
        return error("missing_file", 400)

    # 4. Load the file into memory. We read at most 1 byte more than the limit:
    #    if that works, we know the file is too big.
    file_bytes = uploaded_file.read(MAX_THUMBNAIL_BYTES + 1)
    if len(file_bytes) == 0:
        return error("empty_file", 400)
    if len(file_bytes) > MAX_THUMBNAIL_BYTES:
        return error("thumbnail_too_large", 413)

    # 5. Is it really an image? (protection against XSS, see detect_image_format)
    image_format = detect_image_format(file_bytes)
    if image_format is None:
        return error("unsupported_format", 400)
    extension, content_type = image_format

    # 6. The backend makes up the file name in R2, never the browser.
    #    Otherwise you could overwrite or delete another clip's thumbnail.
    new_key = f"thumbnails/{uuid.uuid4()}.{extension}"

    with config.pool.connection() as db:
        # 7. Does the clip exist? And what thumbnail did it have until now?
        clip = db.execute(
            "SELECT id, thumbnail_key FROM clips WHERE public_id = %s",
            (public_id,),
        ).fetchone()
        if clip is None:
            return error("clip_not_found", 404)
        old_key = clip["thumbnail_key"]

        # 8. Upload the image to R2.
        try:
            config.s3_client.put_object(
                Bucket=config.S3_BUCKET,
                Key=new_key,
                Body=file_bytes,
                ContentType=content_type,
            )
        except (BotoCoreError, ClientError):
            current_app.logger.exception("Nepodařilo se nahrát thumbnail do R2.")
            return error("storage_upload_failed", 502)

        # 9. Save the new thumbnail to the clip.
        db.execute(
            "UPDATE clips SET thumbnail_key = %s WHERE id = %s",
            (new_key, clip["id"]),
        )

    # 10. Nobody needs the old image anymore, delete it from R2.
    #     If it fails, we just log it. The thumbnail is already saved.
    if old_key:
        try:
            config.s3_client.delete_object(Bucket=config.S3_BUCKET, Key=old_key)
        except (BotoCoreError, ClientError):
            current_app.logger.exception("Nepodařilo se smazat starý thumbnail.")

    return jsonify({"ok": True}), 200


@bp.route("/api/clip/thumbnail", methods=["DELETE"])
@login_required
def delete_thumbnail():
    """
    Deletes the clip's thumbnail from the database and from R2.
    The clip ID is in the URL: /api/clip/thumbnail?c=<public_id>
    """
    public_id = parse_public_id(request.args.get("c"))
    if public_id is None:
        return error("invalid_public_id", 400)

    with config.pool.connection() as db:
        clip = db.execute(
            "SELECT id, thumbnail_key FROM clips WHERE public_id = %s",
            (public_id,),
        ).fetchone()
        if clip is None:
            return error("clip_not_found", 404)

        thumbnail_key = clip["thumbnail_key"]
        if thumbnail_key is None:
            # The clip has no thumbnail, nothing to delete. Not an error.
            return jsonify({"ok": True}), 200

        db.execute(
            "UPDATE clips SET thumbnail_key = NULL WHERE id = %s",
            (clip["id"],),
        )

    try:
        config.s3_client.delete_object(Bucket=config.S3_BUCKET, Key=thumbnail_key)
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se smazat thumbnail z R2.")

    return jsonify({"ok": True}), 200


@bp.route("/api/clip/thumbnail", methods=["GET"])
@login_required
def get_thumbnail():
    """
    Redirects the browser to the thumbnail image in R2.
    The clip ID is in the URL: /api/clip/thumbnail?c=<public_id>

    When the clip has no thumbnail of its own, it redirects to the default image.
    """
    public_id = parse_public_id(request.args.get("c"))
    if public_id is None:
        return error("invalid_public_id", 400)

    with config.pool.connection() as db:
        clip = db.execute(
            "SELECT thumbnail_key FROM clips WHERE public_id = %s",
            (public_id,),
        ).fetchone()

    if clip is None:
        return error("clip_not_found", 404)

    if clip["thumbnail_key"] is None:
        return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)

    # The R2 bucket isn't public. We create a temporary link valid for 30 seconds.
    try:
        url = config.s3_client.generate_presigned_url(
            "get_object",
            Params={"Bucket": config.S3_BUCKET, "Key": clip["thumbnail_key"]},
            ExpiresIn=30,
        )
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se vygenerovat thumbnail URL.")
        return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)

    response = redirect(url, code=302)
    # The link expires in 30 s, the browser must not remember it.
    response.headers["Cache-Control"] = "no-store, max-age=0"
    return response