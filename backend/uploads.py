import hashlib
import os
import uuid
from datetime import datetime, timezone
from urllib.parse import quote, unquote

from botocore.exceptions import ClientError
from flask import Blueprint, jsonify, request

import config
from auth_helpers import login_required

bp = Blueprint("uploads", __name__)

@bp.route("/api/upload/start", methods=["POST"])
@login_required
def start_upload():
    data = request.json or {}
    filename = data.get("filename")
    duration = data.get("duration")

    if not filename:
        return jsonify({"error": "Chybí povinný parametr: filename"}), 400
    if not duration:
        return jsonify({"error": "Chybí povinný parametr: duration"}), 400

    ext = os.path.splitext(filename)[1].lower()
    # Povolujeme jen video formáty, které prohlížeče umějí přehrát.
    # Cizí soubory by stejně nefungovaly ve SPA, takže je odmítneme hned na začátku.
    if ext not in {".mp4", ".webm"}:
        return jsonify({
            "error": "Nepodporovaný formát souboru. Povolené: .mp4, .webm"
        }), 400

    key = f"clips/{uuid.uuid4()}{ext}"

    try:
        response = config.s3_client.create_multipart_upload(
            Bucket=config.S3_BUCKET,
            Key=key,
            # R2 pak soubor vždy vydá jako video, prohlížeč ho nespustí jako stránku.
            ContentType="video/webm" if ext == ".webm" else "video/mp4",
            Metadata={
                "original-filename": quote(str(filename), safe=""),
                "duration": str(duration),
            },
        )

        return jsonify({
            "uploadId": response["UploadId"],
            "key": response["Key"],
        }), 200

    except ClientError as e:
        return jsonify({
            "error": f"S3 chyba při inicializaci: {e.response['Error']['Message']}"
        }), 500


@bp.route("/api/upload/part-url", methods=["POST"])
@login_required
def get_part_url():
    data = request.json or {}
    upload_id = data.get("uploadId")
    key = data.get("key")
    part_number = data.get("partNumber")

    if not all([upload_id, key, part_number]):
        return jsonify({
            "error": "Chybí povinné parametry: uploadId, key nebo partNumber"
        }), 400

    try:
        part_number = int(part_number)
    except (TypeError, ValueError):
        return jsonify({"error": "partNumber musí být číslo"}), 400

    if not 1 <= part_number <= 10000:
        return jsonify({"error": "partNumber musí být mezi 1 a 10000"}), 400

    try:
        presigned_url = config.s3_client.generate_presigned_url(
            ClientMethod="upload_part",
            Params={
                "Bucket": config.S3_BUCKET,
                "Key": key,
                "UploadId": upload_id,
                "PartNumber": part_number,
            },
            ExpiresIn=900,
        )

        return jsonify({"url": presigned_url}), 200

    except ClientError:
        return jsonify({
            "error": "Nepodařilo se vygenerovat URL pro nahrání části."
        }), 500


@bp.route("/api/upload/complete", methods=["POST"])
@login_required
def complete_upload():
    """
    Krok 3: Frontend úspěšně nahrál všechny kousky a posílá seznam ETagů ke spojení.
    Přijímá: {'uploadId': '...', 'key': '...', 'parts': [{'PartNumber': 1, 'ETag': '...'}, ...]}
    Vrací: Potvrzení o spojení a finální URL adresu souboru.
    """
    client_token = request.cookies.get("relace")
    with config.pool.connection() as c:
        discord_uid = c.execute(
            "SELECT * FROM sessions WHERE token_hash = %s",
            (hashlib.sha256(client_token.encode("utf-8")).hexdigest(),),
        ).fetchone()["discord_uid"]

    data = request.json or {}
    upload_id = data.get("uploadId")
    key = data.get("key")
    parts = data.get("parts")

    if not all([upload_id, key, parts]):
        return jsonify({
            "error": "Chybí povinné parametry pro dokončení uploadu"
        }), 400

    try:
        # Validace a seřazení částí podle čísla (S3/R2 to striktně vyžaduje)
        sorted_parts = sorted(parts, key=lambda x: int(x["PartNumber"]))

        response = config.s3_client.complete_multipart_upload(
            Bucket=config.S3_BUCKET,
            Key=key,
            UploadId=upload_id,
            MultipartUpload={
                "Parts": sorted_parts,
            },
        )

        # Vytáhneme original-filename z custom metadat (S3 je vrací se všemi malými písmeny)
        s3_metadata = config.s3_client.head_object(Bucket=config.S3_BUCKET, Key=key)
        metadata_dict = s3_metadata.get("Metadata", {})
        filename = metadata_dict.get("original-filename")
        if filename:
            filename = unquote(filename)  # při startu se ukládá zakódované (S3 bere jen ASCII)
        duration_raw = metadata_dict.get("duration")
        if not duration_raw:
            return jsonify({"error": "Chybí metadata s délkou videa."}), 400

        try:
            duration = float(duration_raw)
            if duration <= 0:
                raise ValueError
        except (ValueError, TypeError):
            return jsonify({"error": "Neplatná délka videa v metadatech."}), 400

        # 3. Zápis do databáze a získání nového ID
        with config.pool.connection() as c:
            new_clip_public_id = c.execute(
                """
                INSERT INTO clips (
                    owner_discord_uid, title, description, storage_key, thumbnail_key,
                    duration, can_be_public, clipped_at, uploaded_via, start_time,
                    end_time, filename, status
                ) VALUES (
                    %(owner_discord_uid)s, %(title)s, %(description)s, %(storage_key)s, %(thumbnail_key)s,
                    %(duration)s, %(can_be_public)s, %(clipped_at)s, %(uploaded_via)s, %(start_time)s,
                    %(end_time)s, %(filename)s, %(status)s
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
                },
            ).fetchone()["public_id"]

        return jsonify({
            "message": "Soubor byl úspěšně spojen",
            "clip_id": new_clip_public_id,
        }), 200

    except ClientError as e:
        return jsonify({
            "error": f"Chyba při spojování souboru: {e.response['Error']['Message']}"
        }), 500
    except Exception as e:
        return jsonify({"error": f"Interní chyba serveru: {str(e)}"}), 500
