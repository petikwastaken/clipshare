import os
from pathlib import Path
import requests
from dotenv import load_dotenv
from flask import Flask, redirect, request, jsonify
from flask_cors import CORS
import secrets
from psycopg_pool import ConnectionPool
from psycopg.rows import dict_row
from psycopg.errors import UniqueViolation
import atexit
from datetime import datetime, timedelta, timezone
from functools import wraps
import hashlib
from pprint import pprint
import boto3
from botocore.exceptions import ClientError
from botocore.config import Config
import uuid
from uuid import UUID
# ==============================================================================
# 1. KONFIGURACE A INICIALIZACE
# ==============================================================================

# Načtení proměnných prostředí z .env souboru ve stejné složce
SCRIPT_DIR: Path = Path(__file__).resolve().parent
load_dotenv(SCRIPT_DIR / ".env")

app = Flask(__name__)
app.config.update(
    SESSION_COOKIE_SAMESITE='Lax', # Dovolí předat cookie po přesměrování z Discordu
    SESSION_COOKIE_HTTPONLY=True,
)
# URL do DB s user:pass
DATABASE_URL = os.environ["DATABASE_URL"]
pool = ConnectionPool(
    conninfo=DATABASE_URL,
    min_size=1,       # Šetří paměť na Azure (drží jen jedno trvalé spojení)
    max_size=10,      # Bezpečný strop, který nikdy nepřekročí limity databáze
    kwargs={"row_factory": dict_row}  # Výsledky budou rovnou jako čitelné slovníky (dict)
)
atexit.register(pool.close) # po ukonceni/crashi BE se ukonci veskere pripojeni k DB

# FRONTEND ADRESA: Kde běží tvůj statický web (např. přes python -m http.server 8000)
FRONTEND_URL = "https://clipshare.tech"
# Kam Discord přesměruje uživatele po schválení přihlášení (musí odpovídat nastavení v Discord Portálu)
REDIRECT_URI = "https://clipshare.tech"

# TAGY
ALLOWED_TAG_CATEGORIES = ["members", "games", "events", "other"]

# CONFIG CORS:
# - origins: Dovolí volání API pouze z adresy nášho Frontendu.
# - supports_credentials=True: DŮLEŽITÉ! Umožní prohlížeči sdílet Cookies/Session
#   mezi portem 8000 (FE) a 5000 (BE).
CORS(app, origins=[FRONTEND_URL], supports_credentials=True)

# S3 promenne a konfigurace
S3_ENDPOINT   = os.environ["R2_ENDPOINT"]
S3_ACCESS_KEY = os.environ["R2_ACCESS_KEY"]
S3_SECRET_KEY = os.environ["R2_SECRET_KEY"]
S3_BUCKET     = os.environ["R2_BUCKET"]

# Speciální konfigurace pro R2 (vynucení AWS v4 signatury pro správné fungování Presigned URLs)
r2_config = Config(
    signature_version='s3v4',
    retries={'max_attempts': 3}
)

# Inicializace klienta
s3_client = boto3.client(
    "s3",
    endpoint_url=S3_ENDPOINT,
    aws_access_key_id=S3_ACCESS_KEY,
    aws_secret_access_key=S3_SECRET_KEY,
    region_name="auto", # dulezite pri pouzivani cloudflare r2
    config=r2_config
)

# Discord OAuth2 údaje z .env
CLIENT_ID = os.environ["DISCORD_CLIENT_ID"]
CLIENT_SECRET = os.environ["DISCORD_CLIENT_SECRET"]

# Discord API endpointy
DISCORD_AUTHORIZE_URL = "https://discord.com/oauth2/authorize"
DISCORD_TOKEN_URL = "https://discord.com/api/oauth2/token"
DISCORD_USER_URL = "https://discord.com/api/users/@me"

def login_required(f):
    @wraps(f)
    def decorated_function(*args, **kwargs):
        client_token = request.cookies.get("relace")
        termination = False
        session_hash = None
        if client_token:
            session_hash = hashlib.sha256(client_token.encode('utf-8')).hexdigest()
            with pool.connection() as c:
                user = c.execute("SELECT * FROM sessions WHERE token_hash = %s", (session_hash,)).fetchone()
            if user:
                if datetime.fromisoformat(str(user["expires_at"])) < datetime.now(timezone.utc):
                    print("Uzivatelova session cookie neni platna! 401")
                    termination = True
                else:
                    with pool.connection() as c:
                        c.execute("UPDATE sessions SET last_used_at = %s WHERE token_hash = %s", (datetime.now(timezone.utc), session_hash))
                    print("Uzivatel autentizovan!")
            else:
                print("Uzivatelova session cookie neni v session DB! 401")
                termination = True
        else:
            print("Uzivatel nema session cookie! 401")
            termination = True       

                
        if termination == True:
            with pool.connection() as c:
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
    with pool.connection() as c:
        session = c.execute("SELECT * FROM sessions WHERE token_hash = %s", (token_hash,)).fetchone()
        user = c.execute("SELECT * FROM users WHERE discord_uid = %s", (session["discord_uid"],)).fetchone()
        
    user_data = {
        "id": session["discord_uid"],
        "username": user["username"]
    }
    
    return jsonify({
        "authenticated": True,
        "user": user_data
    }), 200


@app.route("/logout", methods=["POST"])
@login_required
def logout():
    """Smaže uživatelskou relaci (odhlásí uživatele)."""
    session = request.cookies.get("relace")
    print(session)
    with pool.connection() as c:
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
    params = {
        "client_id": CLIENT_ID,
        "redirect_uri": REDIRECT_URI,
        "response_type": "code",
        "scope": "identify", # Žádáme pouze o základní identitu uživatele
    }

    # Sestavení finální URL s parametrama (https://discord.com/oauth2/authorize?client_id=...)
    prepared_request = requests.Request("GET", DISCORD_AUTHORIZE_URL, params=params).prepare()
    
    return redirect(prepared_request.url)

@app.route("/callback", methods=["GET"])
def callback():
    code = request.args.get("code")
    if not code:
        return jsonify({"error": "Autorizační kód nebyl dodán."}), 400

    # --- A) Výměna 'code' za 'access_token' ---
    payload_token = {
        "client_id": CLIENT_ID,
        "client_secret": CLIENT_SECRET,
        "grant_type": "authorization_code",
        "code": code,
        "redirect_uri": REDIRECT_URI,
    }
    
    token_response = requests.post(DISCORD_TOKEN_URL, data=payload_token)
    if token_response.status_code != 200:
        return jsonify({"error": "Selhala výměna kódu za access token."}), 400

    access_token = token_response.json().get("access_token")

    # --- B) Získání profilu uživatele z Discord API ---
    headers = {"Authorization": f"Bearer {access_token}"}
    user_response = requests.get(DISCORD_USER_URL, headers=headers)
    
    if user_response.status_code != 200:
        return jsonify({"error": "Selhalo načtení uživatelského profilu z Discordu."}), 400

    discord_user = user_response.json()
    with pool.connection() as c:
        if not c.execute("SELECT discord_uid FROM users WHERE discord_uid=%s", (discord_user["id"],)).fetchone():
            return jsonify({"error": "Tento discord uzivatel neni povolen."}), 401
    # --- C) Vygenerování tokenu a uložení na BE ---
    new_token = secrets.token_urlsafe(32)
    new_token_hashed = hashlib.sha256(new_token.encode('utf-8')).hexdigest()
    # Vypočítá aktuální čas + 24 hodin (v UTC zóně)
    vypocitany_exp_cas = datetime.now(timezone.utc) + timedelta(hours=24)
    with pool.connection() as c:
        c.execute(
        "INSERT INTO sessions (discord_uid, token_hash, created_at, expires_at, last_used_at, ip_address, user_agent) VALUES (%s, %s, %s, %s, %s, %s, %s)",
        (discord_user["id"], new_token_hashed, datetime.now(timezone.utc),vypocitany_exp_cas, datetime.now(timezone.utc), request.remote_addr,request.headers.get('User-Agent'))
    )
    # --- D) Vytvoření Response objektu a nastavení čisté cookie ---
    response = redirect(FRONTEND_URL)
    response.set_cookie(
        key="relace",
        value=new_token,
        httponly=True,   # Ochrana před XSS
        samesite="Lax",  # Projde po redirectu z Discordu
        secure=False,    # V produkci s HTTPS změň na True
        max_age=86400    # 86400 = 24 hodin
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

    # 3. Načtení klipů a jejich tagů
    query = """
        SELECT id, public_id, owner_discord_uid, title, description,
               duration, clipped_at, uploaded_at, filename, status, can_be_public
        FROM clips
        WHERE (%s::timestamptz IS NULL OR uploaded_at < %s)
        ORDER BY uploaded_at DESC
        LIMIT %s
    """

    with pool.connection() as c:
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
        clip.pop("id", None)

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
    safe_ext = ext if ext in {'.mp4', '.webm'} else ''

    key = f"clips/{uuid.uuid4()}{safe_ext}"

    try:
        response = s3_client.create_multipart_upload(
            Bucket=S3_BUCKET,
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
        presigned_url = s3_client.generate_presigned_url(
            ClientMethod='upload_part',
            Params={
                'Bucket': S3_BUCKET,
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
    with pool.connection() as c:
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
        
        response = s3_client.complete_multipart_upload(
            Bucket=S3_BUCKET,
            Key=key,
            UploadId=upload_id,
            MultipartUpload={
                'Parts': sorted_parts
            }
        )
        
        # Vytáhneme original-filename z custom metadat (S3 je vrací se všemi malými písmeny)
        s3_metadata = s3_client.head_object(Bucket=S3_BUCKET, Key=key)
        metadata_dict = s3_metadata.get('Metadata', {})
        filename = metadata_dict.get('original-filename')
        duration = metadata_dict.get('duration')
                # 3. Zápis do databáze a získání nového ID přesně v tvém stylu
        with pool.connection() as c:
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
                    "duration": float(duration),
                    "can_be_public": True,
                    "clipped_at": datetime.now(timezone.utc),
                    "uploaded_via": "N/A",
                    "start_time": 0.0,
                    "end_time": float(duration),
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
    # Získání ID z adresy za otazníkem (?id=123)
    public_clip_id = request.args.get('public_id')
    if not public_clip_id:
        return jsonify({"error": "Parametr 'id' je povinný"}), 400
    
    with pool.connection() as c:
        key = c.execute("SELECT storage_key FROM clips WHERE public_id = %s", [public_clip_id]).fetchone()
    if not key:
        return jsonify({"error": "Klip s timto public_id neexistuje"}), 404
    
    url = s3_client.generate_presigned_url("get_object", Params={"Bucket": S3_BUCKET, "Key": key["storage_key"]}, ExpiresIn=300)
    return jsonify({"stream_url": url}), 200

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
        with pool.connection() as c:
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
    with pool.connection() as c:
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
    with pool.connection() as c:
        session_row = c.execute(
            "SELECT discord_uid FROM sessions WHERE token_hash = %s",
            (session_hash,)
        ).fetchone()

    if session_row is None:
        return jsonify({"error": "Session nebyla nalezena."}), 401

    discord_uid = str(session_row["discord_uid"])

    # 3. Načtení klipu z databáze
    with pool.connection() as c:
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
        s3_client.delete_object(
            Bucket=S3_BUCKET,
            Key=clip["storage_key"]
        )

        if clip["thumbnail_key"]:
            s3_client.delete_object(
                Bucket=S3_BUCKET,
                Key=clip["thumbnail_key"]
            )

    except ClientError:
        app.logger.exception("Nepodařilo se smazat klip z R2.")
        return jsonify({
            "error": "Nepodařilo se smazat soubory z úložiště."
        }), 502

    # 6. Smazání vazeb a záznamu z databáze
    try:
        with pool.connection() as c:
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
    with pool.connection() as c:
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

    if category not in ALLOWED_TAG_CATEGORIES:
        return jsonify({
            "error": f"Kategorie musí být jedna z: {ALLOWED_TAG_CATEGORIES} "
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
        with pool.connection() as c:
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

@app.route("/api/tag/", methods=["GET"], strict_slashes=False)
@login_required
def tag_get():
    """Vrátí info o jednom tagu."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "Chybí nebo je neplatný parametr: t"
        }), 400

    with pool.connection() as c:
        tag = c.execute("""
            SELECT id, label, category, text_color, background_color
            FROM tags
            WHERE id = %s
        """, (tag_id,)).fetchone()

    if tag is None:
        return jsonify({"error": "Tag nebyl nalezen."}), 404

    return jsonify(tag), 200

@app.route("/api/tag/", methods=["PUT"], strict_slashes=False)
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

    if category not in ALLOWED_TAG_CATEGORIES:
        return jsonify({
            "error": f"Kategorie musí být jedna z: {ALLOWED_TAG_CATEGORIES}"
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
        with pool.connection() as c:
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

@app.route("/api/tag/", methods=["DELETE"], strict_slashes=False)
@login_required
def tag_delete():
    """Smaže tag a všechny jeho vazby na klipy."""
    tag_id = request.args.get("t", type=int)

    if not tag_id:
        return jsonify({
            "error": "Chybí nebo je neplatný parametr: t"
        }), 400

    try:
        with pool.connection() as c:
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
        with pool.connection() as c:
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

if __name__ == "__main__":
    app.run(debug=True, port=5000)