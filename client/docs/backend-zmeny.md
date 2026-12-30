# Změny backendu pro desktop klienta

## Přehled: co je hotové a co zbývá

Zkontrolováno proti `backend/` 30. 12. 2026 (`main`, commit 22da6d2). Seřazeno podle důležitosti. Klient umí žít bez všeho, co zbývá, jen s omezením ve třetím sloupci.

| Co | Kde | Bez toho | Stav |
|---|---|---|---|
| Přihlášení klienta | `API.md`, „Přihlášení desktop klienta“ | nejde se přihlásit | hotovo |
| `voice` v `/api/autotag` | bod 8 | klient jen odhaduje podle tagů, jestli jsi byl ve voicu s někým | zbývá |
| Klip založit rovnou jako soukromý | bod 7 | soukromý klip je chvilku veřejný | zbývá |
| `web` a `name` v `/health` | bod 4 | adresa webu se hádá z adresy API, partu si každý pojmenuje sám | zbývá |
| `not_allowed` poslat i klientovi | bod 6 | kdo nemá přístup, uvidí to jen v prohlížeči a aplikace čeká 5 minut | zbývá, nejdřív ale klient |
| Party clip | `recorder.md`, část 6 | klávesa uloží jen vlastní pohled | zbývá, největší kus |
| Zvukové stopy pro diváka na webu | bod 5 | divák slyší mix od autora | zbývá, není nutné k vydání |

### Víc part najednou (multi-tenant)

**Backend kvůli tomu nepotřebuje nic nového.** Jedna parta = jeden samostatný Clipshare (vlastní server, databáze, úložiště, Discord bot i web). Instance o sobě nevědí a nic si neposílají. Spojuje je jen klient v počítači uživatele:
- ke každé partě je přihlášený zvlášť a její klíč posílá jen jí,
- u nového klipu se všech zeptá (`/api/autotag`), kde byl uživatel zrovna ve voicu, a klip pošle jen tam,
- tagy drží pro každou partu zvlášť, čísla tagů z jedné party v druhé nic neznamenají.

S víc partami jsou nejužitečnější body 4 (jméno a web) a `voice`. Podrobnosti jsou v `recorder.md`, část 11 a „Okno po pátém zkoušení“.

# Přihlášení (hotovo)

Klient se přihlašuje stejně jako web: v prohlížeči klikneš „Autorizovat“ na Discordu. Relace je úplně obyčejná (tabulka `sessions`, 72 h od posledního použití) a klient ji posílá jako cookie v hlavičce `Cookie: relace=<klíč>`. Backend tedy klienta od prohlížeče nerozlišuje.

Kód je v `backend/backend.py` (`read_desktop_state`, `/login`, `/callback`), popis v `API.md`.

## Průběh

1. Klient si pustí server na `127.0.0.1:<port>`, vymyslí náhodné heslo (16–64 znaků `A–Z a–z 0–9 _ -`) a otevře v prohlížeči `{API}/login?desktop=<port>&state=<heslo>`.
2. `/login` pošle Discordu `state=d.<port>.<heslo>`. Discord ho vrátí do `/callback` beze změny.
3. `/callback` udělá všechno jako pro web (Discord, whitelist, `users`, nová relace). Jen místo cookie a přesměrování na web vrátí stránku s formulářem, který se sám odešle (POST) na `http://127.0.0.1:<port>/callback` s poli `token` a `state`.
4. Klient přijme formulář, jen když `state` je jeho heslo. Klíč uloží a dál ho posílá jako cookie.

Klíč nikdy není v adrese, takže se neobjeví v historii prohlížeče (ani v její synchronizaci do Googlu / Microsoftu). Heslo kontroluje jen klient: brání tomu, aby mu cizí stránka podstrčila klíč k jinému účtu.

Web posílá vlastní `state` a kontroluje ho proti cookie `login_state`. Podle tvaru `d.<port>.<heslo>` backend pozná, že jde o klienta.

## Volitelně

- `uploaded_via`: `upload/start` by mohl přijmout pole `uploaded_via` (klient posílá `clipshare-client/<verze>`). Dnes je napevno `"N/A"`.

# Čeká na backend (Clipshare Next)

## 4. Adresa webu a jméno party v `/health`

`backend/health.py`, úspěšná odpověď:

```python
        return jsonify({"status": "ok", "web": config.SPA_PAGE_URL, "name": config.PARTY_NAME}), 200
```

`backend/config.py`, pod `SPA_PAGE_URL`:

```python
# PARTY_NAME: Name of the party, the desktop client shows it. Empty = the user names the party.
PARTY_NAME = os.environ.get("PARTY_NAME", "")
```

Do `.env` (a `.env.example`) přidat `PARTY_NAME=`. V `compose.yaml` přidat do `environment` backendu `PARTY_NAME: ${PARTY_NAME:-}`, jinak se do kontejneru nedostane.

- `web`: celá adresa stránky s klipy. Otevírá ji tlačítko „Klipy party“ v klientu. Klient se ptá při každém kliknutí a přijme jen `https://` (nebo `http://localhost` a `http://127.0.0.1`).
- `name`: jméno party. Když je prázdné, pojmenuje si ji uživatel.
- Dokud `web` chybí, klient z adresy API odebere `api.` a přidá `/spa.html`. To sedí na `api.clipshare.tech`, ale ne na partu, která má web a API na jiných adresách.
- `API.md` 13.1: doplnit obě pole.

## 5. Zvukové stopy (návrh)

Cíl: divák si u klipu ztiší hudbu a zesílí lidi na Discordu. Autor předem nastaví výchozí hlasitost a může stopu úplně vynechat. Co nahrává klient, je v `recorder.md`, část 4 (Zvuk).

**Proč zvláštní soubory:** Chrome, Edge a Discord (Chromium) neumí přepínat zvukové stopy uvnitř jednoho MP4, `audioTracks` v nich není (ověřeno ve WebView2). Video má proto dál jednu stopu, hotový mix, a stopy leží vedle něj jako samostatné `.m4a`. Starý přehrávač, share odkazy i náhled v Discordu fungují beze změny.

**Tabulka `clip_audio_tracks`**

| Sloupec | Typ | Popis |
|---|---|---|
| `id` | PK | |
| `clip_id` | FK na klip, `ON DELETE CASCADE` | |
| `kind` | `game`, `voice`, `mic`, `other` | hra, Discord, mikrofon, ostatní z počítače (hudba) |
| `storage_key` | text | `audio/<uuid>.m4a` |
| `volume` | smallint 0–200, výchozí 100 | výchozí hlasitost od autora v procentech |

Jedna stopa od každého druhu: `UNIQUE (clip_id, kind)`.

**Endpointy** (stopa má kolem 0,5 MB na 30 s, takže stačí jeden `PUT`, multipart není potřeba)

| Metoda | Cesta | Co dělá |
|---|---|---|
| `POST` | `/api/clip/audio` | Jen vlastník. Tělo `{ "public_id", "kind", "volume" }`, vrátí `{ "id", "url" }`, `url` je presigned `PUT` (`audio/mp4`). Stejný druh nahradí. |
| `PUT` | `/api/clip/audio?id=<id>` | Jen vlastník. `{ "volume" }` změní výchozí hlasitost. |
| `DELETE` | `/api/clip/audio?id=<id>` | Jen vlastník. Smaže řádek i soubor v R2. |

- `GET /api/clip/stream` a `GET /s/<token>/info` vrátí navíc `audio_tracks: [{ "id", "kind", "volume", "url" }]`. U soukromého klipu bez přihlášení prázdné, stejně jako `stream_url`.
- Smazání klipu musí smazat i soubory stop v R2 (`storage_key` přečíst před smazáním řádku).
- CORS v R2 musí pro web povolit `GET` na `audio/`, jinak je Web Audio nepřečte.

**Web:** posuvníky se ukážou, jen když klip stopy má. Dokud na ně divák nesáhne, hraje mix z videa. Pak se video ztlumí a hrají stopy (Web Audio, každá svůj `GainNode`), posun a pauza je drží u videa. Volbu diváka si pamatuje prohlížeč.

**Pozor na smazání stopy:** mix ve videu ji obsahuje dál. Vynechaná stopa proto musí zmizet už **při nahrání**: klient mix spočítá bez ní a nepošle ji. `DELETE` u hotového klipu sám o sobě zvuk z videa neodstraní, klip se musí nahrát znovu. Web to má u tlačítka říct, nebo ho neukazovat.

**Stav klienta 2026-12-20:** stopy umí nahrát do souboru v počítači a namixovat je (v nastavení „Oddělené zvukové stopy“, výchozí vypnuto kvůli paměti). Na server posílá jen hotový mix.

## 6. Odmítnuté přihlášení poslat i klientovi

Kdo není na whitelistu, skončí dnes na webu s `?error=not_allowed` a aplikace se to nedozví, čeká do konce limitu (5 minut). Stejně tak, když někdo přihlášení na Discordu zruší.

**Nasadit až po klientovi.** Klient pole `error` zatím nečte. Bez toho by člověk v prohlížeči místo srozumitelné hlášky na webu viděl jen „neplatná odpověď“ a aplikace by čekala dál.

Všechno v `backend/backend.py`. Pod `read_desktop_state` nová funkce:

```python
def desktop_page(desktop, fields):
    """Page with a form that sends itself to the desktop client on 127.0.0.1."""
    port, client_state = desktop
    inputs = ""
    for name, value in {**fields, "state": client_state}.items():
        inputs += f'<input type="hidden" name="{name}" value="{html.escape(value)}">'
    page = f"""<!doctype html><meta charset="utf-8"><title>Clipshare</title>
    <form method="post" action="http://127.0.0.1:{port}/callback">{inputs}
    <noscript><button>Pokračovat v aplikaci</button></noscript>
    </form>
    <script>document.forms[0].submit()</script>"""
    return page, 200, {"Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store", "Referrer-Policy": "no-referrer"}
```

V `callback()` nahradit všechno od `# On an error GET redirects…` po `# --- A)`. Klient se pozná dřív, aby `callback_error` věděl, komu chybu poslat:

```python
    # The desktop client is recognized by state, before the first error can happen.
    state = request.args.get("state", "")
    desktop = read_desktop_state(state) if request.method == "GET" else None

    # On an error GET redirects to the FE, POST returns a JSON error, the desktop client gets a form.
    def callback_error(error_code, status_code, **more):
        if request.method == "POST":
            return jsonify({"error": error_code}), status_code
        if desktop:
            return desktop_page(desktop, {"error": error_code, **more})
        return redirect(f"{config.SPA_PAGE_URL}?error={error_code}", code=302)

    if not code:
        return callback_error("missing_code", 400)

    # Check the secret from /login. The Activity (POST) doesn't go through /login, so it has none.
    # The desktop client checks its secret by itself.
    if request.method == "GET" and desktop is None:
        if state == "" or state != request.cookies.get("login_state"):
            return callback_error("invalid_state", 400)

```

U `not_allowed` přidat Discord ID, aplikace ho ukáže ke zkopírování pro admina:

```python
            return callback_error("not_allowed", 403, discord_uid=discord_user["id"])
```

A v části D celý blok `if desktop:` zkrátit na:

```python
    if desktop:
        return desktop_page(desktop, {"token": new_token})
```

`API.md`, „Přihlášení desktop klienta“: doplnit pole `error` a `discord_uid`.

## 7. Klip rovnou soukromý

`POST /api/upload/complete` zakládá klip vždycky s `can_be_public: true` a klient to mění až dalším voláním `/api/clip/edit`. Když mezi nimi spadne spojení, zůstane klip veřejný. Přidat do těla nepovinné `can_be_public` (bez něj jako dnes) a zapsat ho rovnou při založení. Klient ho posílá od verze 0.2.21. `API.md`: doplnit pole u `/api/upload/complete`.

V `complete_upload` v `backend/uploads.py` v `INSERT` místo `"can_be_public": True`:

```python
                    "can_be_public": data.get("can_be_public") is not False,
```

## 8. S kým byl autor ve voicu (`voice` v `/api/autotag`)

Podle toho klient pozná, jestli má klip poslat sám. Pravidlo a význam polí jsou v `recorder.md`, část 15 (Kdy se klip pošle sám). Bez pole klient hádá podle počtu lidí v tazích a plete se, když každý hraje něco jiného nebo když je autor ohlušený. Klient pole už umí číst, stačí ho začít posílat.

V `backend/autotag.py` nová funkce za `find_people` (vyzkoušená na vymyšlených úsecích, ne na serveru):

```python
def voice_summary(segments, author_uid):
    """Co měl autor s ostatními ve voicu společného (podle toho desktop klient posílá klipy sám)."""
    voice = {"with_others": False, "listening": False, "same_game": False}

    for seconds, users in segments:
        author = find_user(users, author_uid)
        if author is None:
            continue
        others = [
            u for u in users
            if u["discord_uid"] != author_uid and u["channel_id"] == author["channel_id"]
        ]
        if not others:
            continue

        voice["with_others"] = True
        if not author["deafened"]:
            voice["listening"] = True
        for game in author["games"]:
            if is_ignored_game(game):
                continue
            if any(same_game(game, g) for u in others for g in u["games"]):
                voice["same_game"] = True

    return voice
```

A na konci `autotag()`:

```python
    return jsonify({"tags": tags, "voice": voice_summary(segments, author_uid)}), 200
```

`API.md`: doplnit `voice` do odpovědi `/api/autotag`.
