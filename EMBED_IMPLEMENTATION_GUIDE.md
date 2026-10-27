# Implementace Discord embedů pro ClipShare – finální plán

Tento dokument popisuje finální návrh pro sdílení klipů na Discordu. Je psaný pro člověka, který s web vývojem začíná a konverzaci neviděl.

---

## 1. Co řešíme a jaké kompromisy jsme zvolili

Cílem je, aby uživatel mohl v Discordu nasdílet klip jako hezký embed s videem, který jde přehrát přímo v chatu.

### Problém

Discord si při prvním načtení share odkazu **zapamatuje finální URL videa**. Když mu dáš do `og:video` adresu svého backendu s `302 Redirect` na S3, Discord redirect následuje a uloží si presigned S3 odkaz. Ten po čase vyprší a přehrávání přestane fungovat.

### Ideální řešení, které nepoužijeme

Streamovat video přes vlastní backend (`/s/{token}/embed` vrací přímo byty). To by znamenalo, že veškerý video traffic jde přes tvůj server. **To jsme zavrhli kvůli zátěži.**

### Zvolený kompromis

- **Presigned S3 URL platí 7 dní** (to je hard limit S3 API).
- Share stránka generuje **čerstvou** presigned URL pokaždé, když ji někdo načte.
- Když chceš klip zrušit, **přejmenuješ S3 objekt** (zkopíruješ pod nový klíč a smažeš původní). Stará presigned URL okamžitě přestane fungovat.
- Po 7 dnech starý Discord embed přestane přehrávat video, ale share stránka v prohlížeči pořád funguje.

---

## 2. Databáze

### Tabulka `clips`

```sql
CREATE TABLE clips (
    id SERIAL PRIMARY KEY,
    owner_discord_uid TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT,
    storage_key TEXT NOT NULL,      -- cesta k videu v S3/R2, např. clips/abc123.mp4
    thumbnail_key TEXT,             -- cesta k náhledu
    content_type TEXT DEFAULT 'video/mp4',
    duration REAL,
    clipped_at TIMESTAMP WITH TIME ZONE,
    is_public BOOLEAN DEFAULT FALSE
);
```

### Tabulka `share_links`

```sql
CREATE TABLE share_links (
    token TEXT PRIMARY KEY,         -- náhodný řetězec, např. aY42JmKx
    clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

CREATE UNIQUE INDEX idx_share_links_clip_id ON share_links(clip_id);
```

### Proč jen jeden share link na klip?

V tomto návrhu má každý klip **maximálně jeden aktivní share link**. Když uživatel klikne „Copy link“:

1. Backend se podívá, jestli už pro klip existuje token.
2. Pokud ano, vrátí ho.
3. Pokud ne, vygeneruje nový unikátní token a uloží ho.

Pokud chceš více share linků na jeden klip, stačí odstranit unikátní index na `clip_id` a upravit logiku tak, aby vždy vytvářela nový token.

---

## 3. Generování share tokenu

```python
import secrets

def generate_share_token():
    """Vrátí náhodný token, který ještě není v DB."""
    while True:
        token = secrets.token_urlsafe(8)  # např. "aY42JmKx"
        # SELECT 1 FROM share_links WHERE token = %s
        if not db_share_link_exists(token):
            return token
```

Délka 8 znaků je bezpečná a dostatečně krátká na sdílení.

---

## 4. Endpointy

### 4.1 Vytvoření / získání share linku

```python
@app.post("/api/clips/<int:clip_id>/share")
def create_share_link(clip_id):
    clip = db.get_clip(clip_id)
    if clip is None:
        abort(404)

    existing = db.get_share_link_by_clip_id(clip_id)
    if existing:
        token = existing["token"]
    else:
        token = generate_share_token()
        db.insert_share_link(token, clip_id)

    share_url = f"{PUBLIC_BASE_URL}/s/{token}"
    return jsonify({"ok": True, "share_url": share_url, "token": token})
```

### 4.2 Share stránka `/s/{token}`

Toto je stránka, kterou Discord čte.

```python
@app.get("/s/<token>")
def share_page(token):
    link = db.get_share_link(token)
    if link is None:
        return render_template("share_not_found.html"), 404

    clip = db.get_clip(link["clip_id"])
    if clip is None:
        return render_template("share_not_found.html"), 404

    component_json = build_component_embed_json(token, clip)

    return render_template(
        "share.html",
        clip=clip,
        token=token,
        component_embed_json=component_json,
    )
```

### 4.3 Embed endpoint `/s/{token}/embed`

Vrací `302 Redirect` na čerstvou presigned URL, pokud je klip veřejný.

```python
@app.get("/s/<token>/embed")
def share_embed(token):
    link = db.get_share_link(token)
    if link is None:
        abort(404)

    clip = db.get_clip(link["clip_id"])
    if clip is None or not clip["is_public"]:
        abort(403)

    presigned = generate_presigned_url(clip["storage_key"])
    response = redirect(presigned, code=302)
    response.headers["Cache-Control"] = "no-store, max-age=0"
    return response
```

### 4.4 Přepnutí viditelnosti

```python
@app.post("/api/clips/<int:clip_id>/visibility")
def set_clip_visibility(clip_id):
    clip = db.get_clip(clip_id)
    if clip is None:
        abort(404)

    new_is_public = request.json.get("is_public")
    making_private = clip.get("is_public", False) and not new_is_public

    clip["is_public"] = bool(new_is_public)
    db.update_clip_visibility(clip_id, clip["is_public"])

    if making_private:
        # Přejmenuj S3 objekt, aby se zrušily všechny staré presigned URL
        # Share link NESMAŽEJ - musí zůstat funkční
        new_key = rename_s3_object_for_clip(clip)
        db.update_clip_storage_key(clip_id, new_key)

    return jsonify({"ok": True})
```

**Důležité:** Při přepnutí na soukromý **nesmaž `share_links`**. Link zůstává. S3 objekt se přejmenuje (copy + delete), čímž staré presigned URL přestanou fungovat pro jakýkoliv další request. `/s/{token}` ukazuje stav "Tento klip je soukromý" (200 OK). `/s/{token}/embed` vrací `403`. Staré presigned URL v Discord cache/bufferu mohou ještě chvíli fungovat, ale jakmile klient udělá další range request, dostane `404`.

### 4.5 Přejmenování S3 objektu

```python
def rename_s3_object(old_key):
    """Zkopíruje objekt pod nový klíč a smaže původní."""
    suffix = secrets.token_hex(4)  # např. "a3f7b2c1"

    if "/" in old_key:
        prefix, name = old_key.rsplit("/", 1)
        new_key = f"{prefix}/{suffix}_{name}"
    else:
        new_key = f"{suffix}_{old_key}"

    s3.copy_object(
        Bucket=S3_BUCKET,
        Key=new_key,
        CopySource={"Bucket": S3_BUCKET, "Key": old_key},
        ContentType="video/mp4",
        MetadataDirective="REPLACE",
    )

    s3.delete_object(Bucket=S3_BUCKET, Key=old_key)
    return new_key
```

Důležité: pokud `copy_object` selže, **nesmíš** volat `delete_object`. Jinak přijdeš o video.

### 4.6 Generování presigned URL

```python
def generate_presigned_url(storage_key):
    return s3.generate_presigned_url(
        "get_object",
        Params={
            "Bucket": S3_BUCKET,
            "Key": storage_key,
            "ResponseContentType": "video/mp4",
            "ResponseContentDisposition": "inline",
        },
        ExpiresIn=604800,  # 7 dní
    )
```

---

## 5. HTML šablona share stránky

Soubor `templates/share.html`:

```html
<!DOCTYPE html>
<html lang="cs">
<head>
  <meta charset="utf-8">
  <title>{{ clip.title }}</title>

  <meta property="og:title" content="{{ clip.title }}">
  <meta property="og:description" content="{{ clip.description }}">
  <meta property="og:image" content="{{ thumbnail_url }}">
  <meta property="og:url" content="{{ share_url }}">

  {% if clip.is_public %}
  <meta property="og:type" content="video.other">
  <meta property="og:video" content="{{ embed_url }}">
  <meta property="og:video:type" content="video/mp4">
  {% endif %}

  <script id="discord:component-embed" type="application/json">
  {{ component_embed_json|safe }}
  </script>

  <script>
    window.setTimeout(function () {
      window.location.replace("{{ spa_redirect_url }}");
    }, 2000);
  </script>
</head>
<body>
  <h1>{{ clip.title }}</h1>
  <p>{{ clip.description }}</p>
</body>
</html>
```

Proměnné, které do šablony předáš:

- `clip` – objekt klipu z DB
- `share_url` – `https://api.clipshare.tech/s/{token}`
- `embed_url` – `https://api.clipshare.tech/s/{token}/embed`
- `thumbnail_url` – URL náhledu
- `spa_redirect_url` – adresa tvé SPA
- `component_embed_json` – JSON string pro Discord Component Embed

---

## 6. Discord Component Embed JSON

Toto je obsah `<script id="discord:component-embed">`.

### Veřejný klip

```json
{
  "component": {
    "type": 17,
    "accent_color": 10181046,
    "components": [
      {
        "type": 10,
        "content": "# **Richard moment**\nPopis klipu...\n\n`Klipnuto 15.1.26 v 17:04`"
      },
      {
        "type": 12,
        "items": [
          {
            "media": {
              "url": "https://r2-presigned-url/clip.mp4"
            }
          }
        ]
      },
      {
        "type": 1,
        "components": [
          {
            "type": 2,
            "style": 5,
            "label": "Otevřít ClipShare",
            "url": "https://api.clipshare.tech/s/aY42JmKx"
          }
        ]
      }
    ]
  }
}
```

### Soukromý klip

Stejná struktura, ale:

- `accent_color` použiješ červenou (např. `15680580`).
- V Media Gallery dáš placeholder obrázek místo videa.
- V textu napíšeš, že klip je soukromý.

### Formát data

```python
def format_clipped_at(dt):
    return f"{dt.day}.{dt.month}.{dt.year % 100} v {dt.hour:02d}:{dt.minute:02d}"
```

Příklad: `15.1.26 v 17:04`.

### Builder v Pythonu

```python
import json

def build_component_embed_json(token, clip):
    share_url = f"{PUBLIC_BASE_URL}/s/{token}"
    clipped = format_clipped_at(clip["clipped_at"])
    content = f"# **{clip['title']}**\n{clip['description']}\n\n`Klipnuto {clipped}`"

    if clip["is_public"]:
        media_url = generate_presigned_url(clip["storage_key"])
        accent = EMBED_ACCENT_COLOR_PUBLIC
    else:
        media_url = thumbnail_url
        accent = EMBED_ACCENT_COLOR_PRIVATE

    payload = {
        "component": {
            "type": 17,
            "accent_color": accent,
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
                            "url": share_url,
                        }
                    ],
                },
            ],
        }
    }
    return json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
```

---

## 7. Kompletní tok

```
Uživatel v SPA klikne „Copy link“
        │
        ▼
POST /api/clips/123/share
        │
        ├─ Najde existující token pro clip_id 123
        │  └─ pokud existuje, vrátí ho
        │
        └─ Jinak vygeneruje nový token a uloží do share_links
        │
        ▼
Vrátí https://api.clipshare.tech/s/aY42JmKx
        │
        ▼
Uživatel vloží do Discordu a pošle
        │
        ▼
Discord bot otevře /s/aY42JmKx
        │
        ├─ Najde token v DB
        ├─ Zjistí, že klip je public
        ├─ Vygeneruje čerstvou presigned S3 URL
        └─ Vrátí HTML s Component Embed JSON + OG fallback
        │
        ▼
Discord zobrazí embed s videem
        │
        ▼
Uživatel klikne na play
        │
        ├─ Discord použije URL z Component Embed (presigned S3 URL)
        └─ Nebo fallback og:video URL /s/aY42JmKx/embed
        │
        ▼
Video se přehraje z S3
```

### Když chceš klip nastavit jako soukromý

```
Uživatel nastaví klip jako soukromý
        │
        ▼
POST /api/clips/123/visibility  {"is_public": false}
        │
        ├─ Nastaví clips.is_public = false
        └─ Přejmenuje S3 objekt (copy + delete) -> staré presigned URL nefungují pro nové requesty
        │
        ▼
Share link zůstává v DB (token funguje)
GET /s/{token} -> zobrazí stránku "Tento klip je soukromý" (200 OK)
GET /s/{token}/embed -> 403 (Discord nezíská novou presigned URL)
Stará presigned URL v Discord cache/bufferu může ještě chvíli fungovat, ale jakmile udělá další range request, dostane 404
```

---

## 8. Omezení a caching

- **Discord si zapamatuje S3 URL.** Pokud už má stažený buffer videa, může ho ještě desítky sekund až minuty přehrávat, než udělá další range request. Jakmile udělá nový request na starou presigned URL, dostane 404. Tohle nelze obejít.
- **Presigned URL platí 7 dní.** Po té době starý Discord embed přestane přehrávat video. Share stránka v prohlížeči pořád funguje.
- **Přepnutí na soukromý neodstraní share link.** Link zůstane, stránka ukáže stav soukromý, embed endpoint vrací 403.
- **Thumbnaily.** V produkci budou přes presigned URL. Při změně thumbnailu stačí přepsat objekt pod stejným klíčem (staré presigned URL pak vrací nový obsah). Při nutnosti lze klíč změnit, ale revokace není kritická. Discord je stejně cachuje.

---

## 9. Testování

1. Spusť backend s veřejným tunelem (cloudflared / ngrok).
2. Nastav `PUBLIC_BASE_URL` na tunel.
3. V SPA zavolej `POST /api/clips/<id>/share` a zkopíruj odkaz.
4. Vlož odkaz do Discordu.
5. Použij Discord Embed Debugger: https://discord.com/developers/embeds
6. Ověř:
   - veřejný klip zobrazí video,
   - soukromý klip nezobrazí video,
   - po přepnutí na soukromý starý odkaz přestane fungovat.

---

## 10. Migrace na jiné S3 úložiště

Pokud kód používá obecný S3 klient (boto3 s proměnnými `endpoint`, `bucket`, `access_key`, `secret_key`), migrace je jen:

1. Zkopírovat obsah bucketu.
2. Změnit proměnné prostředí na nový endpoint a credentials.

Není potřeba měnit kód. To platí pro R2, MinIO i AWS S3.

---

## 11. Testovací projekt `embed_test/`

V adresáři `embed_test/` najdeš funkční Flask aplikaci, která celý návrh implementuje. Můžeš ji použít jako referenci.

### Spuštění

```bash
embed_test/.venv/bin/python embed_test/app.py
```

Proměnné prostředí (volitelné):

```bash
PUBLIC_BASE_URL="https://tvuj-tunel.trycloudflare.com"
SPA_REDIRECT_URL="https://clipshare.tech/#/clip/{clip_id}"
EMBED_PRESIGN_TTL="604800"
EMBED_ACCENT_COLOR_PUBLIC="10181046"
EMBED_ACCENT_COLOR_PRIVATE="15680580"
```

---

## 12. Shrnutí rozhodnutí

| Aspekt | Rozhodnutí |
|---|---|
| Inline přehrávání | Ano, přes presigned S3 URL |
| Doba platnosti videa v embedu | Max 7 dní |
| Revokace | Blokace přes `is_public` + 403 z embed endpointu. Share link zůstává. V nouzi lze regenerovat token. |
| Zátěž backendu | Minimální – pouze share stránka a embed redirect |
| Počet share linků na klip | Jeden (lze rozšířit) |
| Přenositelnost | Generic S3 API – funguje na R2, MinIO, AWS |
| Thumbnails | V produkci přes presigned URL; při změně lze přepsat pod stejným klíčem nebo změnit klíč |

Tento návrh je kompromis mezi bezpečností, jednoduchostí a zátěží infrastruktury.
