"""
Video uploads. The video goes from the browser straight to R2, not through the backend.

Steps:
  1. POST /api/upload/start     the backend creates an upload in R2, returns uploadId + key
  2. POST /api/upload/part-url  returns a temporary URL for each part,
                                where the browser uploads it (PUT)
  3. POST /api/upload/complete  the backend joins the parts in R2 and creates the clip in the DB

We return errors as a code, e.g. {"error": "invalid_parts"}.
The frontend translates the code to the user's language (frontend/js/lang/, keys up.err.code.*).
"""

import hashlib
import math
import os
import uuid
from datetime import datetime, timezone
from urllib.parse import quote, unquote

from botocore.exceptions import BotoCoreError, ClientError
from flask import Blueprint, current_app, jsonify, request

import config
from auth_helpers import login_required

bp = Blueprint("uploads", __name__)

# Allowed extensions and the Content-Type we save the video to R2 with.
# Thanks to the fixed Content-Type the browser never runs the file as a page (XSS).
ALLOWED_VIDEO_TYPES = {
    ".mp4": "video/mp4",
    ".webm": "video/webm",
}

# S3/R2 allows at most 10 000 parts per upload.
MAX_PARTS = 10000


def error(code, status):
    """Returns an error as {"error": "<code>"} with the given HTTP status."""
    return jsonify({"error": code}), status


def parse_duration(value):
    """
    Video length in seconds. The frontend reads it from the video and sends it.
    Returns a positive number, or None when the value is invalid.
    """
    try:
        duration = float(value)
    except (TypeError, ValueError):
        return None
    # isfinite rejects "nan" and "inf", which float() would accept.
    if not math.isfinite(duration) or duration <= 0:
        return None
    return duration


def parse_parts(parts):
    """
    Checks the list of uploaded parts from the browser:
        [{"PartNumber": 1, "ETag": "\"abc\""}, ...]

    Returns a new list with only PartNumber and ETag, sorted by PartNumber
    (R2 needs that), or None when the list is invalid.
    """
    if not isinstance(parts, list) or not 1 <= len(parts) <= MAX_PARTS:
        return None

    clean_parts = []
    seen_numbers = set()
    for part in parts:
        if not isinstance(part, dict):
            return None

        number = part.get("PartNumber")
        etag = part.get("ETag")

        # In Python True is an int too (True == 1), so we rule out bool separately.
        if not isinstance(number, int) or isinstance(number, bool):
            return None
        if not 1 <= number <= MAX_PARTS or number in seen_numbers:
            return None
        if not isinstance(etag, str) or etag == "":
            return None

        seen_numbers.add(number)
        clean_parts.append({"PartNumber": number, "ETag": etag})

    clean_parts.sort(key=lambda part: part["PartNumber"])
    return clean_parts


def is_video_key(key):
    """
    Checks that the key is a video from start_upload (clips/...).
    Otherwise someone could send the path to another file, e.g. a thumbnail.
    """
    return isinstance(key, str) and key.startswith("clips/")


def delete_video(key):
    """Deletes the video from R2. If it fails, it just logs it."""
    try:
        config.s3_client.delete_object(Bucket=config.S3_BUCKET, Key=key)
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se smazat video %s z R2.", key)



@bp.route("/api/upload/start", methods=["POST"])
@login_required
def start_upload():
    """
    Step 1: creates a multipart upload in R2.

    Takes:   {"filename": "clip.mp4", "duration": 11.017}
    Returns: {"uploadId": "...", "key": "clips/<uuid>.mp4"}
    """
    data = request.get_json(silent=True) or {}
    filename = data.get("filename")
    duration = parse_duration(data.get("duration"))

    if not isinstance(filename, str) or filename == "":
        return error("missing_filename", 400)
    # We check right away, so the user doesn't upload the whole video and only get the error at the end.
    if duration is None:
        return error("invalid_duration", 400)

    # Only formats that browsers can play.
    extension = os.path.splitext(filename)[1].lower()
    if extension not in ALLOWED_VIDEO_TYPES:
        return error("unsupported_video_format", 400)

    key = f"clips/{uuid.uuid4()}{extension}"

    try:
        response = config.s3_client.create_multipart_upload(
            Bucket=config.S3_BUCKET,
            Key=key,
            ContentType=ALLOWED_VIDEO_TYPES[extension],
            # We read the metadata back in complete_upload.
            # S3 only takes ASCII in metadata, that's why the file name is encoded.
            Metadata={
                "original-filename": quote(filename, safe=""),
                "duration": str(duration),
            },
        )
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se založit upload v R2.")
        return error("storage_error", 502)

    return jsonify({"uploadId": response["UploadId"], "key": key}), 200


@bp.route("/api/upload/part-url", methods=["POST"])
@login_required
def get_part_url():
    """
    Step 2: returns a temporary URL (valid for 15 minutes) for uploading one part of the video.

    Takes:   {"uploadId": "...", "key": "clips/<uuid>.mp4", "partNumber": 1}
    Returns: {"url": "https://..."}
    """
    data = request.get_json(silent=True) or {}
    upload_id = data.get("uploadId")
    key = data.get("key")
    part_number = data.get("partNumber")

    if not upload_id or not key or part_number is None:
        return error("missing_params", 400)
    if not is_video_key(key):
        return error("invalid_key", 400)

    try:
        part_number = int(part_number)
    except (TypeError, ValueError):
        return error("invalid_part_number", 400)
    if not 1 <= part_number <= MAX_PARTS:
        return error("invalid_part_number", 400)

    try:
        url = config.s3_client.generate_presigned_url(
            ClientMethod="upload_part",
            Params={
                "Bucket": config.S3_BUCKET,
                "Key": key,
                "UploadId": upload_id,
                "PartNumber": part_number,
            },
            ExpiresIn=900,
        )
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se vygenerovat URL pro část videa.")
        return error("storage_error", 502)

    return jsonify({"url": url}), 200


@bp.route("/api/upload/complete", methods=["POST"])
@login_required
def complete_upload():
    """
    Step 3: all parts are in R2. We join them and create the clip in the DB.

    Takes:   {"uploadId": "...", "key": "clips/<uuid>.mp4",
              "parts": [{"PartNumber": 1, "ETag": "..."}, ...]}
    Returns: {"clip_id": "<public_id of the new clip>"}
    """
    client_token = request.cookies.get("relace")
    with config.pool.connection() as c:
        discord_uid = c.execute(
            "SELECT * FROM sessions WHERE token_hash = %s",
            (hashlib.sha256(client_token.encode("utf-8")).hexdigest(),),
        ).fetchone()["discord_uid"]

    data = request.get_json(silent=True) or {}
    upload_id = data.get("uploadId")
    key = data.get("key")

    if not upload_id or not key or data.get("parts") is None:
        return error("missing_params", 400)
    if not is_video_key(key):
        return error("invalid_key", 400)

    parts = parse_parts(data.get("parts"))
    if parts is None:
        return error("invalid_parts", 400)

    # 1. Join the parts in R2 into one file.
    #    ClientError = R2 rejected the request (invalid uploadId, missing part, wrong ETag).
    try:
        config.s3_client.complete_multipart_upload(
            Bucket=config.S3_BUCKET,
            Key=key,
            UploadId=upload_id,
            MultipartUpload={"Parts": parts},
        )
    except ClientError:
        current_app.logger.warning("R2 odmítl spojit upload %s.", key, exc_info=True)
        return error("upload_failed", 502)
    except BotoCoreError:
        current_app.logger.exception("Spojení s R2 selhalo.")
        return error("storage_error", 502)

    # From now on the video is in R2. If something fails after this, we delete it (delete_video),
    # otherwise R2 would keep a file the DB doesn't know about and nobody would ever delete.

    # 2. Read the metadata we saved in start_upload.
    try:
        head = config.s3_client.head_object(Bucket=config.S3_BUCKET, Key=key)
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se přečíst metadata videa %s.", key)
        delete_video(key)
        return error("storage_error", 502)

    metadata = head.get("Metadata", {})  # S3 returns keys in lowercase
    duration = parse_duration(metadata.get("duration"))
    if duration is None:
        delete_video(key)
        return error("invalid_duration", 400)

    filename = metadata.get("original-filename")
    if filename:
        filename = unquote(filename)

    # 3. Create the clip in the DB. The title and other data are filled in by /api/clip/edit.
    try:
        with config.pool.connection() as c:
            new_clip = c.execute(
                """
                INSERT INTO clips (
                    owner_discord_uid, title, description, storage_key, thumbnail_key,
                    duration, can_be_public, clipped_at, uploaded_via, start_time,
                    end_time, filename, status, size_bytes
                ) VALUES (
                    %(owner_discord_uid)s, %(title)s, %(description)s, %(storage_key)s, %(thumbnail_key)s,
                    %(duration)s, %(can_be_public)s, %(clipped_at)s, %(uploaded_via)s, %(start_time)s,
                    %(end_time)s, %(filename)s, %(status)s, %(size_bytes)s
                )
                RETURNING public_id;
                """,
                {
                    "owner_discord_uid": discord_uid,
                    "title": "N/A",
                    "description": None,
                    "storage_key": key,
                    "thumbnail_key": None,
                    "duration": duration,
                    # Private until /api/clip/edit sends what the user picked.
                    "can_be_public": False,
                    "clipped_at": datetime.now(timezone.utc),
                    "uploaded_via": "N/A",
                    "start_time": 0.0,
                    "end_time": duration,
                    "filename": filename,
                    "status": "uploaded",
                    "size_bytes": head["ContentLength"],  # real size according to the storage
                },
            ).fetchone()
    except Exception:
        # Details only go to the log. They wouldn't tell the user anything and would give away server details.
        current_app.logger.exception("Nepodařilo se uložit klip %s do DB.", key)
        delete_video(key)
        return error("internal_error", 500)

    return jsonify({"clip_id": new_clip["public_id"]}), 200