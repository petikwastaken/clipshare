# Změny backendu pro desktop klienta

Klient se přihlašuje přes Discord v prohlížeči a pak posílá klíč v hlavičce `Authorization: Bearer <klíč>`. Klíč je obyčejná relace v tabulce `sessions`, jen s příznakem `desktop` a s platností 14 dní (prodlužuje se při každém použití). Zrušit ji jde jako každou jinou relaci (`/api/user/logouteverywhere`).

Redirect URI v Discord Developer Portalu se nemění, všechno jde přes stávající `/callback`.

## Průběh

1. Klient otevře v prohlížeči `{API}/login?desktop=<port>&state=<náhodný řetězec>` a na `127.0.0.1:<port>` čeká na odpověď.
2. `/login` předá Discordu `state=d.<port>.<řetězec>`. Discord ho vrátí do `/callback` beze změny.
3. `/callback` (GET) se `state` začínajícím `d.` nevytvoří relaci ani cookie. Uloží jednorázový kód (platí 60 s) a přesměruje na `http://127.0.0.1:<port>/callback?code=<kód>&state=<řetězec>`.
4. Klient pošle `POST /api/desktop/exchange` `{"code": "<kód>"}` a dostane `{"token": "<klíč>"}`. Kód jde použít jen jednou. Klíč nikdy neprojde adresou v prohlížeči.

## 1. Databáze

Nová migrace `deploy/migrations/2026-12-04_desktop.sql` (a totéž do `deploy/initdb/schema.sql`):

```sql
ALTER TABLE sessions ADD COLUMN desktop boolean NOT NULL DEFAULT false;

CREATE TABLE desktop_login_codes (
    code_hash   text PRIMARY KEY,
    discord_uid text NOT NULL,
    expires_at  timestamptz NOT NULL
);
```

## 2. `backend/config.py`

Pod `SESSION_DELKA_HODIN = 24`:

```python
# Relace desktop klienta (Authorization: Bearer). Prodlužuje se při každém použití.
DESKTOP_SESSION_DNY = 14
```

## 3. `backend/auth_helpers.py`

Nová funkce (nad `login_required`). Vrací klíč relace z cookie, nebo z hlavičky Bearer:

```python
def session_token():
    """Klíč relace: cookie `relace` (web) nebo `Authorization: Bearer` (desktop klient)."""
    header = request.headers.get("Authorization", "")
    if header.startswith("Bearer "):
        return header.removeprefix("Bearer ").strip() or None
    return request.cookies.get("relace")
```

V `login_required`:

- `client_token = request.cookies.get("relace")` → `client_token = session_token()`
- Prodloužení podle typu relace. Řádek `new_expires = …` smaž a v `if user:` po kontrole expirace spočítej:

```python
                if user["desktop"]:
                    new_expires = datetime.now(timezone.utc) + timedelta(days=config.DESKTOP_SESSION_DNY)
                else:
                    new_expires = datetime.now(timezone.utc) + timedelta(hours=config.SESSION_DELKA_HODIN)
```

- Bearer smí jen desktop relace (webová cookie nejde poslat jako Bearer a naopak). Hned za `if user:`:

```python
                is_bearer = request.headers.get("Authorization", "").startswith("Bearer ")
                if bool(user["desktop"]) != is_bearer:
                    termination = True
```

  a zbytek větve (kontrola expirace a `UPDATE sessions …`) dej do `if not termination:`.

## 4. Ostatní místa, která čtou cookie přímo

Všude `request.cookies.get("relace")` → `session_token()` (a přidat `from auth_helpers import session_token`, kde ještě není import):

- `backend/backend.py:55` (logout)
- `backend/clips.py:283`
- `backend/shares.py:95`
- `backend/uploads.py:108`
- `backend/users.py:20`, `:83`, `:146`, `:214`

## 5. `backend/backend.py`: `/login`

Za sestavení `params`:

```python
    # Desktop klient: ?desktop=<port>&state=<řetězec>. Discord vrátí state do /callback.
    desktop_port = request.args.get("desktop", "")
    desktop_state = request.args.get("state", "")
    if desktop_port.isdigit() and 1024 <= int(desktop_port) <= 65535 \
            and re.fullmatch(r"[A-Za-z0-9_-]{16,64}", desktop_state):
        params["state"] = f"d.{desktop_port}.{desktop_state}"
```

(`import re` nahoru, pokud chybí.)

## 6. `backend/backend.py`: `/callback`

Za blok, který zapíše uživatele do `users` (`INSERT INTO users … ON CONFLICT`), a před `# --- C) Vygenerování tokenu`:

```python
    # Desktop klient: žádná cookie, jen jednorázový kód na 127.0.0.1.
    state = request.args.get("state", "") if request.method == "GET" else ""
    if state.startswith("d."):
        _, port, client_state = state.split(".", 2)
        code = secrets.token_urlsafe(32)
        with config.pool.connection() as c:
            c.execute("DELETE FROM desktop_login_codes WHERE expires_at < now()")
            c.execute(
                "INSERT INTO desktop_login_codes (code_hash, discord_uid, expires_at) VALUES (%s, %s, now() + interval '60 seconds')",
                (hashlib.sha256(code.encode("utf-8")).hexdigest(), discord_user["id"]),
            )
        return redirect(f"http://127.0.0.1:{int(port)}/callback?code={code}&state={client_state}", code=302)
```

Port i `client_state` už prošly kontrolou v `/login`. Kdo by si `state` podvrhl, pošle kód jen na vlastní počítač.

Chyby v `callback_error` (třeba `not_allowed`) zůstávají: uživatel skončí na webu s hláškou a klient po 5 minutách čekání to vzdá.

## 7. Nový endpoint `POST /api/desktop/exchange`

Bez `login_required` (kód je sám přihlášením). Do `backend/backend.py`:

```python
@app.route("/api/desktop/exchange", methods=["POST"])
def desktop_exchange():
    data = request.get_json(silent=True) or {}
    code = data.get("code")
    if not isinstance(code, str) or not code:
        return jsonify({"error": "missing_code"}), 400
    code_hash = hashlib.sha256(code.encode("utf-8")).hexdigest()
    with config.pool.connection() as c:
        row = c.execute(
            "DELETE FROM desktop_login_codes WHERE code_hash = %s AND expires_at > now() RETURNING discord_uid",
            (code_hash,),
        ).fetchone()
        if not row:
            return jsonify({"error": "invalid_code"}), 400
        token = secrets.token_urlsafe(32)
        now = datetime.now(timezone.utc)
        c.execute(
            "INSERT INTO sessions (discord_uid, token_hash, created_at, expires_at, last_used_at, ip_address, user_agent, desktop) VALUES (%s, %s, %s, %s, %s, %s, %s, true)",
            (
                row["discord_uid"],
                hashlib.sha256(token.encode("utf-8")).hexdigest(),
                now,
                now + timedelta(days=config.DESKTOP_SESSION_DNY),
                now,
                request.remote_addr,
                request.headers.get("User-Agent"),
            ),
        )
    return jsonify({"token": token})
```

## 8. `API.md`

- 4.3: `/api/*` přijímá i `Authorization: Bearer <klíč>` desktop relace.
- 5.1: řádek `POST /api/desktop/exchange` (bez auth).
- Nová kapitola „Desktop klient“ s průběhem z této stránky.

## Volitelně

- `uploaded_via`: `upload/start` by mohl přijmout pole `uploaded_via` (klient posílá `clipshare-client/<verze>`). Dnes je napevno `"N/A"`.
- `/api/autotag` by mohl vracet `"in_voice": true/false`. Klient to dnes pozná podle neprázdných tagů (autor je v nich vždy, když byl ve voicu).
