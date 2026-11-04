import json
import os
from urllib.parse import quote
from datetime import datetime, timedelta, timezone
from functools import wraps
import hashlib
import atexit
import uuid
from uuid import UUID

import requests
from flask import Flask, redirect, request, jsonify, render_template, make_response
from flask_cors import CORS
from botocore.exceptions import BotoCoreError, ClientError
from psycopg.errors import UniqueViolation
import secrets

import config

atexit.register(config.pool.close)

app = Flask(__name__)
app.config.update(
    SESSION_COOKIE_SAMESITE="Lax",  # Dovolí předat cookie po přesměrování z Discordu
    SESSION_COOKIE_HTTPONLY=True,
)

CORS(app, origins=config.ALLOWED_CORS_ORIGINS, supports_credentials=True)

# ZMĚNA: Pomocná funkce pro sestavení URL avataru z Discord CDN.
# Vlastní avatar: https://cdn.discordapp.com/avatars/{uid}/{hash}.png
# Default avatar: index se vypočítá z posledních bitů user_id, aby se shodoval s Discord výchozími barvami.
def discord_avatar_url(discord_uid, avatar_hash):
    if avatar_hash:
        return f"https://cdn.discordapp.com/avatars/{discord_uid}/{avatar_hash}.png?size=256"
    index = (int(discord_uid) >> 22) % 6
    return f"https://cdn.discordapp.com/embed/avatars/{index}.png"

def login_required(f):
    @wraps(f)
    def decorated_function(*args, **kwargs):
        client_token = request.cookies.get("relace")
        termination = False
        session_hash = None
        new_expires = datetime.now(timezone.utc) + timedelta(hours=config.SESSION_DELKA_HODIN)
        if client_token:
            session_hash = hashlib.sha256(client_token.encode('utf-8')).hexdigest()
            with config.pool.connection() as c:
                user = c.execute("SELECT * FROM sessions WHERE token_hash = %s", (session_hash,)).fetchone()
            if user:
                if datetime.fromisoformat(str(user["expires_at"])) < datetime.now(timezone.utc):
                    termination = True
                else:
                    with config.pool.connection() as c:
                        c.execute(
                            "UPDATE sessions SET last_used_at = %s, expires_at = %s WHERE token_hash = %s",
                            (datetime.now(timezone.utc), new_expires, session_hash)
                        )

            else:

                termination = True
        else:

            termination = True       

        if termination:
            if session_hash is not None:
                with config.pool.connection() as c:
                    c.execute("DELETE FROM sessions WHERE token_hash = %s", (session_hash,))
            response = jsonify({"authenticated": False})
            response.delete_cookie(
                key="relace",
                path="/",
                samesite="Lax",
                httponly=True,
                secure=False
            )
            return response, 401
            
            
        return f(*args, **kwargs)
    return decorated_function
# ==============================================================================
# 2. REST API ENDPOINTY PRO FRONTEND
# ==============================================================================
@app.route("/api/me", methods=["GET"])
@login_required
def get_me():
    """
    Ověření stavu přihlášení uživatele.
    Frontend tento endpoint volá hned po načtení stránky.
    """

    client_token = request.cookies.get("relace")
    token_hash = hashlib.sha256(client_token.encode('utf-8')).hexdigest()
    with config.pool.connection() as c:
        session = c.execute("SELECT * FROM sessions WHERE token_hash = %s", (token_hash,)).fetchone()
        user = c.execute("SELECT * FROM users WHERE discord_uid = %s", (session["discord_uid"],)).fetchone()
        
    # ZMĚNA: Vracíme i global_name a avatar_url (sestavený z avatar_hash).
    user_data = {
        "id": session["discord_uid"],
        "username": user["username"],
        "global_name": user.get("global_name"),
        "avatar_url": discord_avatar_url(session["discord_uid"], user.get("avatar_hash")),
    }
    
    return jsonify({
        "authenticated": True,
        "user": user_data
    }), 200

# ZMĚNA: Nový endpoint pro překlad discord UID na jméno a avatar uživatele.
@app.route("/api/user/<discord_uid>", methods=["GET"])
@login_required
def get_user_by_uid(discord_uid):
    with config.pool.connection() as c:
        user = c.execute(
            """
            SELECT discord_uid, username, global_name, avatar_hash
            FROM users
            WHERE discord_uid = %s
            """,
            (discord_uid,)
        ).fetchone()

    if user is None:
        return jsonify({"error": "Uživatel neexistuje."}), 404

    return jsonify({
        "id": user["discord_uid"],
        "username": user["username"],
        "global_name": user.get("global_name"),
        "avatar_url": discord_avatar_url(user["discord_uid"], user.get("avatar_hash")),
    }), 200

@app.route("/logout", methods=["POST"])
@login_required
def logout():
    """Smaže uživatelskou relaci (odhlásí uživatele)."""
    session = request.cookies.get("relace")
    with config.pool.connection() as c:
        session_hash = hashlib.sha256(session.encode('utf-8')).hexdigest()
        c.execute("DELETE FROM sessions WHERE token_hash = %s", (session_hash,))
       
    # Přímo na ní smažeme cookie a rovnou vrátíme (status 200 je automaticky)
    response = jsonify({"success": True})
    response.delete_cookie(
    key="relace",
    path="/",
    samesite="Lax",
    httponly=True,
    secure=False
    )
    return response

# ==============================================================================
# 3. DISCORD OAUTH2 FLOW (PŘESMĚROVÁNÍ)
# ==============================================================================

@app.route("/login", methods=["GET"])
def login():
    """
    KROK 1: Přesměrování na Discord.
    Uživatel klikne na FE na 'Přihlásit' -> zavolá se tento endpoint
    -> backend sestaví URL a přesměruje uživatele na přihlašovací stránku Discordu.
    """
    print(config.REDIRECT_URI)
    params = {
        "client_id": config.CLIENT_ID,
        "redirect_uri": config.REDIRECT_URI,
        "response_type": "code",
        "scope": "identify", # Žádáme pouze o základní identitu uživatele
    }

    # Sestavení finální URL s parametrama (https://discord.com/oauth2/authorize?client_id=...)
    prepared_request = requests.Request("GET", config.DISCORD_AUTHORIZE_URL, params=params).prepare()
    
    return redirect(prepared_request.url)

# ZMĚNA: /callback nově přijímá GET (web redirect) i POST (Discord Activity, JSON body).
@app.route("/callback", methods=["GET", "POST"])
def callback():
    # ZMĚNA: GET bere code z query, POST z JSON těla.
    if request.method == "POST":
        data = request.get_json(silent=True) or {}
        code = data.get("code")
    else:
        code = request.args.get("code")

    # ZMĚNA: GET při chybě přesměruje na FE, POST vrací JSON chybu.
    def callback_error(error_code, status_code):
        if request.method == "POST":
            return jsonify({"error": error_code}), status_code
        return redirect(f"{config.SPA_PAGE_URL}?error={error_code}", code=302)

    if not code:
        return callback_error("missing_code", 400)

    # --- A) Výměna 'code' za 'access_token' ---
    payload_token = {
        "client_id": config.CLIENT_ID,
        "client_secret": config.CLIENT_SECRET,
        "grant_type": "authorization_code",
        "code": code,
    }
    # ZMĚNA: Webový OAuth posílá redirect_uri, Activity token exchange ho neposílá.
    if request.method == "GET":
        payload_token["redirect_uri"] = config.REDIRECT_URI

    token_response = requests.post(config.DISCORD_TOKEN_URL, data=payload_token)
    if token_response.status_code != 200:
        return callback_error("token_exchange", 502)

    access_token = token_response.json().get("access_token")

    # --- B) Získání profilu uživatele z Discord API ---
    headers = {"Authorization": f"Bearer {access_token}"}
    user_response = requests.get(config.DISCORD_USER_URL, headers=headers)

    if user_response.status_code != 200:
        return callback_error("profile", 502)

    discord_user = user_response.json()
    
    with config.pool.connection() as c:
        if not c.execute("SELECT discord_uid FROM users WHERE discord_uid=%s", (discord_user["id"],)).fetchone():
            return callback_error("not_allowed", 403)
    # ZMĚNA: Uložení/aktualizace uživatelského profilu a avatar_hash v DB.
    avatar_hash = discord_user.get("avatar")

    with config.pool.connection() as c:
        c.execute(
            """
            INSERT INTO users (discord_uid, username, global_name, avatar_hash)
            VALUES (%s, %s, %s, %s)
            ON CONFLICT (discord_uid) DO UPDATE SET
                username = EXCLUDED.username,
                global_name = EXCLUDED.global_name,
                avatar_hash = EXCLUDED.avatar_hash
            """,
            (
                discord_user["id"],
                discord_user.get("username"),
                discord_user.get("global_name"),
                avatar_hash,
            )
        )
    # --- C) Vygenerování tokenu a uložení na BE ---
    new_token = secrets.token_urlsafe(32)
    new_token_hashed = hashlib.sha256(new_token.encode('utf-8')).hexdigest()
    # Vypočítá aktuální čas + 24 hodin (v UTC zóně)
    vypocitany_exp_cas = datetime.now(timezone.utc) + timedelta(hours=config.SESSION_DELKA_HODIN)
    with config.pool.connection() as c:
        c.execute(
        "INSERT INTO sessions (discord_uid, token_hash, created_at, expires_at, last_used_at, ip_address, user_agent) VALUES (%s, %s, %s, %s, %s, %s, %s)",
        (discord_user["id"], new_token_hashed, datetime.now(timezone.utc),vypocitany_exp_cas, datetime.now(timezone.utc), request.remote_addr,request.headers.get('User-Agent'))
    )
    # --- D) Vytvoření Response objektu a nastavení čisté cookie ---
    # ZMĚNA: GET přesměruje na FE, POST vrací JSON s přihlášeným uživatelem.
    if request.method == "POST":
        response = jsonify({
            "authenticated": True,
            "user": {
                "id": discord_user["id"],
                "username": discord_user.get("username"),
                "global_name": discord_user.get("global_name"),
                "avatar_url": discord_avatar_url(discord_user["id"], avatar_hash),
            },
        })
    else:
        response = redirect(config.SPA_PAGE_URL)

    response.set_cookie(
        key="relace",
        value=new_token,
        httponly=True,   # Ochrana před XSS
        samesite="Lax",  # Projde po redirectu z Discordu
        secure=False,    # V produkci s HTTPS změň na True
        max_age=config.SESSION_DELKA_HODIN * 60 * 60 # zapis ve vterinach
    )

    return response

@app.route("/api/clips/latest", methods=["GET"])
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
            return jsonify({"error": "Parametr 'created_before' musí být platný ISO čas včetně časové zóny."}), 400

    # 3. Načtení klipů, jejich tagů a informací o majiteli
    # ZMĚNA: JOIN na users, aby se vracelo jméno/avatar majitele klipu.
    query = """
        SELECT
            c.id, c.public_id, c.owner_discord_uid, c.title, c.description,
            c.duration, c.clipped_at, c.uploaded_at, c.filename, c.status, c.can_be_public, c.thumbnail_key,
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

        # ZMĚNA: Přidáme objekt s informacemi o majiteli klipu (avatar URL se sestaví z avatar_hash).
        clip["owner"] = {
            "discord_uid": clip["owner_discord_uid"],
            "username": clip.get("owner_username"),
            "global_name": clip.get("owner_global_name"),
            "avatar_url": discord_avatar_url(clip["owner_discord_uid"], clip.get("owner_avatar_hash")),
        }

        if clip["thumbnail_key"]:
            try:
                clip["thumbnail_url"] = config.s3_client.generate_presigned_url(
                    "get_object",
                    Params={"Bucket": config.S3_BUCKET, "Key": clip["thumbnail_key"]},
                    ExpiresIn=3600,
                )
            except (BotoCoreError, ClientError):
                app.logger.exception("Nepodařilo se vygenerovat thumbnail URL.")
                clip["thumbnail_url"] = config.DEFAULT_THUMBNAIL_URL if clip["can_be_public"] else config.PRIVATE_PLACEHOLDER_URL
        else:
            clip["thumbnail_url"] = config.DEFAULT_THUMBNAIL_URL

        clip.pop("id", None)
        clip.pop("thumbnail_key", None)
        clip.pop("owner_username", None)
        clip.pop("owner_global_name", None)
        clip.pop("owner_avatar_hash", None)

    return jsonify(clips), 200

# ---------------------------------------------------------------------------
# FÁZE A: Inicializace Multipart Uploadu
# ---------------------------------------------------------------------------
@app.route('/api/upload/start', methods=['POST'])
@login_required
def start_upload():
    data = request.json or {}
    filename = data.get('filename')
    duration = data.get('duration')

    if not filename:
        return jsonify({"error": "Chybí povinný parametr: filename"}), 400
    if not duration:
        return jsonify({"error": "Chybí povinný parametr: duration"}), 400

    ext = os.path.splitext(filename)[1].lower()
    # Povolujeme jen video formáty, které prohlížeče umějí přehrát.
    # Cizí soubory by stejně nefungovaly ve SPA, takže je odmítneme hned na začátku.
    if ext not in {'.mp4', '.webm'}:
        return jsonify({"error": "Nepodporovaný formát souboru. Povolené: .mp4, .webm"}), 400

    key = f"clips/{uuid.uuid4()}{ext}"

    try:
        response = config.s3_client.create_multipart_upload(
            Bucket=config.S3_BUCKET,
            Key=key,
            Metadata={
                'original-filename': str(filename),
                'duration': str(duration)
            }
        )

        return jsonify({
            "uploadId": response['UploadId'],
            "key": response['Key']
        }), 200

    except ClientError as e:
        return jsonify({
            "error": f"S3 chyba při inicializaci: {e.response['Error']['Message']}"
        }), 500

@app.route('/api/upload/part-url', methods=['POST'])
@login_required
def get_part_url():
    data = request.json or {}
    upload_id = data.get('uploadId')
    key = data.get('key')
    part_number = data.get('partNumber')

    if not all([upload_id, key, part_number]):
        return jsonify({"error": "Chybí povinné parametry: uploadId, key nebo partNumber"}), 400

    try:
        part_number = int(part_number)
    except (TypeError, ValueError):
        return jsonify({"error": "partNumber musí být číslo"}), 400

    if not 1 <= part_number <= 10000:
        return jsonify({"error": "partNumber musí být mezi 1 a 10000"}), 400

    try:
        presigned_url = config.s3_client.generate_presigned_url(
            ClientMethod='upload_part',
            Params={
                'Bucket': config.S3_BUCKET,
                'Key': key,
                'UploadId': upload_id,
                'PartNumber': part_number
            },
            ExpiresIn=900
        )

        return jsonify({"url": presigned_url}), 200

    except ClientError:
        return jsonify({"error": "Nepodařilo se vygenerovat URL pro nahrání části."}), 500


@app.route('/api/upload/complete', methods=['POST'])
@login_required
def complete_upload():
    """
    Krok 3: Frontend úspěšně nahrál všechny kousky a posílá seznam ETagů ke spojení.
    Přijímá: {'uploadId': '...', 'key': '...', 'parts': [{'PartNumber': 1, 'ETag': '...'}, ...]}
    Vrací: Potvrzení o spojení a finální URL adresu souboru.
    """
    client_token = request.cookies.get("relace")
    with config.pool.connection() as c:
        discord_uid = c.execute("SELECT * FROM sessions WHERE token_hash = %s", (hashlib.sha256(client_token.encode('utf-8')).hexdigest(),)).fetchone()["discord_uid"]
    data = request.json or {}
    upload_id = data.get('uploadId')
    key = data.get('key')
    parts = data.get('parts')
    
    if not all([upload_id, key, parts]):
        return jsonify({"error": "Chybí povinné parametry pro dokončení uploadu"}), 400
        
    try:
        # Validace a seřazení částí podle čísla (S3/R2 to striktně vyžaduje)
        sorted_parts = sorted(parts, key=lambda x: int(x['PartNumber'])) # 2. Přetypování na int pro jistotu
        
        response = config.s3_client.complete_multipart_upload(
            Bucket=config.S3_BUCKET,
            Key=key,
            UploadId=upload_id,
            MultipartUpload={
                'Parts': sorted_parts
            }
        )
        
        # Vytáhneme original-filename z custom metadat (S3 je vrací se všemi malými písmeny)
        s3_metadata = config.s3_client.head_object(Bucket=config.S3_BUCKET, Key=key)
        metadata_dict = s3_metadata.get('Metadata', {})
        filename = metadata_dict.get('original-filename')
        duration_raw = metadata_dict.get('duration')
        if not duration_raw:
            return jsonify({"error": "Chybí metadata s délkou videa."}), 400

        try:
            duration = float(duration_raw)
            if duration <= 0:
                raise ValueError
        except (ValueError, TypeError):
            return jsonify({"error": "Neplatná délka videa v metadatech."}), 400
                # 3. Zápis do databáze a získání nového ID přesně v tvém stylu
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
                    "title": "NEOZNAČENÝ KLIP",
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
                    "status": "uploaded"
                }
            ).fetchone()["public_id"] # <-- Hned za execute vytáhneme první hodnotu (ID)

        return jsonify({
            "message": "Soubor byl úspěšně spojen",
            "clip_id": new_clip_public_id
        }), 200
        
    except ClientError as e:
        return jsonify({"error": f"Chyba při spojování souboru: {e.response['Error']['Message']}"}), 500
    except Exception as e:
        return jsonify({"error": f"Interní chyba serveru: {str(e)}"}), 500

@app.route('/api/clip/stream', methods=['GET'])
@login_required
def stream_clip():
    public_clip_id = request.args.get('c')
    if not public_clip_id:
        return jsonify({"error": "Parametr 'c' je povinný"}), 400

    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT storage_key, start_time, end_time, duration FROM clips WHERE public_id = %s",
            [public_clip_id]
        ).fetchone()

    if not clip:
        return jsonify({"error": "Klip s timto public_id neexistuje"}), 404

    try:
        url = config.s3_client.generate_presigned_url(
            "get_object",
            Params={"Bucket": config.S3_BUCKET, "Key": clip["storage_key"]},
            ExpiresIn=300
        )
    except (BotoCoreError, ClientError):
        app.logger.exception("Nepodařilo se vygenerovat stream URL.")
        return jsonify({"error": "Stream není dostupný."}), 500

    return jsonify({
        "stream_url": url,
        "start_time": clip["start_time"],
        "end_time": clip["end_time"],
        "duration": clip["duration"],
    }), 200

@app.route('/api/clip/edit', methods=['POST'])
@login_required
def edit_clip():
    data = request.get_json(silent=True) or {}
    public_id = data.get('public_id')

    if not public_id:
        return jsonify({"error": "Parametr 'public_id' je povinný"}), 400

    allowed_fields = ['title', 'description', 'can_be_public', 'start_time', 'end_time', 'clipped_at']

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

@app.route("/api/clip/info", methods=["GET"])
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
        """, (public_id,)).fetchone() # Interní ID klipu do odpovědi neposíláme viz bod 5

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

    return jsonify(clip), 200

@app.route("/api/clip/delete", methods=["DELETE"])
@login_required
def clip_delete():
    # 1. Získání a validace public_id
    try:
        public_id = str(UUID(request.args.get("c", "")))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "Neplatné nebo chybějící public_id."}), 400

    # 2. Získání discord_uid přihlášeného uživatele z cookie relace
    client_token = request.cookies.get("relace")
    session_hash = hashlib.sha256(client_token.encode('utf-8')).hexdigest()
    with config.pool.connection() as c:
        session_row = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (session_hash,)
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
            Key=clip["storage_key"]
        )

        if clip["thumbnail_key"]:
            config.s3_client.delete_object(
                Bucket=config.S3_BUCKET,
                Key=clip["thumbnail_key"]
            )

    except ClientError:
        app.logger.exception("Nepodařilo se smazat klip z R2.")
        return jsonify({
            "error": "Nepodařilo se smazat soubory z úložiště."
        }), 502

    # 6. Smazání vazeb a záznamu z databáze
    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 6a. Nejdřív smažeme vazby v clips_tags
                c.execute(
                    "DELETE FROM clips_tags WHERE clip_id = %s",
                    (clip["id"],)
                )

                # 6b. Potom samotný klip
                deleted = c.execute("""
                    DELETE FROM clips
                    WHERE public_id = %s
                      AND owner_discord_uid = %s
                    RETURNING public_id
                """, (public_id, discord_uid)).fetchone()

    except Exception:
        app.logger.exception("Nepodařilo se smazat klip z databáze.")
        return jsonify({
            "error": (
                "Soubory byly odstraněny z úložiště, "
                "ale databázový záznam se nepodařilo smazat."
            )
        }), 500

    if deleted is None:
        return jsonify({
            "error": "Klip už neexistuje nebo změnil vlastníka."
        }), 409

    return jsonify({
        "message": "Klip byl úspěšně smazán.",
        "public_id": public_id
    }), 200

# TAGY
@app.route("/api/tags", methods=["GET"])
@login_required
def tags_get():
    """Vrátí seznam všech tagů."""
    with config.pool.connection() as c:
        tags = c.execute("""
            SELECT id, label, category, text_color, background_color
            FROM tags
            ORDER BY category, label
        """).fetchall()
    return jsonify(tags), 200

@app.route("/api/tags", methods=["POST"])
@login_required
def tag_create():
    """Vytvoří nový tag."""
    data = request.json or {}

    label = data.get("label")
    category = data.get("category")
    text_color = data.get("text_color")
    background_color = data.get("background_color")

    # 1. Kontrola povinných údajů
    if not isinstance(label, str) or not label.strip():
        return jsonify({"error": "Chybí povinný parametr: label"}), 400

    if not isinstance(category, str) or not category.strip():
        return jsonify({"error": "Chybí povinný parametr: category"}), 400

    if not isinstance(text_color, str) or not text_color.strip():
        return jsonify({"error": "Chybí povinný parametr: text_color"}), 400

    if not isinstance(background_color, str) or not background_color.strip():
        return jsonify({"error": "Chybí povinný parametr: background_color"}), 400

    label = label.strip()
    category = category.strip().lower()
    text_color = text_color.strip().lower()
    background_color = background_color.strip().lower()

    # 2. Kontrola délky a povolené kategorie
    if len(label) > 32:
        return jsonify({"error": "Label může mít maximálně 32 znaků."}), 400

    if category not in config.ALLOWED_TAG_CATEGORIES:
        return jsonify({
            "error": f"Kategorie musí být jedna z: {config.ALLOWED_TAG_CATEGORIES} "
        }), 400

    # 3. Kontrola barev
    for color_name, color_value in (
        ("text_color", text_color),
        ("background_color", background_color),):
        if (
            len(color_value) != 7
            or not color_value.startswith("#")
            or any(ch not in "0123456789abcdef" for ch in color_value[1:])
        ):
            return jsonify({
                "error": f"{color_name} musí být ve formátu #RRGGBB."
            }), 400

    # 4. Vložení do databáze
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
            "error": "Tag s tímto názvem už existuje."
        }), 409

    except Exception:
        app.logger.exception("Nepodařilo se vytvořit tag.")
        return jsonify({
            "error": "Tag se nepodařilo vytvořit."
        }), 500

@app.route("/api/tag", methods=["GET"])
@login_required
def tag_get():
    """Vrátí info o jednom tagu."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "Chybí nebo je neplatný parametr: t"
        }), 400

    with config.pool.connection() as c:
        tag = c.execute("""
            SELECT id, label, category, text_color, background_color
            FROM tags
            WHERE id = %s
        """, (tag_id,)).fetchone()

    if tag is None:
        return jsonify({"error": "Tag nebyl nalezen."}), 404

    return jsonify(tag), 200

@app.route("/api/tag", methods=["PUT"])
@login_required
def tag_update():
    """Upraví existující tag."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "Chybí nebo je neplatný parametr: t"
        }), 400

    data = request.json or {}

    label = data.get("label")
    category = data.get("category")
    text_color = data.get("text_color")
    background_color = data.get("background_color")

    # 1. Kontrola povinných údajů
    if not isinstance(label, str) or not label.strip():
        return jsonify({"error": "Chybí povinný parametr: label"}), 400

    if not isinstance(category, str) or not category.strip():
        return jsonify({"error": "Chybí povinný parametr: category"}), 400

    if not isinstance(text_color, str) or not text_color.strip():
        return jsonify({"error": "Chybí povinný parametr: text_color"}), 400

    if not isinstance(background_color, str) or not background_color.strip():
        return jsonify({"error": "Chybí povinný parametr: background_color"}), 400

    label = label.strip()
    category = category.strip().lower()
    text_color = text_color.strip().lower()
    background_color = background_color.strip().lower()

    # 2. Kontrola délky a povolené kategorie
    if len(label) > 32:
        return jsonify({"error": "Label může mít maximálně 32 znaků."}), 400

    if category not in config.ALLOWED_TAG_CATEGORIES:
        return jsonify({
            "error": f"Kategorie musí být jedna z: {config.ALLOWED_TAG_CATEGORIES}"
        }), 400

    # 3. Kontrola barev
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
                "error": f"{color_name} musí být ve formátu #RRGGBB."
            }), 400

    # 4. Úprava v databázi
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

        if tag is None:
            return jsonify({"error": "Tag nebyl nalezen."}), 404

        return jsonify(tag), 200

    except UniqueViolation:
        return jsonify({
            "error": "Tag s tímto názvem už existuje."
        }), 409

    except Exception:
        app.logger.exception("Nepodařilo se upravit tag.")
        return jsonify({
            "error": "Tag se nepodařilo upravit."
        }), 500

@app.route("/api/tag", methods=["DELETE"])
@login_required
def tag_delete():
    """Smaže tag a všechny jeho vazby na klipy."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "Chybí nebo je neplatný parametr: t"
        }), 400

    try:
        with config.pool.connection() as c:
            with c.transaction():
                # 1. Nejdřív smažeme vazby v clips_tags
                c.execute(
                    "DELETE FROM clips_tags WHERE tag_id = %s",
                    (tag_id,)
                )

                # 2. Potom samotný tag
                deleted = c.execute(
                    "DELETE FROM tags WHERE id = %s RETURNING id",
                    (tag_id,)
                ).fetchone()

    except Exception:
        app.logger.exception("Nepodařilo se smazat tag.")
        return jsonify({
            "error": "Tag se nepodařilo smazat."
        }), 500

    if deleted is None:
        return jsonify({"error": "Tag nebyl nalezen."}), 404

    return jsonify({
        "message": "Tag byl smazán.",
        "id": tag_id
    }), 200

@app.route("/api/clip/tags", methods=["POST"])
@login_required
def clip_tags_set():
    """Nahradí tagy klipu. Prázdné pole tagy odebere."""
    data = request.json or {}
    public_id = data.get("public_id")
    tag_ids = data.get("tag_ids")

    if not public_id:
        return jsonify({"error": "Chybí povinný parametr: public_id"}), 400

    try:
        public_id = str(UUID(public_id))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "Neplatné nebo chybějící public_id."}), 400

    if not isinstance(tag_ids, list):
        return jsonify({"error": "Parametr 'tag_ids' musí být pole."}), 400

    # Převedeme ID na čísla a odstraníme duplicity
    clean_tag_ids = []
    for tag_id in tag_ids:
        try:
            tag_id = int(tag_id)
        except (TypeError, ValueError):
            return jsonify({
                "error": "Všechny hodnoty v 'tag_ids' musí být čísla."
            }), 400

        if tag_id not in clean_tag_ids:
            clean_tag_ids.append(tag_id)

    try:
        with config.pool.connection() as c:
            clip = c.execute(
                "SELECT id FROM clips WHERE public_id = %s",
                (public_id,)
            ).fetchone()

            if clip is None:
                return jsonify({"error": "Klip nebyl nalezen."}), 404

            # Ověříme, že všechny tagy existují
            if clean_tag_ids:
                found = c.execute(
                    "SELECT id FROM tags WHERE id = ANY(%s)",
                    (clean_tag_ids,)
                ).fetchall()
                found_ids = {row["id"] for row in found}
                missing = [
                    tag_id for tag_id in clean_tag_ids
                    if tag_id not in found_ids
                ]

                if missing:
                    return jsonify({
                        "error": f"Tagy neexistují: {', '.join(str(tag_id) for tag_id in missing)}"
                    }), 400

            with c.transaction():
                # 1. Smažeme staré vazby klipu
                c.execute(
                    "DELETE FROM clips_tags WHERE clip_id = %s",
                    (clip["id"],)
                )

                # 2. Vložíme nové vazby
                for tag_id in clean_tag_ids:
                    c.execute(
                        "INSERT INTO clips_tags (clip_id, tag_id) VALUES (%s, %s)",
                        (clip["id"], tag_id)
                    )

        return jsonify({
            "message": "Tagy klipu byly uloženy.",
            "public_id": public_id,
            "tag_ids": clean_tag_ids
        }), 200

    except Exception:
        app.logger.exception("Nepodařilo se uložit tagy klipu.")
        return jsonify({
            "error": "Tagy klipu se nepodařilo uložit."
        }), 500

# EMBEDY - ziskani share linku
@app.route("/api/clip/share", methods=["POST"])
@login_required
def clip_share():
    # 1. Validace public_id z JSON těla
    data = request.get_json(silent=True) or {}
    try:
        public_id = UUID(data.get("public_id", ""))
    except (ValueError, TypeError, AttributeError):
        return jsonify({"error": "Neplatné nebo chybějící public_id."}), 400

    token = None

    with config.pool.connection() as c:
        # 2. Ověření existence klipu.
        clip = c.execute("""
            SELECT id
            FROM clips
            WHERE public_id = %s
            FOR UPDATE
        """, (public_id,)).fetchone()

        if clip is None:
            return jsonify({"error": "Klip nebyl nalezen."}), 404

        # 3. Zkusíme najít existující share link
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
            # 4. Vytvoření nového tokenu s retry při kolizi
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
        return jsonify({"error": "Nepodařilo se vytvořit share odkaz."}), 500

    return jsonify({
        "public_id": str(public_id),
        "token": token,
        "share_url": f"{config.PUBLIC_BASE_URL}/s/{token}"
    }), 200
#specialni endpoint pro shared klipy - info
@app.route("/s/<token>/info", methods=["GET"])
def share_info(token):
    # token z URL není public_id klipu.
    # Je to náhodný share token z tabulky share_links.
    # Podle něj zjistíme, ke kterému klipu patří, a jestli vůbec existuje.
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

        # Tagy dáváme jen u veřejného klipu.
        # U soukromého by mohl název tagu prozradit obsah.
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
    # Když token v databázi není, vrátíme 404.
    # Nechceme vracet prázdný JSON ani chybu 500.
    if clip is None:
        response = jsonify({"error": "Odkaz neexistuje."})
        response.status_code = 404
        response.headers["Cache-Control"] = "no-store"
        return response

    # can_be_public říká, jestli je klip označený jako veřejný.
    # storage_key je v DB NOT NULL, takže veřejný klip je vždy streamovatelný.
    # Proto stačí kontrolovat jen can_be_public.
    is_public = bool(clip["can_be_public"])

    # Adresy skládáme přímo tady, ať je vidět, co přesně route vrací.
    # config.PUBLIC_BASE_URL je například http://127.0.0.1:5000
    # nebo v produkci https://api.clipshare.tech.
    share_url = f"{config.PUBLIC_BASE_URL}/s/{token}"
    stream_url = f"{config.PUBLIC_BASE_URL}/s/{token}/stream" if is_public else None
    thumbnail_url = f"{config.PUBLIC_BASE_URL}/s/{token}/thumbnail"

    # Veřejný klip může ukázat normální název a popis.
    # Soukromý klip záměrně neprozradí delku.
    # Přihlášený uživatel si pak stejně načte plná data přes /api/clip/info.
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

    # public_id převádíme na string, protože UUID nejde přímo převést na JSON.
    # Posíláme ho i u soukromého klipu. FE ho použije až po přihlášení
    # pro normální playClip(public_id). Ownership se nekontroluje.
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

    # Info se může měnit podle stavu klipu, proto ho nechceme cachovat.
    response.headers["Cache-Control"] = "no-store"
    return response


# co se stane kdyz nekdo pujde na ten share odkaz
@app.route("/s/<token>", methods=["GET"])
def share_page(token):
    # 1. Podle share tokenu najdeme klip.
    # token není public_id. Je to náhodný token z tabulky share_links.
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
                c.can_be_public
            FROM share_links sl
            JOIN clips c ON c.id = sl.clip_id
            WHERE sl.token = %s
            """,
            (token,),
        ).fetchone()

    # 2. Token neexistuje nebo klip byl smazaný.
    # Backend nic nerenderuje. Pošle uživatele na frontendovou 404.
    if clip is None:
        response = redirect(f"{config.SPA_REDIRECT_URL}/404.html", code=302)
        response.headers["Cache-Control"] = "no-store, max-age=0"
        response.headers["X-Robots-Tag"] = "noindex"
        return response

    # 3. storage_key je v DB NOT NULL, takže veřejný klip je vždy streamovatelný.
    # Proto stačí kontrolovat can_be_public.
    is_public = bool(clip["can_be_public"])

    # 4. Adresy skládáme přímo tady, ať je vidět, co SSR používá.
    share_url = f"{config.PUBLIC_BASE_URL}/s/{token}"
    placeholder_url = f"{config.SPA_REDIRECT_URL}/private-placeholder.jpg"

    # 5. Instant redirect do SPA.
    # Discord JavaScript nespouští, takže uvidí jen metadata v <head>.
    # Prohlížeč JavaScript spustí a okamžitě skočí na FE.
    redirect_url = f"{config.SPA_PAGE_URL}?s={quote(token)}"
    if request.args.get("no_redirect") == "1":
        redirect_url = None

    # 6. Texty pro Discord a náhled.
    if is_public:
        page_title = clip["title"] or "ClipShare klip"
        page_description = clip["description"] or "Klip nasdílený přes ClipShare."
    else:
        page_title = clip["title"] or "Soukromý klip"
        page_description = "Tento klip je soukromý. Pro přehrání se přihlas na ClipShare."

    # 7. Hezké datum pro text v Discordu.
    if clip["clipped_at"]:
        dt = clip["clipped_at"]
        clipped_at_text = (
            f"{dt.day}.{dt.month}.{dt.year % 100} "
            f"v {dt.hour:02d}:{dt.minute:02d}"
        )
    else:
        clipped_at_text = "neznámé datum"

    # 8. URL pro video a thumbnail.
    # Pro embed vracíme backendové endpointy. S3 presigned URL se vygeneruje až v nich.
    if is_public:
        stream_url = f"{config.PUBLIC_BASE_URL}/s/{token}/stream"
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
        media_url = stream_url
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

    # JSON jde do <script>. Replace </ chrání před názvem klipu,
    # který by mohl obsahovat </script> a rozbít HTML.
    component_embed_json = json.dumps(
        component_payload,
        ensure_ascii=False,
        separators=(",", ":"),
    ).replace("</", "<\\/")

    # 10. Vrátíme HTML. Prohlížeč se z něj okamžitě přesměruje do SPA.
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

@app.route("/s/<token>/stream", methods=["GET"])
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
        return jsonify({"error": "Odkaz neexistuje."}), 404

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
        app.logger.exception("Nepodařilo se vygenerovat stream URL.")
        return jsonify({"error": "Stream není dostupný."}), 500

    response = redirect(url, code=302)
    response.headers["Cache-Control"] = "no-store, max-age=0"
    return response

@app.route("/s/<token>/thumbnail", methods=["GET"])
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
        return jsonify({"error": "Odkaz neexistuje."}), 404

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
        app.logger.exception("Nepodařilo se vygenerovat thumbnail URL.")
        return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)

    response = redirect(url, code=302)
    response.headers["Cache-Control"] = "no-store, max-age=0"
    return response

@app.route("/api/clip/thumbnail/url", methods=["POST"])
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

    allowed = {"jpg", "jpeg", "png", "webp"}
    if ext not in allowed:
        return jsonify({"error": f"Nepovolený formát. Povolené: {', '.join(allowed)}."}), 400

    # Overime ze klip existuje
    with config.pool.connection() as c:
        clip = c.execute(
            "SELECT id FROM clips WHERE public_id = %s",
            (public_id,)
        ).fetchone()
        if clip is None:
            return jsonify({"error": "Klip neexistuje."}), 404

    thumbnail_uuid = str(uuid.uuid4())
    key = f"thumbnails/{thumbnail_uuid}.{ext}"

    return jsonify({"key": key}), 200


@app.route("/api/clip/thumbnail", methods=["POST"])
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
    allowed = {"jpg", "jpeg", "png", "webp"}
    if ext not in allowed:
        return jsonify({"error": f"Nepovolený formát. Povolené: {', '.join(allowed)}."}), 400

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
            (public_id,)
        ).fetchone()
        if clip is None:
            return jsonify({"error": "Klip neexistuje."}), 404

        # Nahrajeme soubor do R2 z backendu — preskocime CORS/mixed-content
        try:
            config.s3_client.put_object(
                Bucket=config.S3_BUCKET,
                Key=key,
                Body=file.stream,
                ContentType=content_type,
                ContentLength=size,
            )
        except (BotoCoreError, ClientError):
            app.logger.exception("Nepodařilo se nahrát thumbnail do R2.")
            return jsonify({"error": "Nahrání do úložiště selhalo."}), 502

        old_key = clip["thumbnail_key"]
        c.execute(
            "UPDATE clips SET thumbnail_key = %s WHERE id = %s",
            (key, clip["id"])
        )

    # Smazani stareho thumbnailu z R2
    if old_key and old_key != key:
        try:
            config.s3_client.delete_object(Bucket=config.S3_BUCKET, Key=old_key)
        except (BotoCoreError, ClientError):
            app.logger.exception("Nepodařilo se smazat starý thumbnail.")

    return jsonify({"message": "Thumbnail uložen."}), 200


@app.route("/api/clip/thumbnail", methods=["DELETE"])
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
            (public_id,)
        ).fetchone()
        if clip is None:
            return jsonify({"error": "Klip neexistuje."}), 404

        thumbnail_key = clip["thumbnail_key"]
        if not thumbnail_key:
            return jsonify({"message": "Thumbnail neexistuje."}), 200

        c.execute(
            "UPDATE clips SET thumbnail_key = NULL WHERE id = %s",
            (clip["id"],)
        )

    try:
        config.s3_client.delete_object(Bucket=config.S3_BUCKET, Key=thumbnail_key)
    except (BotoCoreError, ClientError):
        app.logger.exception("Nepodařilo se smazat thumbnail z R2.")

    return jsonify({"message": "Thumbnail smazán."}), 200


@app.route("/api/clip/thumbnail", methods=["GET"])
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
            (public_id,)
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
                ExpiresIn=30
            )
            response = redirect(url, code=302)
            response.headers["Cache-Control"] = "no-store, max-age=0"
            return response
        except (BotoCoreError, ClientError):
            app.logger.exception("Nepodařilo se vygenerovat thumbnail URL.")
            return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)
    else:
        return redirect(config.DEFAULT_THUMBNAIL_URL, code=302)
        
@app.route("/health", methods=["GET"])
def health():
    try:
        with config.pool.connection() as c:
            c.execute("SELECT 1")
        config.s3_client.head_bucket(Bucket=config.S3_BUCKET)
        return jsonify({"status": "ok"}), 200
    except Exception:
        return jsonify({"status": "error"}), 503
        

if __name__ == "__main__":
    print("\n")
    print("░█▀▀░█░░░▀█▀░█▀█░█▀▀░█░█░█▀█░█▀▄░█▀▀")
    print("░█░░░█░░░░█░░█▀▀░▀▀█░█▀█░█▀█░█▀▄░█▀▀")
    print("░▀▀▀░▀▀▀░▀▀▀░▀░░░▀▀▀░▀░▀░▀░▀░▀░▀░▀▀▀")
    app.run(debug=True, port=5000)