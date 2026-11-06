import uuid

from botocore.exceptions import BotoCoreError, ClientError
from flask import Blueprint, current_app, jsonify, redirect, request

import config
from auth_helpers import login_required

bp = Blueprint("thumbnails", __name__)


@bp.route("/api/clip/thumbnail/url", methods=["POST"])
@login_required
def get_thumbnail_upload_url():
    """
    Generuje jen klic pod kterym se thumbnail ulozi.
    Frontend uz neuploaduje primo do R2, ale posle soubor zpatky na backend.
    """
    data = request.get_json(silent=True) or {}
    public_id = data.get("public_id")
    ext = (data.get("ext") or "jpg").lower()

    if not public_id:
        return jsonify({"error": "Chybí public_id."}), 400

    allowed = {"jpg", "jpeg", "png", "webp", "gif"}
    if ext not in allowed:
        return jsonify({
            "error": f"Nepovolený formát. Povolené: {', '.join(allowed)}."
        }), 400

    # Overime ze klip existuje
    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT id FROM clips WHERE public_id = %s",
            (public_id,),
        ).fetchone()
        if clip is None:
            return jsonify({"error": "Klip neexistuje."}), 404

    thumbnail_uuid = str(uuid.uuid4())
    key = f"thumbnails/{thumbnail_uuid}.{ext}"

    return jsonify({"key": key}), 200


@bp.route("/api/clip/thumbnail", methods=["POST"])
@login_required
def upload_and_confirm_thumbnail():
    """
    Prijme thumbnail jako multipart/form-data, nahraje ho na backend do R2
    a ulozi thumbnail_key do DB. Resi problemy s CORS/mixed-content
    pri primem uploadu z prohlizece.
    """
    public_id = request.form.get("public_id")
    key = request.form.get("key")

    if "file" not in request.files:
        return jsonify({"error": "Chybí soubor."}), 400

    file = request.files["file"]

    if not public_id or not key:
        return jsonify({"error": "Chybí public_id nebo key."}), 400

    if not key.startswith("thumbnails/"):
        return jsonify({"error": "Neplatný klíč."}), 400

    ext = key.split(".")[-1].lower() if "." in key else ""
    allowed = {"jpg", "jpeg", "png", "webp", "gif"}
    if ext not in allowed:
        return jsonify({
            "error": f"Nepovolený formát. Povolené: {', '.join(allowed)}."
        }), 400

    content_type = "image/jpeg" if ext in ("jpg", "jpeg") else f"image/{ext}"

    # Maximalni velikost 1 MB
    file.seek(0, 2)
    size = file.tell()
    file.seek(0)
    if size > 1024 * 1024:
        return jsonify({"error": "Thumbnail je větší než 1 MB."}), 400

    # Overime ze klip existuje a zjistime stary klic
    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT id, thumbnail_key FROM clips WHERE public_id = %s",
            (public_id,),
        ).fetchone()
        if clip is None:
            return jsonify({"error": "Klip neexistuje."}), 404

        # Nahrajeme soubor do R2 z backendu - preskocime CORS/mixed-content
        try:
            config.s3_client.put_object(
                Bucket=config.S3_BUCKET,
                Key=key,
                Body=file.stream,
                ContentType=content_type,
                ContentLength=size,
            )
        except (BotoCoreError, ClientError):
            current_app.logger.exception("Nepodařilo se nahrát thumbnail do R2.")
            return jsonify({"error": "Nahrání do úložiště selhalo."}), 502

        old_key = clip["thumbnail_key"]
        c.execute(
            "UPDATE clips SET thumbnail_key = %s WHERE id = %s",
            (key, clip["id"]),
        )

    # Smazani stareho thumbnailu z R2
    if old_key and old_key != key:
        try:
            config.s3_client.delete_object(Bucket=config.S3_BUCKET, Key=old_key)
        except (BotoCoreError, ClientError):
            current_app.logger.exception("Nepodařilo se smazat starý thumbnail.")

    return jsonify({"message": "Thumbnail uložen."}), 200


@bp.route("/api/clip/thumbnail", methods=["DELETE"])
@login_required
def delete_clip_thumbnail():
    """
    Smaže thumbnail klipu z DB a z R2.
    """
    public_id = request.args.get("c")
    if not public_id:
        return jsonify({"error": "Chybí public_id."}), 400

    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT id, thumbnail_key FROM clips WHERE public_id = %s",
            (public_id,),
        ).fetchone()
        if clip is None:
            return jsonify({"error": "Klip neexistuje."}), 404

        thumbnail_key = clip["thumbnail_key"]
        if not thumbnail_key:
            return jsonify({"message": "Thumbnail neexistuje."}), 200

        c.execute(
            "UPDATE clips SET thumbnail_key = NULL WHERE id = %s",
            (clip["id"],),
        )

    try:
        config.s3_client.delete_object(Bucket=config.S3_BUCKET, Key=thumbnail_key)
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se smazat thumbnail z R2.")

    return jsonify({"message": "Thumbnail smazán."}), 200


@bp.route("/api/clip/thumbnail", methods=["GET"])
@login_required
def get_clip_thumbnail():
    """
    Vrati redirect na presigned URL thumbnailu klipu.
    """
    public_id = request.args.get("c")
    if not public_id:
        return jsonify({"error": "Chybí public_id."}), 400

    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT thumbnail_key FROM clips WHERE public_id = %s",
            (public_id,),
        ).fetchone()

    if clip is None:
        return jsonify({"error": "Klip neexistuje."}), 404

    if clip["thumbnail_key"]:
        try:
            url = config.s3_client.generate_presigned_url(
                "get_object",
                Params={
                    "Bucket": config.S3_BUCKET,
                    "Key": clip["thumbnail_key"],
                },
                ExpiresIn=30,
            )
            response = redirect(url, code=302)
            response.headers["Cache-Control"] = "no-store, max-age=0"
            return response
        except (BotoCoreError, ClientError):
            current_app.logger.exception("Nepodařilo se vygenerovat thumbnail URL.")
            return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)
    else:
        return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)
