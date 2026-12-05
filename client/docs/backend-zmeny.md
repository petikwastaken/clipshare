# Změny backendu pro desktop klienta

Klient se přihlašuje stejně jako web: v prohlížeči klikneš „Autorizovat“ na Discordu. Relace je úplně obyčejná (tabulka `sessions`, 24 h od posledního použití) a klient ji posílá jako cookie v hlavičce `Cookie: relace=<klíč>`. Backend tedy klienta od prohlížeče nerozlišuje.

Mění se jen `/login` a `/callback` v `backend/backend.py`. Žádná migrace DB, žádný nový endpoint, ostatní místa (`request.cookies.get("relace")`) zůstávají. Redirect URI v Discord Developer Portalu se nemění.

## Průběh

1. Klient si pustí server na `127.0.0.1:<port>`, vymyslí náhodné heslo (16–64 znaků `A–Z a–z 0–9 _ -`) a otevře v prohlížeči `{API}/login?desktop=<port>&state=<heslo>`.
2. `/login` pošle Discordu `state=d.<port>.<heslo>`. Discord ho vrátí do `/callback` beze změny.
3. `/callback` udělá všechno jako pro web (Discord, whitelist, `users`, nová relace). Jen místo cookie a přesměrování na web vrátí stránku s formulářem, který se sám odešle (POST) na `http://127.0.0.1:<port>/callback` s poli `token` a `state`.
4. Klient přijme formulář, jen když `state` je jeho heslo. Klíč uloží a dál ho posílá jako cookie.

Klíč nikdy není v adrese, takže se neobjeví v historii prohlížeče (ani v její synchronizaci do Googlu / Microsoftu). Heslo kontroluje jen klient: brání tomu, aby mu cizí stránka podstrčila klíč k jinému účtu.

Web dnes `state` neposílá. Bez `state` (nebo s jiným tvarem) se `/login` i `/callback` chovají přesně jako teď.

## 1. `/login`

Nahoru k importům:

```python
import html
import re
```

Pod importy:

```python
# Desktop klient: port jeho serveru na 127.0.0.1 a jeho náhodné heslo (viz /login a /callback).
DESKTOP_STATE = re.compile(r"d\.(\d{4,5})\.([A-Za-z0-9_-]{16,64})")
```

V `login()` za slovník `params`, před `prepared_request`:

```python
    # Desktop klient: ?desktop=<port>&state=<heslo>. Discord vrátí state do /callback beze změny.
    desktop_state = f"d.{request.args.get('desktop', '')}.{request.args.get('state', '')}"
    if DESKTOP_STATE.fullmatch(desktop_state):
        params["state"] = desktop_state
```

## 2. `/callback`

V části `# --- D)`, hned na začátek (před `if request.method == "POST":`):

```python
    # Desktop klient: žádná cookie, klíč dostane klient formulářem na 127.0.0.1.
    desktop = DESKTOP_STATE.fullmatch(request.args.get("state", "")) if request.method == "GET" else None
    if desktop and 1024 <= int(desktop.group(1)) <= 65535:
        port, client_state = int(desktop.group(1)), desktop.group(2)
        page = f"""<!doctype html><meta charset="utf-8"><title>Clipshare</title>
<form method="post" action="http://127.0.0.1:{port}/callback">
<input type="hidden" name="token" value="{html.escape(new_token)}">
<input type="hidden" name="state" value="{html.escape(client_state)}">
<noscript><button>Dokončit přihlášení v aplikaci</button></noscript>
</form>
<script>document.forms[0].submit()</script>"""
        return page, 200, {"Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store", "Referrer-Policy": "no-referrer"}
```

`state` se tu kontroluje znovu, protože do `/callback` může kdokoli poslat vlastní adresu. Port a heslo projdou jen ve tvaru z `/login`.

Chyby (`not_allowed`, `token_exchange`…) zůstávají beze změny: uživatel skončí na webu s hláškou a klient po 5 minutách čekání ohlásí, že se přihlášení nepovedlo.

## 3. `API.md`

- 5.1 / přihlášení: `/login` přijímá volitelně `?desktop=<port>&state=<heslo>` (desktop klient).
- Krátká kapitola „Desktop klient“ s průběhem z této stránky.

## Volitelně

- `uploaded_via`: `upload/start` by mohl přijmout pole `uploaded_via` (klient posílá `clipshare-client/<verze>`). Dnes je napevno `"N/A"`.
- `/api/autotag` by mohl vracet `"in_voice": true/false`. Klient to dnes pozná podle neprázdných tagů (autor je v nich vždy, když byl ve voicu).
