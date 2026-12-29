"""
Nahrávání videí. Video jde z prohlížeče rovnou do R2, ne přes backend.

Postup:
  1. POST /api/upload/start     backend založí upload v R2, vrátí uploadId + key
  2. POST /api/upload/part-url  pro každou část vrátí dočasnou URL,
                                kam ji prohlížeč nahraje (PUT)
  3. POST /api/upload/complete  backend části v R2 spojí a vytvoří klip v DB

Chyby vracíme jako kód, např. {"error": "invalid_parts"}.
Frontend si kód přeloží do jazyka uživatele (frontend/js/lang/, klíče up.err.code.*).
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

# Povolené přípony a Content-Type, se kterým video uložíme do R2.
# Díky pevnému Content-Type prohlížeč soubor nikdy nespustí jako stránku (XSS).
ALLOWED_VIDEO_TYPES = {
    ".mp4": "video/mp4",
    ".webm": "video/webm",
}

# S3/R2 dovolí nejvýš 10 000 částí na jeden upload.
MAX_PARTS = 10000


def error(code, status):
    """Vrátí chybu ve tvaru {"error": "<kód>"} s daným HTTP statusem."""
    return jsonify({"error": code}), status


def parse_duration(value):
    """
    Délka videa v sekundách. Posílá ji frontend, který ji přečte z videa.
    Vrátí kladné číslo, nebo None když je hodnota neplatná.
    """
    try:
        duration = float(value)
    except (TypeError, ValueError):
        return None
    # isfinite odmítne "nan" a "inf", které float() jinak přijme.
    if not math.isfinite(duration) or duration <= 0:
        return None
    return duration


def parse_parts(parts):
    """
    Zkontroluje seznam nahraných částí od prohlížeče:
        [{"PartNumber": 1, "ETag": "\"abc\""}, ...]

    Vrátí nový seznam jen s PartNumber a ETag, seřazený podle PartNumber
    (R2 to vyžaduje), nebo None, když je seznam neplatný.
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

        # V Pythonu je True taky int (True == 1), proto bool vylučujeme zvlášť.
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


def delete_video(key):
    """Smaže video z R2. Když to nejde, jen to zaloguje."""
    try:
        config.s3_client.delete_object(Bucket=config.S3_BUCKET, Key=key)
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se smazat video %s z R2.", key)



@bp.route("/api/upload/start", methods=["POST"])
@login_required
def start_upload():
    """
    Krok 1: založí multipart upload v R2.

    Přijímá: {"filename": "clip.mp4", "duration": 11.017}
    Vrací:   {"uploadId": "...", "key": "clips/<uuid>.mp4"}
    """
    data = request.get_json(silent=True) or {}
    filename = data.get("filename")
    duration = parse_duration(data.get("duration"))

    if not isinstance(filename, str) or filename == "":
        return error("missing_filename", 400)
    # Kontrolujeme hned, ať uživatel nenahraje celé video a chybu nedostane až na konci.
    if duration is None:
        return error("invalid_duration", 400)

    # Jen formáty, které prohlížeče umějí přehrát.
    extension = os.path.splitext(filename)[1].lower()
    if extension not in ALLOWED_VIDEO_TYPES:
        return error("unsupported_video_format", 400)

    key = f"clips/{uuid.uuid4()}{extension}"

    try:
        response = config.s3_client.create_multipart_upload(
            Bucket=config.S3_BUCKET,
            Key=key,
            ContentType=ALLOWED_VIDEO_TYPES[extension],
            # Metadata si přečteme zpátky v complete_upload.
            # S3 bere v metadatech jen ASCII, proto je jméno souboru zakódované.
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
    Krok 2: vrátí dočasnou URL (platnou 15 minut) pro nahrání jedné části videa.

    Přijímá: {"uploadId": "...", "key": "clips/<uuid>.mp4", "partNumber": 1}
    Vrací:   {"url": "https://..."}
    """
    data = request.get_json(silent=True) or {}
    upload_id = data.get("uploadId")
    key = data.get("key")
    part_number = data.get("partNumber")

    if not upload_id or not key or part_number is None:
        return error("missing_params", 400)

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
    Krok 3: všechny části jsou v R2. Spojíme je a vytvoříme klip v DB.

    Přijímá: {"uploadId": "...", "key": "clips/<uuid>.mp4",
              "parts": [{"PartNumber": 1, "ETag": "..."}, ...]}
    Vrací:   {"clip_id": "<public_id nového klipu>"}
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

    parts = parse_parts(data.get("parts"))
    if parts is None:
        return error("invalid_parts", 400)

    # 1. Spojíme části v R2 do jednoho souboru.
    #    ClientError = R2 požadavek odmítl (neplatný uploadId, chybí část, špatný ETag).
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

    # Od teď je video v R2. Když dál něco selže, smažeme ho (delete_video),
    # jinak by v R2 zůstal soubor, o kterém DB neví a který nikdo nesmaže.

    # 2. Přečteme metadata, která jsme uložili ve start_upload.
    try:
        head = config.s3_client.head_object(Bucket=config.S3_BUCKET, Key=key)
    except (BotoCoreError, ClientError):
        current_app.logger.exception("Nepodařilo se přečíst metadata videa %s.", key)
        return error("storage_error", 502)

    metadata = head.get("Metadata", {})  # S3 vrací klíče malými písmeny
    duration = parse_duration(metadata.get("duration"))
    if duration is None:
        delete_video(key)
        return error("invalid_duration", 400)

    filename = metadata.get("original-filename")
    if filename:
        filename = unquote(filename)

    # 3. Vytvoříme klip v DB. Název a další údaje doplní /api/clip/edit.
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
                    "can_be_public": True,
                    "clipped_at": datetime.now(timezone.utc),
                    "uploaded_via": "N/A",
                    "start_time": 0.0,
                    "end_time": duration,
                    "filename": filename,
                    "status": "uploaded",
                    "size_bytes": head["ContentLength"],  # skutečná velikost podle úložiště
                },
            ).fetchone()
    except Exception:
        # Podrobnosti jen do logu. Uživateli by nic neřekly a prozradily by detaily serveru.
        current_app.logger.exception("Nepodařilo se uložit klip %s do DB.", key)
        delete_video(key)
        return error("internal_error", 500)

    return jsonify({"clip_id": new_clip["public_id"]}), 200