"""
Náhledy (thumbnaily) klipů.

Endpointy:
  POST   /api/clip/thumbnail        nahraje nový náhled (nahradí starý)
  DELETE /api/clip/thumbnail?c=ID   smaže náhled
  GET    /api/clip/thumbnail?c=ID   přesměruje na obrázek náhledu

Chyby vracíme jako kód, např. {"error": "unsupported_format"}.
Frontend si kód přeloží do jazyka uživatele (frontend/js/lang/).
"""

import uuid
from uuid import UUID

from botocore.exceptions import BotoCoreError, ClientError
from flask import Blueprint, current_app, jsonify, redirect, request

import config
from auth_helpers import login_required

bp = Blueprint("thumbnails", __name__)

# Největší povolený náhled: 1 MB. Frontend má stejný limit,
# ale to je jen pro pohodlí uživatele. Rozhoduje tahle kontrola.
MAX_THUMBNAIL_BYTES = 1024 * 1024

# Celý požadavek je o kousek větší než samotný soubor, protože formulář
# (multipart/form-data) obsahuje i public_id a oddělovače. 64 KB rezerva stačí.
MAX_REQUEST_BYTES = MAX_THUMBNAIL_BYTES + 64 * 1024


def error(code, status):
    """Vrátí chybu ve tvaru {"error": "<kód>"} s daným HTTP statusem."""
    return jsonify({"error": code}), status


def parse_public_id(value):
    """
    Zkontroluje, že public_id je opravdu UUID.
    Vrátí ho jako text, nebo None, když to UUID není.
    """
    try:
        return str(UUID(value))
    except (ValueError, TypeError, AttributeError):
        return None


def detect_image_format(file_bytes):
    """
    Pozná formát obrázku podle prvních bajtů souboru.

    Na příponu ani na typ, který poslal prohlížeč, se spolehnout nedá:
    útočník by mohl nahrát HTML stránku s příponou .png. Každý formát
    ale začíná typickými bajty (tzv. magic bytes), a ty zkontrolujeme.

    Vrátí dvojici (přípona, content_type), nebo None, když to není
    povolený obrázek.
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
    Nahraje nový náhled klipu.

    Prohlížeč posílá formulář (multipart/form-data) se dvěma poli:
      public_id  ID klipu
      file       obrázek (jpg, png, webp nebo gif, max. 1 MB)

    Backend obrázek zkontroluje, uloží ho do R2 pod vlastním náhodným
    jménem a v databázi nahradí starý náhled novým.
    """
    # 1. Příliš velký požadavek odmítneme hned, ještě než ho začneme číst.
    #    content_length je velikost těla požadavku, kterou poslal prohlížeč.
    if request.content_length is None or request.content_length > MAX_REQUEST_BYTES:
        return error("thumbnail_too_large", 413)

    # 2. ID klipu z formuláře.
    public_id = parse_public_id(request.form.get("public_id"))
    if public_id is None:
        return error("invalid_public_id", 400)

    # 3. Soubor z formuláře.
    uploaded_file = request.files.get("file")
    if uploaded_file is None:
        return error("missing_file", 400)

    # 4. Načteme soubor do paměti. Čteme nejvýš o 1 bajt víc než limit:
    #    když se to podaří, víme, že je soubor příliš velký.
    file_bytes = uploaded_file.read(MAX_THUMBNAIL_BYTES + 1)
    if len(file_bytes) == 0:
        return error("empty_file", 400)
    if len(file_bytes) > MAX_THUMBNAIL_BYTES:
        return error("thumbnail_too_large", 413)

    # 5. Je to opravdu obrázek? (ochrana proti XSS, viz detect_image_format)
    image_format = detect_image_format(file_bytes)
    if image_format is None:
        return error("unsupported_format", 400)
    extension, content_type = image_format

    # 6. Jméno souboru v R2 vymyslí backend, nikdy ne prohlížeč.
    #    Jinak by šlo přepsat nebo smazat náhled jiného klipu.
    new_key = f"thumbnails/{uuid.uuid4()}.{extension}"

    with config.pool.connection() as db:
        # 7. Existuje klip? A jaký náhled měl doteď?
        clip = db.execute(
            "SELECT id, thumbnail_key FROM clips WHERE public_id = %s",
            (public_id,),
        ).fetchone()
        if clip is None:
            return error("clip_not_found", 404)
        old_key = clip["thumbnail_key"]

        # 8. Nahrajeme obrázek do R2.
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

        # 9. Uložíme nový náhled ke klipu.
        db.execute(
            "UPDATE clips SET thumbnail_key = %s WHERE id = %s",
            (new_key, clip["id"]),
        )

    # 10. Starý obrázek už nikdo nepotřebuje, smažeme ho z R2.
    #     Když se to nepovede, jen to zalogujeme. Náhled je už uložený.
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
    Smaže náhled klipu z databáze i z R2.
    ID klipu je v URL: /api/clip/thumbnail?c=<public_id>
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
            # Klip náhled nemá, není co mazat. Není to chyba.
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
    Přesměruje prohlížeč na obrázek náhledu v R2.
    ID klipu je v URL: /api/clip/thumbnail?c=<public_id>

    Když klip vlastní náhled nemá, přesměruje na výchozí obrázek.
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

    # R2 bucket není veřejný. Vytvoříme dočasný odkaz platný 30 sekund.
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
    # Odkaz za 30 s vyprší, prohlížeč si ho nesmí pamatovat.
    response.headers["Cache-Control"] = "no-store, max-age=0"
    return response