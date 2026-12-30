import json
import os
import secrets
import threading
import time
from datetime import datetime, timezone
from pathlib import Path

import boto3
from botocore.exceptions import BotoCoreError, ClientError
from dotenv import load_dotenv
from flask import Flask, abort, jsonify, make_response, redirect, render_template, request, send_from_directory

BASE_DIR = Path(__file__).resolve().parent
load_dotenv(BASE_DIR.parent / ".env")
load_dotenv(BASE_DIR / ".env", override=True)

APP_TITLE = "ClipShare Embed Test"
HOST = os.environ.get("EMBED_TEST_HOST", "127.0.0.1")
PORT = int(os.environ.get("EMBED_TEST_PORT", "5001"))
PUBLIC_BASE_URL = os.environ.get("PUBLIC_BASE_URL", f"http://{HOST}:{PORT}").rstrip("/")
SPA_REDIRECT_URL = os.environ.get("SPA_REDIRECT_URL", "https://www.google.com")
SPA_REDIRECT_DELAY_MS = int(os.environ.get("SPA_REDIRECT_DELAY_MS", "2000"))
PRESIGN_TTL = int(os.environ.get("EMBED_PRESIGN_TTL", "604800"))

EMBED_ACCENT_COLOR_PUBLIC = int(
    os.environ.get("EMBED_ACCENT_COLOR_PUBLIC", "10181046"), 0
)
EMBED_ACCENT_COLOR_PRIVATE = int(
    os.environ.get("EMBED_ACCENT_COLOR_PRIVATE", "0xEF4444"), 0
)

R2_ENDPOINT = os.environ.get("R2_ENDPOINT")
R2_BUCKET = os.environ.get("R2_BUCKET")
R2_ACCESS_KEY = os.environ.get("R2_ACCESS_KEY")
R2_SECRET_KEY = os.environ.get("R2_SECRET_KEY")

VIDEO_KEY = os.environ.get("EMBED_TEST_VIDEO_KEY", "clips/Richard_moment.mp4")
VIDEO_CONTENT_TYPE = os.environ.get("EMBED_TEST_VIDEO_CONTENT_TYPE", "video/mp4")
VIDEO_DURATION = float(os.environ.get("EMBED_TEST_VIDEO_DURATION", "12.933"))

CLIP_DATA = [
    {
        "title": "Richard moment",
        "description": "dejme tomu ze tady je legit popis ktery dava smysl a elegantne popisuje ten klip, dekujeme!",
        "storage_key": "clips/test_public.mp4",
        "content_type": VIDEO_CONTENT_TYPE,
        "duration": VIDEO_DURATION,
        "public": True,
        "thumbnail_file": "clip-thumbnail.jpg",
        "clipped_at": "2026-01-15T17:04:00+00:00",
    },
    {
        "title": "Soukromý Richard moment",
        "description": "Tento klip je soukromý. Přihlaš se pro přístup.",
        "storage_key": "clips/test_private.mp4",
        "content_type": VIDEO_CONTENT_TYPE,
        "duration": VIDEO_DURATION,
        "public": False,
        "thumbnail_file": "private-placeholder.jpg",
        "clipped_at": "2026-01-15T17:04:00+00:00",
    },
]

app = Flask(__name__)
app.config["JSON_SORT_KEYS"] = False

clip_lock = threading.Lock()
share_lock = threading.Lock()

CLIP_IDS = ["clip_1", "clip_2"]
CLIPS = {}
for idx, clip_id in enumerate(CLIP_IDS):
    clip = dict(CLIP_DATA[idx])
    clip["clipped_at"] = datetime.fromisoformat(clip["clipped_at"])
    CLIPS[clip_id] = clip

SHARE_LINKS = {}
CLIP_SHARES = {}


def r2_configured():
    return all([R2_ENDPOINT, R2_BUCKET, R2_ACCESS_KEY, R2_SECRET_KEY])


def make_s3_client():
    if not r2_configured():
        return None
    return boto3.client(
        "s3",
        endpoint_url=R2_ENDPOINT,
        aws_access_key_id=R2_ACCESS_KEY,
        aws_secret_access_key=R2_SECRET_KEY,
        region_name="auto",
    )


s3_client = make_s3_client()


def presign_video(clip):
    if s3_client is None:
        raise RuntimeError("R2 není nakonfigurované")
    return s3_client.generate_presigned_url(
        "get_object",
        Params={
            "Bucket": R2_BUCKET,
            "Key": clip["storage_key"],
            "ResponseContentType": clip["content_type"],
            "ResponseContentDisposition": "inline",
        },
        ExpiresIn=PRESIGN_TTL,
    )


def share_page_url(token):
    return f"{PUBLIC_BASE_URL}/s/{token}"


def embed_endpoint_url(token):
    return f"{PUBLIC_BASE_URL}/s/{token}/embed"


def thumbnail_url(clip_id):
    return f"{PUBLIC_BASE_URL}/thumbnail/{clip_id}"


def redirect_url_for(clip_id, token):
    target = SPA_REDIRECT_URL
    target = target.replace("{clip_id}", clip_id)
    target = target.replace("{token}", token)
    return target


def format_clipped_at(dt):
    return f"{dt.day}.{dt.month}.{dt.year % 100} v {dt.hour:02d}:{dt.minute:02d}"


def generate_share_token():
    """Has to be called under share_lock."""
    for _ in range(10):
        token = secrets.token_urlsafe(8)
        if token not in SHARE_LINKS:
            return token
    raise RuntimeError("Nepodařilo se vygenerovat unikátní share token")


def get_or_create_share_link(clip_id):
    with share_lock:
        if clip_id in CLIP_SHARES:
            return CLIP_SHARES[clip_id]
        token = generate_share_token()
        SHARE_LINKS[token] = clip_id
        CLIP_SHARES[clip_id] = token
        return token


def regenerate_share_link(clip_id):
    with share_lock:
        token = CLIP_SHARES.pop(clip_id, None)
        if token:
            SHARE_LINKS.pop(token, None)
        new_token = generate_share_token()
        SHARE_LINKS[new_token] = clip_id
        CLIP_SHARES[clip_id] = new_token
        return new_token


def revoke_share_links(clip_id):
    with share_lock:
        token = CLIP_SHARES.pop(clip_id, None)
        if token:
            SHARE_LINKS.pop(token, None)


def rename_s3_object(clip):
    if s3_client is None:
        raise RuntimeError("R2 není nakonfigurované")
    old_key = clip["storage_key"]
    suffix = secrets.token_hex(4)
    if "/" in old_key:
        prefix, name = old_key.rsplit("/", 1)
        new_key = f"{prefix}/{suffix}_{name}"
    else:
        new_key = f"{suffix}_{old_key}"

    s3_client.copy_object(
        Bucket=R2_BUCKET,
        Key=new_key,
        CopySource={"Bucket": R2_BUCKET, "Key": old_key},
        ContentType=clip["content_type"],
        MetadataDirective="REPLACE",
    )
    clip["storage_key"] = new_key
    s3_client.delete_object(Bucket=R2_BUCKET, Key=old_key)
    return new_key


def clip_view(clip, clip_id):
    return {
        "id": clip_id,
        "title": clip["title"],
        "description": clip["description"],
        "public": clip["public"],
        "storage_key": clip["storage_key"],
        "duration": clip["duration"],
        "thumbnail_url": thumbnail_url(clip_id),
    }


def share_link_view(token, clip_id):
    return {
        "token": token,
        "clip_id": clip_id,
        "share_url": share_page_url(token),
    }


def accent_color(clip):
    return EMBED_ACCENT_COLOR_PUBLIC if clip["public"] else EMBED_ACCENT_COLOR_PRIVATE


def component_embed_payload(token, clip):
    share = share_page_url(token)
    clipped = format_clipped_at(clip["clipped_at"])
    content = f"# **{clip['title']}**\n{clip['description']}\n\n`Klipnuto {clipped}`"

    if clip["public"]:
        try:
            media_url = presign_video(clip)
        except (BotoCoreError, ClientError, RuntimeError):
            media_url = thumbnail_url(token)
    else:
        media_url = thumbnail_url(token)

    return {
        "component": {
            "type": 17,
            "accent_color": accent_color(clip),
            "components": [
                {"type": 10, "content": content},
                {"type": 12, "items": [{"media": {"url": media_url}}]},
                {
                    "type": 1,
                    "components": [
                        {
                            "type": 2,
                            "style": 5,
                            "label": "Otevřít ClipShare",
                            "url": share,
                        }
                    ],
                },
            ],
        }
    }


def component_embed_json(token, clip):
    payload = component_embed_payload(token, clip)
    return json.dumps(payload, ensure_ascii=False, separators=(",", ":"))


def no_store(response):
    response.headers["Cache-Control"] = "no-store, max-age=0"
    response.headers["Pragma"] = "no-cache"
    return response


@app.get("/")
def dashboard():
    clips = []
    for clip_id, clip in CLIPS.items():
        entry = clip_view(clip, clip_id)
        entry["share_token"] = CLIP_SHARES.get(clip_id)
        clips.append(entry)

    config = {
        "base_url": PUBLIC_BASE_URL,
        "r2_configured": r2_configured(),
        "bucket": R2_BUCKET or "",
        "video_key": VIDEO_KEY,
        "video_content_type": VIDEO_CONTENT_TYPE,
        "presign_ttl": PRESIGN_TTL,
        "presign_ttl_days": round(PRESIGN_TTL / 86400, 2),
        "spa_redirect_url": SPA_REDIRECT_URL,
        "spa_redirect_delay_ms": SPA_REDIRECT_DELAY_MS,
        "accent_color_public": f"#{EMBED_ACCENT_COLOR_PUBLIC:06X}",
        "accent_color_private": f"#{EMBED_ACCENT_COLOR_PRIVATE:06X}",
        "localhost_warning": any(
            host in PUBLIC_BASE_URL
            for host in ("127.0.0.1", "localhost", "0.0.0.0")
        ),
    }
    return render_template("dashboard.html", title=APP_TITLE, clips=clips, config=config)


@app.get("/healthz")
def healthz():
    return jsonify({"ok": True, "r2_configured": r2_configured(), "bucket": R2_BUCKET or None})


@app.get("/test/state")
def test_state():
    return jsonify(
        {
            "base_url": PUBLIC_BASE_URL,
            "spa_redirect_url": SPA_REDIRECT_URL,
            "spa_redirect_delay_ms": SPA_REDIRECT_DELAY_MS,
            "presign_ttl": PRESIGN_TTL,
            "r2_configured": r2_configured(),
            "bucket": R2_BUCKET or None,
            "video_key": VIDEO_KEY,
            "video_content_type": VIDEO_CONTENT_TYPE,
            "clips": [clip_view(clip, clip_id) for clip_id, clip in CLIPS.items()],
            "share_links": [
                share_link_view(token, clip_id) for token, clip_id in SHARE_LINKS.items()
            ],
        }
    )


@app.post("/test/clips/<clip_id>/share")
def create_share_link(clip_id):
    clip = CLIPS.get(clip_id)
    if clip is None:
        abort(404)
    token = get_or_create_share_link(clip_id)

    wants_json = (
        request.args.get("json") == "1"
        or request.is_json
        or request.accept_mimetypes.best == "application/json"
    )
    if wants_json:
        return jsonify({"ok": True, "share_link": share_link_view(token, clip_id)})
    return redirect(f"/?shared={clip_id}")


@app.post("/test/clips/<clip_id>/regenerate")
def regenerate_share(clip_id):
    clip = CLIPS.get(clip_id)
    if clip is None:
        abort(404)
    token = regenerate_share_link(clip_id)

    wants_json = (
        request.args.get("json") == "1"
        or request.is_json
        or request.accept_mimetypes.best == "application/json"
    )
    if wants_json:
        return jsonify({"ok": True, "share_link": share_link_view(token, clip_id)})
    return redirect(f"/?regenerated={clip_id}")


@app.get("/s/<token>")
def share_page(token):
    clip_id = SHARE_LINKS.get(token)
    if clip_id is None:
        response = make_response(
            render_template(
                "clip.html",
                title="Odkaz neexistuje",
                clip=None,
                token=token,
                is_public=False,
                page_title="Odkaz neexistuje",
                description="Tento share odkaz byl zrušen nebo nikdy neexistoval.",
                share_url=share_page_url(token),
                image_url=f"{PUBLIC_BASE_URL}/static/private-placeholder.jpg",
                component_embed_json=None,
                redirect_url=None,
                redirect_delay_ms=SPA_REDIRECT_DELAY_MS,
            ),
            404,
        )
        return no_store(response)

    clip = CLIPS[clip_id]
    is_public = bool(clip["public"])
    disable_redirect = request.args.get("no_redirect") == "1"

    response = make_response(
        render_template(
            "clip.html",
            title=clip["title"] if is_public else "Soukromý klip",
            clip=clip,
            token=token,
            is_public=is_public,
            page_title=clip["title"] if is_public else "Soukromý klip",
            description=(
                clip["description"]
                if is_public
                else "Tento klip je soukromý. Přihlaš se pro přístup."
            ),
            share_url=share_page_url(token),
            embed_url=embed_endpoint_url(token) if is_public else None,
            image_url=thumbnail_url(token),
            component_embed_json=component_embed_json(token, clip),
            redirect_url=None if disable_redirect else redirect_url_for(clip_id, token),
            redirect_delay_ms=SPA_REDIRECT_DELAY_MS,
        )
    )
    return no_store(response)


@app.get("/s/<token>/embed")
def share_embed(token):
    clip_id = SHARE_LINKS.get(token)
    if clip_id is None:
        abort(404)
    clip = CLIPS[clip_id]
    if not clip["public"]:
        abort(403)

    try:
        target = presign_video(clip)
    except (BotoCoreError, ClientError, RuntimeError):
        abort(503)

    response = redirect(target, code=302)
    response.headers["Cache-Control"] = "no-store, max-age=0"
    response.headers["Pragma"] = "no-cache"
    response.headers["X-Robots-Tag"] = "noindex"
    return response


@app.get("/thumbnail/<token_or_clip_id>")
def thumbnail(token_or_clip_id):
    clip_id = SHARE_LINKS.get(token_or_clip_id, token_or_clip_id)
    clip = CLIPS.get(clip_id)
    if clip is None or not clip["public"]:
        return send_from_directory(app.static_folder, "private-placeholder.jpg")
    return send_from_directory(app.static_folder, clip.get("thumbnail_file", "clip-thumbnail.jpg"))


@app.post("/test/clips/<clip_id>/toggle")
def toggle_clip(clip_id):
    clip = CLIPS.get(clip_id)
    if clip is None:
        abort(404)

    with clip_lock:
        making_private = clip["public"]
        clip["public"] = not clip["public"]
        if making_private:
            try:
                rename_s3_object(clip)
            except Exception as exc:
                print(f"VAROVÁNÍ: Nepodařilo se přejmenovat S3 objekt: {exc}")

    wants_json = (
        request.args.get("json") == "1"
        or request.is_json
        or request.accept_mimetypes.best == "application/json"
    )
    if wants_json:
        return jsonify({"ok": True, "clip": clip_view(clip, clip_id)})
    return redirect(f"/?toggled={clip_id}")


@app.errorhandler(403)
def forbidden(_error):
    response = make_response(
        render_template(
            "error.html",
            title="Soukromý klip",
            code=403,
            message="Tento klip je soukromý. Presigned URL se nevydává.",
        ),
        403,
    )
    return no_store(response)


@app.errorhandler(404)
def not_found(_error):
    response = make_response(
        render_template(
            "error.html",
            title="Nenalezeno",
            code=404,
            message="Odkaz nebo routa neexistuje.",
        ),
        404,
    )
    return no_store(response)


@app.errorhandler(503)
def unavailable(_error):
    response = make_response(
        render_template(
            "error.html",
            title="R2 není dostupné",
            code=503,
            message="Chybí R2 konfigurace nebo se nepodařilo vygenerovat presigned URL.",
        ),
        503,
    )
    return no_store(response)


def startup_check():
    print("Clips:", list(CLIPS.keys()))
    print("Share links:", list(SHARE_LINKS.keys()))
    if not r2_configured():
        print("VAROVÁNÍ: R2 konfigurace chybí. Zkontroluj .env.")
        return
    try:
        head = s3_client.head_object(Bucket=R2_BUCKET, Key=VIDEO_KEY)
        print(
            f"R2 OK: {VIDEO_KEY} ({head.get('ContentLength')} B, "
            f"Content-Type={head.get('ContentType') or 'nenastaven'})"
        )
    except (BotoCoreError, ClientError) as exc:
        print(f"VAROVÁNÍ: R2 objekt nejde načíst: {exc}")
        return

    for clip_id, clip in CLIPS.items():
        key = clip["storage_key"]
        if key == VIDEO_KEY:
            continue
        try:
            s3_client.head_object(Bucket=R2_BUCKET, Key=key)
            print(f"R2 OK: {key} existuje")
        except ClientError as exc:
            if exc.response.get("Error", {}).get("Code") == "404":
                try:
                    s3_client.copy_object(
                        Bucket=R2_BUCKET,
                        Key=key,
                        CopySource={"Bucket": R2_BUCKET, "Key": VIDEO_KEY},
                        ContentType=clip["content_type"],
                        MetadataDirective="REPLACE",
                    )
                    print(f"R2 OK: zkopírováno {VIDEO_KEY} -> {key}")
                except (BotoCoreError, ClientError) as copy_exc:
                    print(f"VAROVÁNÍ: nepodařilo se vytvořit {key}: {copy_exc}")
            else:
                print(f"VAROVÁNÍ: nepodařilo se zkontrolovat {key}: {exc}")


if __name__ == "__main__":
    startup_check()
    app.run(host=HOST, port=PORT, debug=os.environ.get("FLASK_DEBUG", "1") == "1")
