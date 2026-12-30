# ClipShare API – kompletní plán pro frontend

> Tento dokument je zdroj pravdy pro frontend. Popisuje všechny existující endpointy, auth, cookies, datové typy, chybové stavy a doporučené flow.
>
> Backend je Flask aplikace rozdělená do blueprintů (`backend.py`, `users.py`, `clips.py`, `megasearch.py`, `moments.py`, `uploads.py`, `tags.py`, `shares.py`, `thumbnails.py`, `health.py`, `autotag.py`, `bot.py`). Konfigurace (env proměnné, DB pool, R2 klient) je v `config.py`. Frontend je statická SPA v `frontend/spa.html`.
> API nemá verzování (`/v1`), cesty jsou přímo v rootu.

---

## Obsah

1. [Rychlý start pro frontend](#1-rychlý-start-pro-frontend)
2. [Základní URL a prostředí](#2-základní-url-a-prostředí)
3. [Konvence, datové typy a identifikátory](#3-konvence-datové-typy-a-identifikátory)
4. [Autentizace, session a cookies](#4-autentizace-session-a-cookies)
5. [Přehled všech endpointů](#5-přehled-všech-endpointů)
6. [Uživatelé](#6-uživatelé)
7. [Klipy – čtení a stream](#7-klipy--čtení-a-stream)
8. [Nahrávání klipů – multipart upload](#8-nahrávání-klipů--multipart-upload)
9. [Úprava a mazání klipů](#9-úprava-a-mazání-klipů)
10. [Tagy](#10-tagy)
11. [Share a embed flow](#11-share-a-embed-flow)
12. [Thumbnaily](#12-thumbnaily)
13. [Health](#13-health)
14. [Chybové stavy a doporučené chování FE](#14-chybové-stavy-a-doporučené-chování-fe)
15. [Mapování obrazovek na endpointy](#15-mapování-obrazovek-na-endpointy)
16. [Příklady volání – curl a fetch](#16-příklady-volání--curl-a-fetch)
17. [Databázové předpoklady a env proměnné](#17-databázové-předpoklady-a-env-proměnné)
18. [Co backend nedělá a známá omezení](#18-co-backend-nedělá-a-známá-omezení)
19. [Checklist pro frontend agenta](#19-checklist-pro-frontend-agenta)
20. [Discord bot a auto-tagging](#20-discord-bot-a-auto-tagging)
21. [Multi-POV (momenty)](#21-multi-pov-momenty)

---

## 1. Rychlý start pro frontend

### 1.1 Co musí frontend dělat

1. Při načtení stránky zavolat `GET /api/me` s cookies.
2. Pokud vrátí `401` → uživatel není přihlášený, zobrazit login.
3. Pokud vrátí `200` → uložit `user` do stavu a zobrazit appku.
4. Všechna API volání posílat s `credentials: "include"`.
5. Neposílat žádný `Authorization` header. Autentizace je pouze cookie `relace`.
6. Login řešit navigací na `GET /login`, ne přes `fetch`.
7. Po úspěšném loginu backend přesměruje na `SPA_PAGE_URL` (`{SPA_REDIRECT_URL}/spa.html`); FE si znovu zavolá `/api/me`.
8. Chyby z `GET /callback` přijdou jako query param `?error=...` na `SPA_PAGE_URL`; `POST /callback` vrací JSON chybu.
9. `POST /callback` je určený pro Discord Activity a bere `{ "code": "..." }`.

### 1.2 Minimální auth kontrola

```js
const API_BASE_URL = "https://api.clipshare.tech";

async function getMe() {
  const res = await fetch(`${API_BASE_URL}/api/me`, {
    credentials: "include",
  });

  if (res.status === 401) {
    return null;
  }

  if (!res.ok) {
    throw new Error(`Chyba /api/me: ${res.status}`);
  }

  const data = await res.json();
  return data.user;
}
```

### 1.3 Minimální API helper

```js
async function api(path, options = {}) {
  const res = await fetch(`${API_BASE_URL}${path}`, {
    credentials: "include",
    ...options,
    headers: {
      // U FormData nastaví Content-Type (i s boundary) prohlížeč sám.
      ...(options.body instanceof FormData ? {} : { "Content-Type": "application/json" }),
      ...(options.headers || {}),
    },
  });

  const text = await res.text();
  let data = null;

  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = null;
  }

  if (!res.ok) {
    const error = new Error(data?.error || `HTTP ${res.status}`);
    error.status = res.status;
    error.data = data;
    throw error;
  }

  return data;
}
```

> Pro upload souborů přímo do R2 tento helper nepoužívej. Tam se posílá raw binární tělo bez cookies a bez `Content-Type: application/json`.

---

## 2. Základní URL a prostředí

### 2.1 URL pojmy

| Proměnná | Význam | Příklad |
|---|---|---|
| `API_BASE_URL` | Origin backendu, kam FE posílá API volání | `https://api.clipshare.tech` |
| `SPA_BASE_URL` | Origin frontendu/SPA | `https://clipshare.tech` |
| `PUBLIC_BASE_URL` | Veřejný origin backendu, používá se pro share odkazy a média | `https://api.clipshare.tech` |
| `FRONTEND_URL` | Origin frontendu pro CORS | `https://clipshare.tech` |
| `SPA_REDIRECT_URL` | Základ pro `SPA_PAGE_URL`, 404 stránku a placeholder obrázky | `https://clipshare.tech` |
| `REDIRECT_URI` | URL, kterou Discord volá po schválení loginu | `https://api.clipshare.tech/callback` |

### 2.2 Prostředí a `.env`

Příklad produkčního `.env`:

```env
PUBLIC_BASE_URL=https://api.clipshare.tech
SPA_REDIRECT_URL=https://clipshare.tech
FRONTEND_URL=https://clipshare.tech
REDIRECT_URI=https://api.clipshare.tech/callback
```

> `REDIRECT_URI` musí vždy mířit na backendový `/callback`, ne na frontend. Lokálně použij např. `https://127.0.0.1:5000/callback`, nebo proxy, která `/callback` přeposílá na backend.

### 2.3 CORS

Backend povoluje credentials pouze z těchto originů:

```text
FRONTEND_URL
https://127.0.0.1:8080
https://localhost:8080
http://127.0.0.1:8080
http://localhost:8080
```

`FRONTEND_URL` je v produkčním `.env` nastaven na `https://clipshare.tech`.

Pokud FE poběží na jiném originu, musí se přidat do `ALLOWED_CORS_ORIGINS` v `config.py`. CORS s credentials nejde kombinovat s `*`.

---

## 3. Konvence, datové typy a identifikátory

### 3.1 Identifikátory

| Název | Typ | Význam |
|---|---|---|
| `discord_uid` | string | Discord user ID. V JSONu vždy string. |
| `public_id` | string (UUID) | Veřejné ID klipu. Používá se v `/api/clip/*`. |
| `token` | string | Náhodný share token. Není to `public_id`. |
| `id` u tagu | number | Celé číslo z databáze. |
| `uploadId` | string | S3/R2 multipart upload ID. |
| `key` | string | S3/R2 object key. |
| `ETag` | string | Hodnota z response headeru při uploadu části. |

### 3.2 Discord `username` vs `global_name`

V Discord API je to přesně takto:

| Pole | Význam | Příklad |
|---|---|---|
| `username` | Unikátní Discord handle. Používá se pro `@mention`, nemá mezery. | `petik` |
| `global_name` | Zobrazované jméno (display name). Může obsahovat mezery, diakritiku a emoji. V Discord API i v DB může být `null`. | `Petík 🎮` |

Pro FE platí:

- jako hlavní jméno zobrazuj `global_name || username`,
- jako handle zobrazuj `@username`,
- `global_name` nikdy nepoužívej jako unikátní identifikátor,
- unikátní identifikátor je `discord_uid`.

### 3.3 Datové typy

| Pole | Typ | Poznámka |
|---|---|---|
| `duration` | number | Délka v sekundách, může být desetinná. |
| `start_time` | number | Začátek v sekundách. |
| `end_time` | number | Konec v sekundách. |
| `can_be_public` | boolean | `true` = veřejný klip. |
| `status` | string | `uploaded`, `ready`, případně jiný stav z DB. |
| `clipped_at` | string \| null | Datum/čas. Formát závisí na endpointu, viz níže. |
| `uploaded_at` | string \| null | Datum/čas. Formát závisí na endpointu, viz níže. |
| `tags` | array | Pole tag objektů. |
| `thumbnail_url` | string | Přímo použitelná URL obrázku. |

### 3.4 Formát datumů

- `/api/clips/search` vrací `clipped_at` a `uploaded_at` jako **ISO 8601** string, např. `2026-11-04T18:12:30.123456+00:00`.
- `/s/<token>/info` vrací `clipped_at` jako **ISO 8601** string.
- `/api/clip/info` vrací `clipped_at` a `uploaded_at` taky jako **ISO 8601** string.

### 3.5 Časová zóna

Všechny časy jsou v UTC. Datumy ve filtrech `/api/clips/search` (`clipped_from` apod.) musí obsahovat časovou zónu.

### 3.6 Chybový formát

Chyba je JSON s kódem v `error`. Frontend kód překládá přes `js/lang/` (`api.err.<kód>`), případně má endpoint vlastní texty (`up.err.code.*`, `thumb.err.code.*`, `autotag.error.*`):

```json
{
  "error": "tag_exists"
}
```

Výjimka je auth middleware, který vrací:

```json
{
  "authenticated": false
}
```

a zároveň smaže cookie `relace`.

Obecné kódy (kódy uploadu, náhledů, auto-taggingu a momentů jsou u jejich endpointů):

| Kód | HTTP | Význam |
|---|---|---|
| `admin_only` | `403` | Smí to jen admin. |
| `cannot_ban_admin` | `403` | Admina nejde zabanovat. |
| `clip_changed` | `409` | Klip mezitím zmizel nebo změnil vlastníka. |
| `clip_not_found` | `404` | Klip neexistuje. |
| `delete_incomplete` | `500` | Soubory klipu jsou smazané, záznam v DB ne. |
| `internal_error` | `500` | Jiná chyba serveru. Podrobnosti jsou jen v logu backendu. |
| `invalid_category` | `400` | Chybí nebo je neplatná kategorie tagu. |
| `invalid_color` | `400` | Chybí barva tagu nebo není ve formátu `#RRGGBB`. |
| `invalid_discord_uid` | `400` | `discord_uid` chybí nebo není číselné Discord ID. |
| `invalid_external_id` | `400` | Chybí nebo je neplatné `external_id`. |
| `invalid_json` | `400` | Bot: tělo není JSON objekt. |
| `invalid_label` | `400` | Chybí název tagu. |
| `invalid_link_id` | `400` | Chybí nebo je neplatné `id` propojení. |
| `invalid_link_kind` | `400` | Neznámý `kind` propojení. |
| `invalid_members` | `400` | Bot: neplatné `members`. |
| `invalid_param` | `400` | Neplatný parametr `/api/clips/search`. Pole `detail` říká který (text pro vývojáře). |
| `invalid_public_id` | `400` | ID klipu chybí nebo není UUID. |
| `invalid_request` | `400` | `/api/moment/dismiss`: neplatné tělo nebo parametry. |
| `invalid_tag_id` | `400` | Chybí nebo je neplatné ID tagu. |
| `invalid_users` | `400` | Bot: neplatné `users`. |
| `label_too_long` | `400` | Název tagu má přes 32 znaků. |
| `link_conflict` | `409` | Stejnou věc ve stejnou chvíli propojil někdo jiný. |
| `link_not_found` | `404` | Propojení neexistuje. |
| `link_taken` | `409` | Věc už patří jinému tagu, je v poli `tag`. |
| `member_not_on_server` | `400` | Člověk není na Discord serveru. |
| `no_changes` | `400` | Žádné povolené pole k úpravě. |
| `not_owner` | `403` | Klip patří někomu jinému. |
| `same_tag` | `400` | `from` a `to` musí být dva různé tagy. |
| `share_not_found` | `404` | Share odkaz neexistuje. |
| `storage_error` | `500 / 502` | Úložiště odmítlo požadavek nebo neodpovídá. |
| `tag_exists` | `409` | Tag s tímto názvem už existuje. |
| `tag_not_found` | `404 / 400` | Tag neexistuje. U `POST /api/clip/tags` je to `400` a chybějící ID jsou v poli `tag_ids`. |
| `unauthenticated` | `401` | Nepřihlášený. |
| `user_exists` | `409` | Uživatel už existuje. |
| `user_not_found` | `404` | Uživatel neexistuje. |
| `wrong_tag_category` | `400` | Propojení k tagu nepasuje, potřebná kategorie je v poli `category`. |

Nový kód vždy přidej i do `js/lang/cs.js` a `en.js`.

### 3.7 Endpointy s redirectem, HTML nebo speciální odpovědí

| Endpoint | Co vrací |
|---|---|
| `GET /login` | `302` redirect na Discord |
| `GET /callback` | `302` redirect na frontend |
| `POST /callback` | JSON odpověď nebo JSON chyba |
| `GET /s/<token>` | HTML stránka pro Discord embed + redirect do SPA |
| `GET /s/<token>/stream` | `302` redirect na S3/R2 |
| `GET /s/<token>/thumbnail` | `302` redirect na S3/R2 nebo placeholder |
| `GET /api/clip/thumbnail` | `302` redirect na S3/R2 |
| `POST /logout` | JSON, ale je potřeba ho volat s cookies |

---

## 4. Autentizace, session a cookies

### 4.1 Princip

- Login probíhá přes Discord OAuth2.
- Klasický web používá `GET /callback` s query parametrem `code`.
- Discord Activity používá `POST /callback` s JSON tělem `{ "code": "..." }`.
- Backend po úspěšném loginu vytvoří náhodný token, uloží jeho SHA-256 hash do tabulky `sessions` a pošle klientovi cookie `relace`.
- Webový login (`GET /callback`) nastaví cookie `HttpOnly`, `SameSite=Lax`, `Secure` podle `REDIRECT_URI` (`https://` = zapnuté, tedy v produkci vždy), `Path=/`, `Max-Age=259200` (72 hodin, `SESSION_DELKA_HODIN` v `config.py`).
- Activity login (`POST /callback`) nastaví cookie `HttpOnly`, `SameSite=None`, `Secure=True`, `Partitioned=True`, `Path=/`, `Max-Age=259200`.
- Session v DB se při každém authenticated requestu prodlouží na dalších 72 hodin. Cookie se ale neobnovuje: prohlížeč ji zahodí 72 hodin po přihlášení, i když je uživatel aktivní.
- FE nemůže cookie číst z JS. Stav přihlášení zjišťuje přes `GET /api/me`.
- Při `401` backend maže cookie v obou variantách (`Lax` i `None/Partitioned`).

### 4.2 Povinné chování FE

```js
fetch(url, {
  credentials: "include",
  headers: {
    "Content-Type": "application/json", // ne u FormData
  },
});
```

Bez `credentials: "include"` backend nebude mít cookie a vrátí `401`.

### 4.3 Chráněné vs veřejné endpointy

Chráněné (`@login_required`) jsou tyto endpointy:

- `/api/me`
- `/api/users`
- `/api/user/<discord_uid>`
- `POST /api/user` (jen admin)
- `POST /api/user/ban` (jen admin)
- `POST /api/user/logouteverywhere`
- `/api/clips/search`
- `/api/upload/*`
- `/api/clip/*`
- `/api/tags`
- `/api/tag`
- `/api/tag/link`
- `/api/tag/migrate`
- `/api/discord/members`
- `/api/autotag`
- `/api/clip/tags`
- `/api/moment`
- `/api/moment/dismiss`
- `POST /logout`

Veřejné bez auth jsou:

- `/login`
- `GET /callback`
- `POST /callback`
- `/s/<token>`
- `/s/<token>/info`
- `/s/<token>/stream`
- `/s/<token>/thumbnail`
- `/health`

`GET /api/clip/thumbnail` je chráněný, i když vrací jen redirect.

Endpointy `/bot/*` nepoužívají cookie, ale klíč Discord bota v hlavičce `Authorization: Bearer …` (`@bot_required`, viz [20.1](#201-autentizace-bota)). Frontend je nevolá.

### 4.4 Web login flow (GET)

1. FE naviguje uživatele na:

```text
GET {API_BASE_URL}/login
```

2. Backend vytvoří náhodný `state`, uloží ho na 10 minut do cookie `login_state` a přesměruje na Discord OAuth2 se scope `identify`. `/callback` pak ověří, že se `state` vrátil stejný.
3. Discord přesměruje na `REDIRECT_URI`, což musí být backendový `/callback`.
4. Backend vymění `code` za Discord access token. U GET posílá i `redirect_uri`.
5. Backend ověří, že `discord_uid` uživatele existuje v tabulce `users`.
6. Pokud existuje, uloží/aktualizuje `username`, `global_name`, `avatar_hash`, vytvoří session a nastaví cookie `relace`.
7. Backend přesměruje na `SPA_PAGE_URL` (`{SPA_REDIRECT_URL}/spa.html`).
8. FE znovu zavolá `GET /api/me`.

#### Přihlášení desktop klienta

Klient pro Windows si pustí HTTP server na `127.0.0.1` a v prohlížeči otevře:

```text
GET {API_BASE_URL}/login?desktop=<port>&state=<tajemství>
```

- `port`: 1024 až 65535, `state`: 16 až 64 znaků `A-Z a-z 0-9 _ -`, náhodné pro každé přihlášení.
- Backend je pošle Discordu jako OAuth `state` ve tvaru `d.<port>.<tajemství>`. Když mají špatný formát, proběhne normální webový login.
- `GET /callback` pak nenastaví cookie. Vrátí HTML stránku s formulářem, který se sám odešle jako `POST http://127.0.0.1:<port>/callback` s poli `token` (klíč session) a `state` (tajemství od klienta).
- Klient musí ověřit, že `state` sedí. Token pak posílá v hlavičce `Cookie: relace=<token>`.
- Chyby loginu (např. `not_allowed`) jdou i tady redirectem na web, klient se o nich nedozví.

### 4.5 Discord Activity login flow (POST)

Activity frontend použije Embedded App SDK:

```js
await discordSdk.ready();

const { code } = await discordSdk.commands.authorize({
  client_id: DISCORD_CLIENT_ID,
  response_type: "code",
  state: "",
  prompt: "none",
  scope: ["identify"],
});

const res = await fetch(`${API_BASE_URL}/callback`, {
  method: "POST",
  credentials: "include",
  headers: {
    "Content-Type": "application/json",
  },
  body: JSON.stringify({ code }),
});

const data = await res.json();
```

Backend u POST:

1. vezme `code` z JSON těla,
2. vymění ho za Discord access token **bez `redirect_uri`**,
3. načte Discord profil,
4. ověří uživatele v tabulce `users`,
5. uloží/aktualizuje `username`, `global_name`, `avatar_hash`,
6. vytvoří session a nastaví cookie `relace`,
7. vrátí JSON s uživatelem.

Úspěch `200`:

```json
{
  "authenticated": true,
  "user": {
    "id": "123456789012345678",
    "username": "petik",
    "global_name": "Petík",
    "avatar_url": "https://cdn.discordapp.com/avatars/123456789012345678/abc123.png?size=256"
  }
}
```

Chyba `400` při chybějícím `code`:

```json
{
  "error": "missing_code"
}
```

Poznámky:

- `POST /callback` nevrací redirect. Vrací JSON.
- `POST /callback` nepoužívá `redirect_uri`. To odpovídá oficiálnímu Activity token exchange vzoru.
- Cookie `relace` se u POST nastavuje jako `SameSite=None; Secure; Partitioned`, aby fungovala v Activity iframe.
- Pokud Activity cookie v některém prostředí nefunguje, je alternativou vracet token v JSON a používat `Authorization: Bearer <token>`; backend tuto variantu zatím neimplementuje.

### 4.6 Callback chyby

U `GET /callback` backend při chybě přesměruje na:

```text
{SPA_PAGE_URL}?error=<kód>
```

např. `https://clipshare.tech/spa.html?error=not_allowed`.

U `POST /callback` backend vrátí JSON:

```json
{
  "error": "<kód>"
}
```

Možné kódy:

| `error` | GET chování | POST status | Význam |
|---|---|---|---|
| `missing_code` | redirect `?error=missing_code` | `400` | Discord nevrátil `code`. |
| `invalid_state` | redirect `?error=invalid_state` | – | `state` z Discordu nesedí s cookie `login_state` (login nezačal na `/login`, nebo trval déle než 10 minut). |
| `token_exchange` | redirect `?error=token_exchange` | `502` | Výměna `code` za access token selhala. |
| `profile` | redirect `?error=profile` | `502` | Nepodařilo se načíst Discord profil. |
| `not_allowed` | redirect `?error=not_allowed` | `403` | Uživatel není v tabulce `users`. Registrace není povolená. |

FE by měl tyto kódy zobrazit jako srozumitelnou hlášku a u GET odstranit `error` z URL.

### 4.7 Logout

```http
POST /logout
Cookie: relace=...
```

Úspěch:

```json
{
  "success": true
}
```

Backend smaže aktuální session z DB a smaže cookie. Pokud už session neexistuje, vrátí `401` s `{"authenticated": false}`.

### 4.8 Logout ze všech zařízení

```http
POST /api/user/logouteverywhere
Cookie: relace=...
```

Endpoint nemá tělo ani UID v URL. UID vezme z aktuální session, smaže všechny sessions tohoto uživatele a v tomto prohlížeči smaže cookie přes `clear_session_cookie()`.

**Úspěch `200`:**

```json
{
  "message": "Byli jste odhlášeni ze všech zařízení.",
  "discord_uid": "123456789012345678",
  "revoked_sessions": 2
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `401` | Nepřihlášený nebo session neexistuje. |

Ostatní zařízení dostanou při dalším requestu `401` a cookie si smažou samy. Pro odhlášení jen aktuálního prohlížeče použij `POST /logout`.

---

## 5. Přehled všech endpointů

### 5.1 Rychlá tabulka

| Metoda | Cesta | Auth | Účel |
|---|---|---|---|
| `GET` | `/login` | ne | Přesměrování na Discord login. |
| `GET` | `/callback` | ne | Webový Discord OAuth callback, nastaví cookie a přesměruje na FE. |
| `POST` | `/callback` | ne | Activity Discord OAuth callback, nastaví cookie a vrátí JSON. |
| `POST` | `/logout` | ano | Odhlášení. |
| `GET` | `/api/me` | ano | Info o přihlášeném uživateli. |
| `GET` | `/api/users` | ano | Seznam všech uživatelů. |
| `GET` | `/api/user/<discord_uid>` | ano | Profil uživatele podle Discord UID. |
| `POST` | `/api/user` | ano + admin | Přidání uživatele do whitelistu podle Discord UID. U banovaného uživatele ho znovu povolí. |
| `POST` | `/api/user/ban` | ano + admin | Zabanování uživatele a zrušení všech jeho sessions. |
| `POST` | `/api/user/logouteverywhere` | ano | Odhlášení přihlášeného uživatele ze všech zařízení. |
| `GET` | `/api/clips/search` | ano | Výpis, hledání a filtrování klipů (s ownerem a tagy), stránkování kurzorem. |
| `POST` | `/api/upload/start` | ano | Start multipart uploadu. |
| `POST` | `/api/upload/part-url` | ano | Presigned URL pro jednu část uploadu. |
| `POST` | `/api/upload/complete` | ano | Dokončení uploadu a vytvoření klipu. |
| `GET` | `/api/clip/stream` | ano | Presigned stream URL pro klip. |
| `POST` | `/api/clip/edit` | ano | Úprava metadat klipu. |
| `GET` | `/api/clip/info` | ano | Detail klipu + tagy. |
| `DELETE` | `/api/clip/delete` | ano + owner nebo admin | Smazání klipu. |
| `GET` | `/api/tags` | ano | Seznam všech tagů. |
| `POST` | `/api/tags` | ano | Vytvoření tagu. |
| `GET` | `/api/tag?t=<id>` | ano | Detail tagu. |
| `PUT` | `/api/tag?t=<id>` | ano | Úprava tagu. |
| `DELETE` | `/api/tag?t=<id>` | ano | Smazání tagu. |
| `POST` | `/api/clip/tags` | ano | Nahrazení tagů klipu. |
| `GET` | `/api/discord/members` | ano | Členové Discord serveru (od bota) pro propojení tagu s člověkem. |
| `POST` | `/api/tag/link` | ano | Propojení tagu s člověkem nebo hrou z Discordu. |
| `DELETE` | `/api/tag/link?id=<id>` | ano | Zrušení propojení tagu. |
| `GET` | `/api/tag/migrate?from=<id>&to=<id>` | ano | Náhled přesunu klipů mezi tagy (počty). |
| `POST` | `/api/tag/migrate` | ano | Přesun klipů (a propojení) z jednoho tagu do druhého. |
| `POST` | `/api/autotag` | ano | Navrhne tagy klipu podle reportů z Discord bota. |
| `POST` | `/api/clip/share` | ano | Vytvoření/načtení share odkazu. |
| `DELETE` | `/api/clip/share?c=<public_id>` | ano + owner | Zrušení všech share odkazů klipu. |
| `GET` | `/s/<token>/info` | ne | Info o sdíleném klipu pro FE. |
| `GET` | `/s/<token>` | ne | SSR HTML pro Discord embed, přesměruje do SPA. |
| `GET` | `/s/<token>/stream` | ne | Redirect na video, jen veřejné klipy. |
| `GET` | `/s/<token>/thumbnail` | ne | Redirect na thumbnail/placeholder. |
| `POST` | `/api/clip/thumbnail` | ano | Přijme thumbnail jako `multipart/form-data`, ověří ho a uloží. |
| `DELETE` | `/api/clip/thumbnail?c=<public_id>` | ano | Smaže thumbnail klipu. |
| `GET` | `/api/clip/thumbnail?c=<public_id>` | ano | Redirect na thumbnail klipu. |
| `GET` | `/health` | ne | Healthcheck. |
| `POST` | `/api/moment` | ano | Založení multi-POV momentu. |
| `PUT` | `/api/moment?id=<id>` | ano | Přepsání celého momentu (klipy, posuny, střih zvuku). |
| `DELETE` | `/api/moment?id=<id>` | ano | Zrušení momentu (klipy zůstanou). |
| `POST` | `/api/moment/dismiss` | ano | Odmítnutí kandidátů („Nepatří do tohoto momentu“). |
| `DELETE` | `/api/moment/dismiss?clip=<public_id>&candidate=<public_id>` | ano | Vrácení odmítnutých kandidátů. |
| `POST` | `/bot/reportactivity` | bot | Stav hlasových kanálů od Discord bota. |
| `POST` | `/bot/members` | bot | Seznam členů Discord serveru od bota. |
| `GET` | `/bot/stats` | bot | Počet klipů pro příkaz `/clipshare`. |

### 5.2 Kde je `public_id`, kde `token` a kde `c`

| Hodnota | Kde se posílá |
|---|---|
| `public_id` | JSON body u `/api/clip/edit`, `/api/clip/share`, `/api/clip/tags`; form field u `POST /api/clip/thumbnail`. |
| `c` | Query param u `GET /api/clip/stream`, `GET /api/clip/info`, `DELETE /api/clip/delete`, `DELETE /api/clip/share`, `GET /api/clip/thumbnail`, `DELETE /api/clip/thumbnail`. |
| `token` | Path param u `/s/<token>...`; v JSONu ho vrací `/api/clip/share` a `/s/<token>/info`. |
| `t` | Query param u `/api/tag`. |
| `id` | Query param u `DELETE /api/tag/link` (ID propojení z `links[].id`). |
| `from`, `to` | Query param u `GET /api/tag/migrate`, JSON body u `POST /api/tag/migrate` (ID tagů). |

---

## 6. Uživatelé

### 6.1 `GET /api/me`

Ověří přihlášení a vrátí profil.

**Auth:** ano  
**Request:** žádné parametry.

**Úspěch `200`:**

```json
{
  "authenticated": true,
  "user": {
    "id": "123456789012345678",
    "username": "petik",
    "global_name": "Petík",
    "avatar_url": "https://cdn.discordapp.com/avatars/123456789012345678/abc123.png?size=256",
    "is_admin": false
  }
}
```

`is_admin` je `true` jen pro `ADMIN_UID`. Ostatní endpointy s profilem ho nevrací.

**Neautorizováno `401`:**

```json
{
  "authenticated": false
}
```

Poznámky:

- `id` je Discord UID jako string.
- U uživatele přidaného přes `POST /api/user` jsou `username` i `global_name` do prvního přihlášení `null`. `username: null` = pozvaný, ještě nepřihlášený člen.
- `global_name` může být `null` i po přihlášení (člověk nemá na Discordu zobrazované jméno). FE pak ukáže `username`.
- `avatar_url` je vždy sestavená URL, i pro default Discord avatar.
- Při `401` backend maže cookie `relace`.

### 6.2 `GET /api/user/<discord_uid>`

Vrátí profil jiného uživatele podle Discord UID.

**Auth:** ano  
**Path param:** `discord_uid` (string)

Příklad:

```http
GET /api/user/123456789012345678
```

**Úspěch `200`:**

```json
{
  "id": "123456789012345678",
  "username": "petik",
  "global_name": "Petík",
  "avatar_url": "https://cdn.discordapp.com/avatars/123456789012345678/abc123.png?size=256"
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `401` | Nepřihlášený. |
| `404` | Uživatel neexistuje. |

Použití ve FE:

- `/api/clip/info` vrací `owner_discord_uid`, ale ne owner profil.
- Pokud chceš u detailu klipu avatar majitele, zavolej `/api/user/<owner_discord_uid>`.
- `/api/clips/search` už owner profil obsahuje, tam není potřeba dalšího volání.

### 6.3 `GET /api/users`

Vrátí seznam všech uživatelů ve whitelistu.

**Auth:** ano, stačí být přihlášený

**Request:** žádné parametry.

**Úspěch `200`:**

```json
[
  {
    "id": "123456789012345678",
    "username": "petik",
    "global_name": "Petík",
    "avatar_url": "https://cdn.discordapp.com/avatars/123456789012345678/abc123.png?size=256"
  },
  {
    "id": "987654321098765432",
    "username": null,
    "global_name": null,
    "avatar_url": "https://cdn.discordapp.com/embed/avatars/0.png"
  }
]
```

**Chyby:**

| Status | Význam |
|---|---|
| `401` | Nepřihlášený. |

Poznámky:

- Vrací pole, ne objekt s klíčem `users`.
- Řazení je podle `username`, při shodě podle `discord_uid`.
- Bez paginace; načte všechny uživatele.
- Každý objekt má stejný tvar jako `GET /api/user/<discord_uid>`.
- Placeholder uživatelé přidaní přes `POST /api/user` jsou ve výpisu také.
- **Banovaní uživatelé (`banned_at IS NOT NULL`) se ve výpisu neobjevují.**
- Profil banovaného uživatele jde pořád načíst přes `GET /api/user/<discord_uid>`, takže jeho klipy zůstanou viditelné i s avatarem.

### 6.4 `POST /api/user`

Přidá uživatele do whitelistu podle Discord UID. Tím se danému účtu povolí login, i když se ještě nikdy nepřihlásil. Pokud uživatel existuje a je banovaný, endpoint ho znovu povolí a zachová jeho data i klipy.

**Auth:** ano + admin

Admin je Discord UID z env proměnné `ADMIN_UID` (v backendu `config.ADMIN_UID`).

**Body:**

```json
{
  "discord_uid": "123456789012345678"
}
```

`discord_uid` posílej jako **string** – Discord snowflake přesahuje bezpečnou přesnost JS čísel. Backend toleruje i číslo, ale string je správně.

**Úspěch `201`:**

```json
{
  "message": "Uživatel byl přidán.",
  "user": {
    "id": "123456789012345678",
    "username": null,
    "global_name": null,
    "avatar_url": "https://cdn.discordapp.com/embed/avatars/0.png"
  }
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí `discord_uid`, není číselné nebo je příliš dlouhé. |
| `401` | Nepřihlášený. |
| `403` | Přihlášený uživatel není admin (`ADMIN_UID`). |
| `409` | Uživatel s tímto Discord UID už existuje a není banovaný. |
| `500` | Uživatele se nepodařilo přidat. |

Poznámky:

- Uloží se jen `discord_uid`; `username` i `global_name` zůstanou do prvního loginu `NULL`.
- Při prvním přihlášení `/callback` hodnoty přepíše skutečnými údaji z Discordu.
- Endpoint je určený pro admin UI; UID admina se neposílá v requestu, backend ho bere z env.
- **Nový uživatel:** vloží se řádek a vrátí se `201`.
- **Banovaný uživatel:** `banned_at` se nastaví na `NULL`, data zůstanou a vrátí se `201`.
- **Aktivní uživatel:** vrací se `409`.
- Endpoint tedy slouží zároveň jako „unban“ – stačí znovu přidat stejné Discord UID.

### 6.5 `POST /api/user/ban`

Zabanuje uživatele, vyřadí ho z whitelistu a okamžitě zruší všechny jeho přihlášené sessions. Data uživatele, klipy, lajky ani zhlédnutí se nemažou.

**Auth:** ano + admin

Admin je Discord UID z env proměnné `ADMIN_UID` (v backendu `config.ADMIN_UID`).

**Body:**

```json
{
  "discord_uid": "123456789012345678"
}
```

`discord_uid` posílej jako **string**. Backend toleruje i číslo, ale string je správně.

**Úspěch `200` – nově banovaný:**

```json
{
  "message": "Uživatel byl zabanován.",
  "discord_uid": "123456789012345678",
  "revoked_sessions": 2
}
```

**Úspěch `200` – už byl banovaný:**

```json
{
  "message": "Uživatel už byl zabanován.",
  "discord_uid": "123456789012345678",
  "revoked_sessions": 0
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí `discord_uid`, není číselné nebo je příliš dlouhé. |
| `401` | Nepřihlášený. |
| `403` | Přihlášený uživatel není admin, nebo se snaží zabanovat `ADMIN_UID`. |
| `404` | Uživatel neexistuje. |
| `500` | Ban se nepodařilo uložit. |

Poznámky:

- Backend nastaví `users.banned_at = now()` a ve stejné transakci smaže všechny řádky v `sessions` pro dané UID.
- Uživatel zmizí z `GET /api/users`.
- `GET /api/user/<discord_uid>` pro něj dál funguje, takže klipy zůstanou viditelné i s jeho jménem a avatarem.
- Opakovaný ban je bezpečný: vrátí `200`, nezmění původní `banned_at` a znovu smaže případné sessions.
- Znovu povolení se dělá přes `POST /api/user` se stejným `discord_uid`; tím se `banned_at` nastaví na `NULL`.
- Admina (`ADMIN_UID`) zabanovat nelze.

---

## 7. Klipy – čtení a stream

### 7.1 `GET /api/clips/search` (megasearch)

Jediný endpoint pro načtení víc klipů najednou: hlavní stránka, hledání, moje klipy, klipy člověka i tagu. Umí fuzzy hledání, filtry, řazení a stránkování pro nekonečný scroll. Kód je v `backend/megasearch.py`.

**Auth:** ano

**Query parametry (všechny nepovinné):**

| Parametr | Typ | Popis |
|---|---|---|
| `q` | string | Fuzzy hledání v názvu, tagech, jménu autora a popisu. Snese překlepy, nezáleží na diakritice ani velikosti písmen. Max. 8 slov. |
| `tags` | ID oddělená čárkou | **Nefiltrují**, jen řadí výš klipy s víc vybranými tagy. Klip bez žádného z nich vypadne (pokud zároveň neodpovídá `q`). Max. 50. |
| `owners` | Discord ID oddělená čárkou | Tvrdý filtr na autora (kdo klip nahrál). Max. 50. |
| `has_tags` | ID oddělená čárkou | Tvrdý filtr: klip musí mít **všechny** tyto tagy (stránka tagu). Na rozdíl od `tags` neřadí. Max. 50. |
| `visibility` | `public` / `private` | Podle `can_be_public` (Moje klipy). |
| `clipped_from`, `clipped_to` | ISO 8601 s časovou zónou | Rozsah data klipu. `from` včetně, `to` bez. |
| `uploaded_from`, `uploaded_to` | ISO 8601 s časovou zónou | Rozsah data nahrání. `from` včetně, `to` bez. |
| `multipov` | `1` / `0` | `1` = jen klipy v multi-POV momentu, `0` = jen mimo moment. |
| `status` | `uploaded` / `ready` | `uploaded` = ještě neupravený (neotagovaný). |
| `trimmed` | `1` / `0` | `1` = oříznutý (`start_time`/`end_time` se liší od celé délky), `0` = celý. |
| `sort` | `relevance` / `uploaded` / `clipped` | Výchozí `relevance`, když je `q` nebo `tags`, jinak `uploaded`. |
| `order` | `desc` / `asc` | Jen pro `uploaded` a `clipped`, výchozí `desc`. |
| `count` | integer | Počet klipů na stránku, `1`–`32`, výchozí `24`. |
| `cursor` | string | `next_cursor` z předchozí odpovědi. Neprůhledný řetězec, jen ho pošli zpátky se stejnými ostatními parametry. |
| `total` | `1` | Přidá `total` = počet všech výsledků. Jen na první stránce (bez `cursor`). |
| `facets` | `tags`, `owners` (čárkou) | Přidá počty klipů po tagech / autorech pro stejné filtry. S `count=0` se klipy nenačítají (jen počty, např. stránky Tagy a Lidé). |

Příklady:

```http
GET /api/clips/search?count=24&sort=uploaded                  # hlavní stránka (nejnovější)
GET /api/clips/search?owners=123456789012345678&sort=uploaded&total=1  # klipy člověka + počet
GET /api/clips/search?has_tags=3&sort=uploaded                # klipy s tagem 3
GET /api/clips/search?count=0&facets=tags,owners              # jen počty u tagů a lidí
GET /api/clips/search?q=prestrelka&tags=3,7                   # hledání
GET /api/clips/search?count=24&sort=uploaded&cursor=eyJzIjoi… # další stránka
```

**Úspěch `200`:**

```json
{
  "clips": [
    {
      "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
      "owner_discord_uid": "123456789012345678",
      "title": "Dobrý moment",
      "description": "Tohle musíš vidět.",
      "duration": 11.017,
      "start_time": 0,
      "end_time": 11.017,
      "clipped_at": "2026-11-04T18:12:30.123456+00:00",
      "uploaded_at": "2026-11-04T18:13:00.654321+00:00",
      "filename": "clip.mp4",
      "status": "ready",
      "can_be_public": true,
      "thumbnail_url": "https://...presigned-s3-url...",
      "tags": [
        { "id": 3, "label": "Valorant", "category": "games", "text_color": "#ffffff", "background_color": "#1f2937" }
      ],
      "moment": null,
      "owner": {
        "discord_uid": "123456789012345678",
        "username": "petik",
        "global_name": "Petík",
        "avatar_url": "https://cdn.discordapp.com/avatars/123456789012345678/abc123.png?size=256"
      }
    }
  ],
  "next_cursor": "eyJzIjogInVwbG9hZGVkIiwgLi4ufQ==",
  "total": 42,
  "facets": { "tags": { "3": 21 }, "owners": { "123456789012345678": 34 } }
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Neplatný parametr (`count`, datum bez časové zóny, neznámé `sort`/`order`, poškozený `cursor`…). |
| `401` | Nepřihlášený. |

Poznámky:

- `next_cursor` je `null`, když už další stránka není.
- `total` a `facets` jsou v odpovědi jen na vyžádání (`total=1`, `facets=…`). Klíče ve `facets` jsou řetězce.
- Stránkování: pro `uploaded`/`clipped` je kurzor poslední hodnota řazení + `public_id` (nové klipy nahoře nezpůsobí duplicity). Pro `relevance` je to posun (offset).
- Vrací i soukromé klipy. Nevrací `storage_key` ani interní `id`.
- `thumbnail_url` je presigned URL s platností 1 hodina, nebo fallback (`DEFAULT_THUMBNAIL_URL`, u soukromého klipu při chybě presignu `PRIVATE_PLACEHOLDER_URL`).
- `owner` je vždy objekt; jeho pole mohou být `null`, pokud v DB chybí uživatel.
- `moment` je `{ "id": 7, "pov_count": 3 }`, když je klip v multi-POV, jinak `null`. Viz [21](#21-multi-pov-momenty).
- Vyžaduje extenze `pg_trgm`, `unaccent` a funkci `cs_fold` (`deploy/migrations/2026-12-03_megasearch.sql`).
- Dřívější `GET /api/clips/latest` je zrušený; nahrazuje ho `?sort=uploaded`.

### 7.2 `GET /api/clip/info?c=<public_id>`

Vrátí detail jednoho klipu a jeho tagy.

**Auth:** ano  
**Query param:** `c` = `public_id` (UUID string)

Příklad:

```http
GET /api/clip/info?c=1b82b6c8-2f3e-4b55-834a-1874c80d7cbd
```

**Úspěch `200`:**

```json
{
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "owner_discord_uid": "123456789012345678",
  "title": "Dobrý moment",
  "description": "Tohle musíš vidět.",
  "duration": 11.017,
  "can_be_public": true,
  "clipped_at": "2026-11-04T18:12:30+00:00",
  "uploaded_via": "N/A",
  "uploaded_at": "2026-11-04T18:13:00+00:00",
  "start_time": 0.0,
  "end_time": 11.017,
  "filename": "clip.mp4",
  "status": "ready",
  "size_bytes": 24117248,
  "tags": [
    {
      "id": 3,
      "label": "Valorant",
      "category": "games",
      "text_color": "#ffffff",
      "background_color": "#1f2937"
    }
  ]
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí nebo je neplatné `c`. |
| `401` | Nepřihlášený. |
| `404` | Klip neexistuje. |

Poznámky:

- Vrací `owner_discord_uid`, ale ne owner objekt. Pro avatar použij `/api/user/<owner_discord_uid>`.
- Nevrací `thumbnail_url`, `storage_key` ani interní `id`.
- Pro thumbnail použij `GET /api/clip/thumbnail?c=<public_id>` nebo `thumbnail_url` z `/api/clips/search`.
- `clipped_at` a `uploaded_at` jsou ISO 8601, stejně jako v `/api/clips/search`.
- `size_bytes` je velikost videa v bajtech, nebo `null`, když není známá.
- Vrací i `moment` (multi-POV, ve kterém klip je, nebo `null`) a `candidates` (klipy, které by do něj mohly patřit). Tvar viz [21.2](#212-moment-a-kandidáti-v-get-apiclipinfo).

### 7.3 `GET /api/clip/stream?c=<public_id>`

Vrátí presigned URL na video a metadata pro přehrávač.

**Auth:** ano  
**Query param:** `c` = `public_id` (UUID string)

Příklad:

```http
GET /api/clip/stream?c=1b82b6c8-2f3e-4b55-834a-1874c80d7cbd
```

**Úspěch `200`:**

```json
{
  "stream_url": "https://...presigned-s3-url...",
  "start_time": 0.0,
  "end_time": 11.017,
  "duration": 11.017
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | `invalid_public_id`: `c` chybí nebo není UUID. |
| `401` | Nepřihlášený. |
| `404` | Klip neexistuje. |
| `500` | Nepodařilo se vygenerovat stream URL. |

Poznámky:

- Endpoint nekontroluje vlastnictví ani `can_be_public`. Jakýkoliv přihlášený uživatel může streamovat jakýkoliv klip.
- Presigned URL má platnost 300 sekund (5 minut).
- FE by měl použít `start_time` a `end_time` pro seek/omezení přehrávání.

---

## 8. Nahrávání klipů – multipart upload

Upload je třífázový:

```text
1. POST /api/upload/start      → uploadId + key
2. POST /api/upload/part-url   → presigned URL pro každou část
   PUT  <presigned URL>        → nahrát binární data části, přečíst ETag
3. POST /api/upload/complete   → spojit části, vytvořit klip v DB
```

Po dokončení uploadu obvykle následuje:

```text
4. POST /api/clip/edit         → nastavit title, description, can_be_public, start/end
5. POST /api/clip/tags         → nastavit tagy
6. POST /api/clip/thumbnail      → nahrát náhled (multipart)
7. GET  /api/clips/search      → obnovit seznam
```

Chyby všech tří upload endpointů jsou kódy `{"error": "<kód>"}`. FE je překládá přes `js/lang/` (`up.err.code.<kód>`).

| Kód | Status | Význam |
|---|---|---|
| `missing_filename` | `400` | `start`: chybí `filename`. |
| `invalid_duration` | `400` | `start`: `duration` chybí nebo není kladné číslo. `complete`: neplatná délka v metadatech. |
| `unsupported_video_format` | `400` | `start`: přípona není `.mp4` ani `.webm`. |
| `invalid_key` | `400` | `part-url` / `complete`: `key` nezačíná na `clips/`. |
| `missing_params` | `400` | `part-url` / `complete`: chybí `uploadId`, `key`, `partNumber` nebo `parts`. |
| `invalid_part_number` | `400` | `part-url`: `partNumber` není celé číslo 1–10000. |
| `invalid_parts` | `400` | `complete`: `parts` není seznam `{PartNumber, ETag}` (1–10000 položek, čísla 1–10000 bez opakování). |
| `storage_error` | `502` | R2 nefunguje (start, presign). |
| `upload_failed` | `502` | R2 odmítl spojit části (neplatný `uploadId`, chybějící část, špatný ETag). |
| `internal_error` | `500` | Jiná chyba serveru. Podrobnosti jsou jen v logu backendu. |

### 8.1 `POST /api/upload/start`

**Auth:** ano  
**Body:**

```json
{
  "filename": "clip.mp4",
  "duration": 11.017
}
```

Povolené přípony: `.mp4`, `.webm` (case-insensitive).

**Úspěch `200`:**

```json
{
  "uploadId": "2~abc...",
  "key": "clips/3f1c2b7e-1234-5678-9abc-def012345678.mp4"
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | `missing_filename`, `invalid_duration`, `unsupported_video_format` |
| `401` | Nepřihlášený. |
| `502` | `storage_error` |

Poznámky:

- `duration` musí být známá před uploadem. FE ji má získat z video metadat.
- `duration` musí být kladné číslo.
- Objekt v R2 dostane `Content-Type` `video/mp4` nebo `video/webm` podle přípony (ochrana proti XSS).
- `key` je potřeba posílat do dalších kroků.

### 8.2 `POST /api/upload/part-url`

**Auth:** ano  
**Body:**

```json
{
  "uploadId": "2~abc...",
  "key": "clips/3f1c2b7e-1234-5678-9abc-def012345678.mp4",
  "partNumber": 1
}
```

`partNumber` musí být celé číslo `1`–`10000`.

**Úspěch `200`:**

```json
{
  "url": "https://...presigned-put-url..."
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | `missing_params`, `invalid_key`, `invalid_part_number` |
| `401` | Nepřihlášený. |
| `502` | `storage_error` |

Poznámky:

- Presigned URL má platnost 900 sekund (15 minut).
- Na `url` se posílá `PUT` s raw binárními daty části.
- Z response headeru si FE přečte `ETag` a pošle ho do `complete`.
- R2 bucket musí mít CORS povolený `PUT` a musí vystavovat `ETag` header, jinak FE `ETag` nepřečte.
- Doporučená velikost části je 8 MiB. S3/R2 vyžaduje min. 5 MiB u všech částí kromě poslední.
- Backend velikost částí nekontroluje.

### 8.3 `POST /api/upload/complete`

**Auth:** ano  
**Body:**

```json
{
  "uploadId": "2~abc...",
  "key": "clips/3f1c2b7e-1234-5678-9abc-def012345678.mp4",
  "parts": [
    { "PartNumber": 1, "ETag": "\"abc123\"" },
    { "PartNumber": 2, "ETag": "\"def456\"" }
  ]
}
```

**Úspěch `200`:**

```json
{
  "clip_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd"
}
```

> `clip_id` je ve skutečnosti `public_id` nového klipu. FE ho použije v `/api/clip/edit`, `/api/clip/tags`, thumbnail endpointech atd.

**Chyby:**

| Status | Význam |
|---|---|
| `400` | `missing_params`, `invalid_key`, `invalid_parts`, `invalid_duration` |
| `401` | Nepřihlášený. |
| `500` | `internal_error` |
| `502` | `upload_failed` (nepovedlo se spojit části), `storage_error` (nepovedlo se přečíst hotový soubor) |

Co backend při complete udělá:

- Ověří `parts` a seřadí je podle `PartNumber`. Do R2 pošle jen `PartNumber` a `ETag`.
- Spojí multipart upload v R2.
- Přečte S3 metadata `original-filename` a `duration`.
- Vytvoří klip v DB s výchozími hodnotami:
  - `title`: `"N/A"`
  - `description`: `null`
  - `thumbnail_key`: `null`
  - `can_be_public`: `false` (soukromý, dokud `/api/clip/edit` nepošle volbu uživatele)
  - `clipped_at`: aktuální čas UTC
  - `uploaded_via`: `"N/A"`
  - `start_time`: `0.0`
  - `end_time`: `duration`
  - `filename`: z metadat
  - `status`: `"uploaded"`
  - `size_bytes`: skutečná velikost souboru podle úložiště
- Vrátí `clip_id` (což je `public_id`).
- Když se metadata nepovede přečíst nebo jsou neplatná, spojený soubor z R2 smaže, ať tam nezůstane sirotek.

Poznámky:

- Po complete je klip `status="uploaded"`. Teprve `/api/clip/edit` ho nastaví na `"ready"`.
- FE by měl po complete otevřít edit modal nebo automaticky poslat edit s titulkem.

### 8.4 Doporučený pseudokód uploadu

```js
async function uploadClip(file, duration) {
  const start = await api("/api/upload/start", {
    method: "POST",
    body: JSON.stringify({
      filename: file.name,
      duration,
    }),
  });

  const partSize = 8 * 1024 * 1024;
  const parts = [];
  let partNumber = 1;

  for (let offset = 0; offset < file.size; offset += partSize) {
    const chunk = file.slice(offset, Math.min(offset + partSize, file.size));

    const part = await api("/api/upload/part-url", {
      method: "POST",
      body: JSON.stringify({
        uploadId: start.uploadId,
        key: start.key,
        partNumber,
      }),
    });

    const putRes = await fetch(part.url, {
      method: "PUT",
      body: chunk,
      headers: {
        "Content-Type": file.type || "application/octet-stream",
      },
    });

    if (!putRes.ok) {
      throw new Error(`Upload části ${partNumber} selhal: ${putRes.status}`);
    }

    const etag = putRes.headers.get("ETag");
    if (!etag) {
      throw new Error("R2 nevrátil ETag. Zkontroluj CORS expose headers.");
    }

    parts.push({ PartNumber: partNumber, ETag: etag });
    partNumber += 1;
  }

  const completed = await api("/api/upload/complete", {
    method: "POST",
    body: JSON.stringify({
      uploadId: start.uploadId,
      key: start.key,
      parts,
    }),
  });

  return completed.clip_id;
}
```

---

## 9. Úprava a mazání klipů

### 9.1 `POST /api/clip/edit`

Upraví metadata klipu. Povinné je jen `public_id`; ostatní pole jsou volitelná.

**Auth:** ano  
**Body:**

```json
{
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "title": "Nový titulek",
  "description": "Nový popis",
  "can_be_public": false,
  "start_time": 2.5,
  "end_time": 9.8,
  "clipped_at": "2026-11-04T18:12:30+00:00"
}
```

Povolená pole:

| Pole | Typ | Poznámka |
|---|---|---|
| `title` | string | |
| `description` | string \| null | |
| `can_be_public` | boolean | |
| `start_time` | number | Sekundy. |
| `end_time` | number | Sekundy. |
| `clipped_at` | string | ISO 8601 s časovou zónou. |

**Úspěch `200`:**

```json
{
  "message": "Klip byl úspěšně aktualizován"
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí `public_id` nebo nebylo poskytnuto žádné povolené pole. |
| `401` | Nepřihlášený. |
| `404` | Klip neexistuje. |
| `500` | Update selhal. |

Poznámky:

- Backend vždy nastaví `status="ready"`, i když ho neposíláš.
- Neznámá pole se ignorují.
- Nekontroluje se vlastnictví ani `can_be_public`. Jakýkoliv přihlášený uživatel může upravit jakýkoliv klip.
- Backend nevaliduje typy hodnot. FE by měl posílat správné typy.

### 9.2 `DELETE /api/clip/delete?c=<public_id>`

Smaže klip z R2 i DB. Smí to jen majitel klipu nebo admin (`ADMIN_UID`).

**Auth:** ano + owner nebo admin  
**Query param:** `c` = `public_id` (UUID string)

Příklad:

```http
DELETE /api/clip/delete?c=1b82b6c8-2f3e-4b55-834a-1874c80d7cbd
```

**Úspěch `200`:**

```json
{
  "message": "Klip byl úspěšně smazán.",
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd"
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí nebo je neplatné `c`. |
| `401` | Nepřihlášený. |
| `403` | Klip patří jinému uživateli a přihlášený není admin. |
| `404` | Klip neexistuje. |
| `409` | Klip mezitím zmizel nebo změnil vlastníka. |
| `409` | `{"error": "clip_in_moment", "moment_id": 7}`: klip je v multi-POV. Nejdřív ho z momentu odeber (viz [21.6](#216-mazání-klipu-v-momentu)). |
| `500` | Soubory smazány, ale DB záznam ne. |
| `502` | Nepodařilo se smazat soubory z R2. |

Poznámky:

- Backend maže nejdřív S3 objekty (video + thumbnail), potom DB.
- Pokud selže S3, DB zůstane nedotčená a vrátí `502`.
- Pokud selže DB po smazání S3, vrátí `500` s vysvětlením, že soubory už jsou pryč.

---

## 10. Tagy

Tag objekt má vždy tvar:

```json
{
  "id": 3,
  "label": "Valorant",
  "category": "games",
  "text_color": "#ffffff",
  "background_color": "#1f2937"
}
```

Povolené kategorie:

```text
members
games
events
other
```

Pravidla:

- `label` max. 32 znaků.
- `label` je unikátní bez ohledu na velikost písmen a napříč kategoriemi (`"CS2"` = `"cs2"`); duplicita vrací `409`.
- `text_color` a `background_color` musí být `#RRGGBB` (lowercase hex).
- Backend hodnoty trimuje a převádí na lowercase.
- Tag ID je číslo.

### 10.1 `GET /api/tags`

Vrátí všechny tagy seřazené podle `category`, `label`. Navíc oproti tag objektu má každý tag pole `links`: propojení s Discordem (viz [10.7](#107-propojení-tagu-s-discordem)). Tag bez propojení má `[]`. Ostatní endpointy (`GET /api/tag`, tagy u klipů…) `links` nevrací.

**Auth:** ano

**Úspěch `200`:**

```json
[
  {
    "id": 1,
    "label": "Petík",
    "category": "members",
    "text_color": "#ffffff",
    "background_color": "#2563eb",
    "links": [
      { "id": 4, "kind": "user", "external_id": "123456789012345678" }
    ]
  },
  {
    "id": 3,
    "label": "Valorant",
    "category": "games",
    "text_color": "#ffffff",
    "background_color": "#1f2937",
    "links": [
      { "id": 7, "kind": "game", "external_id": "700136079562375258" },
      { "id": 9, "kind": "game_name", "external_id": "valorant" }
    ]
  }
]
```

**Chyby:** `401`.

### 10.2 `POST /api/tags`

Vytvoří tag.

**Auth:** ano  
**Body:**

```json
{
  "label": "Valorant",
  "category": "games",
  "text_color": "#ffffff",
  "background_color": "#1f2937"
}
```

Všechna pole jsou povinná.

**Úspěch `201`:**

```json
{
  "id": 3,
  "label": "Valorant",
  "category": "games",
  "text_color": "#ffffff",
  "background_color": "#1f2937"
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí pole, label > 32, neplatná kategorie nebo barva. |
| `401` | Nepřihlášený. |
| `409` | Tag s tímto labelem už existuje. |
| `500` | Tag se nepodařilo vytvořit. |

### 10.3 `GET /api/tag?t=<id>`

**Auth:** ano  
**Query param:** `t` = tag ID (integer)

Příklad:

```http
GET /api/tag?t=3
```

**Úspěch `200`:** tag objekt.

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí nebo je neplatné `t`. |
| `401` | Nepřihlášený. |
| `404` | Tag neexistuje. |

### 10.4 `PUT /api/tag?t=<id>`

Upraví tag. Všechna pole jsou povinná (nepodporuje částečný update).

**Auth:** ano  
**Query param:** `t` = tag ID  
**Body:** stejné jako `POST /api/tags`.

**Úspěch `200`:** aktualizovaný tag objekt.

Při změně kategorie backend smaže propojení, která k nové kategorii nepatří (např. člověk u tagu, který už není `members`).

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí pole, label > 32, neplatná kategorie nebo barva. |
| `401` | Nepřihlášený. |
| `404` | Tag neexistuje. |
| `409` | Jiný tag už má stejný label. |
| `500` | Tag se nepodařilo upravit. |

### 10.5 `DELETE /api/tag?t=<id>`

Smaže tag, všechny jeho vazby na klipy i jeho propojení s Discordem (`tag_links`, `ON DELETE CASCADE`).

**Auth:** ano  
**Query param:** `t` = tag ID

**Úspěch `200`:**

```json
{
  "message": "Tag byl smazán.",
  "id": 3
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí nebo je neplatné `t`. |
| `401` | Nepřihlášený. |
| `404` | Tag neexistuje. |
| `500` | Tag se nepodařilo smazat. |

### 10.6 `POST /api/clip/tags`

Nahradí všechny tagy klipu. Prázdné pole tagy odebere.

**Auth:** ano  
**Body:**

```json
{
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "tag_ids": [1, 3, 5]
}
```

`tag_ids` může být i `[]`.

**Úspěch `200`:**

```json
{
  "message": "Tagy klipu byly uloženy.",
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "tag_ids": [1, 3, 5]
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí/neplatné `public_id`; `tag_ids` není pole; hodnota není číslo; některý tag neexistuje. |
| `401` | Nepřihlášený. |
| `404` | Klip neexistuje. |
| `500` | Tagy se nepodařilo uložit. |

Poznámky:

- Duplicity v `tag_ids` backend odstraní.
- Pořadí tagů se neukládá; při čtení se řadí podle `category`, `label`.
- Nekontroluje se vlastnictví klipu.

### 10.7 Propojení tagu s Discordem

Tag může být propojený s člověkem nebo hrou z Discordu. Auto-tagging ([20.3](#203-post-apiautotag)) podle propojení pozná, který tag patří komu nebo čemu.

| `kind` | `external_id` | Kategorie tagu | Kolik u jednoho tagu |
|---|---|---|---|
| `user` | Discord ID člověka (číslo jako text) | `members` | nejvýš 1 |
| `game` | Discord ID hry (application ID) | `games` | libovolně |
| `game_name` | název hry, uloží se malými písmeny (max. 400 znaků) | `games` | libovolně |

Pravidla:

- Jedna věc (`kind` + `external_id`) patří nejvýš jednomu tagu.
- Druhy a jejich kategorie jsou v `config.TAG_LINK_KINDS`.
- `game_name` slouží pro hry, které Discord nezná pod ID (bot pošle jen název).

#### `GET /api/discord/members`

Členové Discord serveru. Seznam posílá bot (`POST /bot/members`), backend ho jen drží v tabulce `discord_members`. Frontend z něj vybírá člověka pro tag a hledá v něm sám.

**Auth:** ano

**Úspěch `200`:** seřazeno podle `nickname`.

```json
[
  {
    "discord_uid": "123456789012345678",
    "username": "petik",
    "nickname": "Petík",
    "avatar_url": "https://cdn.discordapp.com/avatars/123456789012345678/abc123.png",
    "tag_id": 1
  }
]
```

- `nickname` = jméno na serveru (přezdívka → globální jméno → username).
- `tag_id` = tag, se kterým je člověk propojený, nebo `null`.
- Když bot ještě nikdy neběžel, je seznam prázdný.

**Chyby:** `401`.

#### `POST /api/tag/link`

Propojí tag s člověkem nebo hrou.

**Auth:** ano

**Body:**

```json
{ "tag_id": 1, "kind": "user", "external_id": "123456789012345678", "force": false }
```

- `force` (nepovinné, default `false`): když už věc patří jinému tagu, přesune ji sem.
- U `kind: "user"` se předchozí propojený člověk tohoto tagu nahradí.

**Úspěch:**

| Status | Kdy |
|---|---|
| `201` | Propojení vzniklo, nebo se přesunulo z jiného tagu (`force`). |
| `200` | Věc už s tímhle tagem propojená byla, nic se nezměnilo. |

```json
{ "id": 4, "tag_id": 1, "kind": "user", "external_id": "123456789012345678" }
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Neplatné `tag_id`, `kind` nebo `external_id`; tag má jinou kategorii, než druh propojení vyžaduje; člověk není v `discord_members`. |
| `401` | Nepřihlášený. |
| `404` | Tag neexistuje. |
| `409` | Věc už patří jinému tagu (bez `force`). Odpověď obsahuje i ten tag, aby se FE mohl zeptat „Přesunout z tagu X?“: `{"error": "link_taken", "tag": {"id": 5, "label": "Pepa"}}`. Taky když stejnou věc ve stejnou chvíli propojil někdo jiný (bez `tag`). |
| `500` | Propojení se nepodařilo uložit. |

#### `DELETE /api/tag/link?id=<id>`

Zruší jedno propojení (`id` z `links[].id`). Tag zůstane.

**Auth:** ano

**Úspěch `200`:**

```json
{ "message": "Propojení bylo zrušeno.", "id": 4 }
```

**Chyby:** `400` (chybí `id`), `401`, `404` (propojení neexistuje).

### 10.8 `GET /api/tag/migrate?from=<id>&to=<id>`

Náhled přesunu klipů z tagu `from` do tagu `to`. Nic nemění.

**Auth:** ano

**Úspěch `200`:**

```json
{ "source_clips": 2, "target_clips": 6, "target_clips_after": 8 }
```

- `source_clips` = kolik klipů má zdrojový tag (ty se přesunou).
- `target_clips` = kolik klipů má cílový tag teď.
- `target_clips_after` = kolik jich bude mít po přesunu (klip s oběma tagy se počítá jednou).

**Chyby:** `400` (chybí `from`/`to` nebo jsou stejné), `401`, `404` (jeden z tagů neexistuje).

### 10.9 `POST /api/tag/migrate`

Přesune klipy ze zdrojového tagu do cílového: každý klip se zdrojovým tagem dostane cílový a zdrojový ztratí. Vše v jedné transakci.

**Auth:** ano

**Body:**

```json
{ "from": 4, "to": 7 }
```

**Úspěch `200`:**

```json
{ "moved_clips": 2, "moved_links": 1 }
```

- Zdrojový tag zůstane (prázdný). Když ho uživatel chce smazat, FE potom zavolá `DELETE /api/tag?t=<from>`.
- Propojení s Discordem se přesunou jen ta, která k cílovému tagu pasují (stejná kategorie; člověk jen když cílový tag ještě žádného nemá). Ostatní zůstanou u zdrojového tagu.

**Chyby:** `400` (chybí `from`/`to` nebo jsou stejné), `401`, `404` (tag neexistuje), `500` (nic se nepřesunulo).

---

## 11. Share a embed flow

### 11.1 Princip

- Klip má stabilní `public_id`.
- Share odkaz používá náhodný `token` z tabulky `share_links`.
- Jeden klip má ideálně jeden aktivní share link. `POST /api/clip/share` vrací existující nejnovější token, nebo vytvoří nový.
- `DELETE /api/clip/share?c={public_id}` zruší všechny share odkazy klipu. Může ho volat jen vlastník klipu.
- Share URL má tvar `{PUBLIC_BASE_URL}/s/{token}`.
- `GET /s/{token}` je SSR HTML pro Discord embed. Prohlížeč se z něj přesměruje do SPA na `{SPA_PAGE_URL}?s={token}` (tedy `{SPA_REDIRECT_URL}/spa.html?s={token}`).
- SPA si na share stránce zavolá `GET /s/{token}/info`.
- Veřejný klip může streamovat kdokoliv přes `/s/{token}/stream`.
- Soukromý klip vyžaduje login. Share info vrátí `public_id`, FE se přihlásí a přehraje přes `/api/clip/stream?c={public_id}`.

### 11.2 `POST /api/clip/share`

**Auth:** ano  
**Body:**

```json
{
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd"
}
```

**Úspěch `200`:**

```json
{
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "token": "1Cu_-jiIRA",
  "share_url": "https://api.clipshare.tech/s/1Cu_-jiIRA"
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí nebo je neplatné `public_id`. |
| `401` | Nepřihlášený. |
| `404` | Klip neexistuje. |
| `500` | Nepodařilo se vytvořit share odkaz. |

Poznámky:

- Share link se neukládá na FE; vždy ho získej z tohoto endpointu.
- Token je URL-safe string, typicky kolem 10 znaků.
- Share link funguje i pro soukromý klip, ale stream vyžaduje login.

### 11.3 `DELETE /api/clip/share?c=<public_id>`

Zruší všechny aktivní share tokeny daného klipu. Po zrušení přestanou staré share URL fungovat.

**Auth:** ano + vlastník klipu

**Query param:** `c` = `public_id`

**Úspěch `200` (share existoval a byl zrušen):**

```json
{
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "revoked": true,
  "revoked_count": 1,
  "message": "Share odkaz byl zrušen."
}
```

**Úspěch `200` (klip nemá aktivní share):**

```json
{
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "revoked": false,
  "message": "Klip nemá aktivní share odkaz."
}
```

Endpoint je idempotentní: pokud share odkaz neexistuje, vrací `200` s `revoked: false`.

**Chyby:**

| Status | Význam |
|---|---|
| `400` | Chybí nebo je neplatné `c`. |
| `401` | Nepřihlášený. |
| `403` | Klip patří jinému uživateli. |
| `404` | Klip neexistuje. |
| `500` | Share odkaz se nepodařilo zrušit. |

Poznámky:

- Maže se `share_links` vazba pro daný klip, ne klip samotný.
- Operace je dostupná jen vlastníkovi klipu.
- Pokud FE zobrazuje share URL, po úspěšném zrušení ji přestane zobrazovat nebo nabídne vytvoření nové.

### 11.4 `GET /s/<token>/info`

Veřejný endpoint pro SPA share stránku.

**Auth:** ne  
**Path param:** `token`

**Úspěch pro veřejný klip `200`:**

```json
{
  "token": "1Cu_-jiIRA",
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "is_public": true,
  "title": "Dobrý moment",
  "description": "Tohle musíš vidět.",
  "duration": 11.017,
  "start_time": 0.0,
  "end_time": 11.017,
  "clipped_at": "2026-11-04T18:12:30+00:00",
  "share_url": "https://api.clipshare.tech/s/1Cu_-jiIRA",
  "stream_url": "https://api.clipshare.tech/s/1Cu_-jiIRA/stream",
  "thumbnail_url": "https://api.clipshare.tech/s/1Cu_-jiIRA/thumbnail",
  "tags": [
    {
      "id": 3,
      "label": "Valorant",
      "category": "games",
      "text_color": "#ffffff",
      "background_color": "#1f2937"
    }
  ]
}
```

**Úspěch pro soukromý klip `200`:**

```json
{
  "token": "1Cu_-jiIRA",
  "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
  "is_public": false,
  "title": "Dobrý moment",
  "description": "Soukromý klip, přihlaš se pro přehrání.",
  "duration": null,
  "start_time": null,
  "end_time": null,
  "clipped_at": "2026-11-04T18:12:30+00:00",
  "share_url": "https://api.clipshare.tech/s/1Cu_-jiIRA",
  "stream_url": null,
  "thumbnail_url": "https://api.clipshare.tech/s/1Cu_-jiIRA/thumbnail",
  "tags": []
}
```

**Chyby:**

| Status | Význam |
|---|---|
| `404` | Token neexistuje. |

Poznámky:

- Soukromý klip vrací `public_id` i `clipped_at`, ale skrývá `duration`, `start_time`, `end_time`, skutečný `description` a tagy.
- `thumbnail_url` u soukromého klipu směřuje na backend, který redirectuje na `PRIVATE_PLACEHOLDER_URL`.
- `Cache-Control: no-store`.
- Share info neobsahuje informace o majiteli. Pokud je potřebuješ, po přihlášení použij `/api/clip/info` + `/api/user/<owner_discord_uid>`.

### 11.5 `GET /s/<token>`

SSR HTML pro Discord a prohlížeč. Není určeno pro `fetch` z FE.

**Auth:** ne  
**Path param:** `token`  
**Query param:** `no_redirect=1` volitelně vypne přesměrování do SPA (debug/preview).

Chování:

- Neplatný token → `302` na `{SPA_REDIRECT_URL}/404.html`.
- Platný token → HTML s OG meta a Discord component embed.
- Prohlížeč se z HTML okamžitě přesměruje na `{SPA_PAGE_URL}?s={token}`.
- `Cache-Control: no-store, max-age=0`.
- `X-Robots-Tag: noindex`.
- Veřejný klip: embed obsahuje stream URL a thumbnail.
- Soukromý klip: embed obsahuje placeholder a text „Tento klip je soukromý...“.

### 11.6 `GET /s/<token>/stream`

Veřejný stream přes share token.

**Auth:** ne  
**Path param:** `token`

Chování:

- Token neexistuje → `404` JSON `{"error": "share_not_found"}`.
- Klip je soukromý → `404` JSON.
- Klip je veřejný → `302` redirect na presigned S3 URL.
- Presigned URL platí `EMBED_PRESIGN_TTL` sekund, default `604800` (7 dní).
- `Cache-Control: no-store, max-age=0`.
- Backend nastavuje `ResponseContentType: video/mp4` a `ResponseContentDisposition: inline`.

Poznámky:

- Pro soukromý klip tento endpoint záměrně vrací `404`, i když token existuje.
- Po loginu použij `/api/clip/stream?c=<public_id>`.

### 11.7 `GET /s/<token>/thumbnail`

Veřejný thumbnail přes share token.

**Auth:** ne  
**Path param:** `token`

Chování:

| Stav | Response |
|---|---|
| Token neexistuje | `404` JSON `{"error": "share_not_found"}` |
| Soukromý klip | `302` na `PRIVATE_PLACEHOLDER_URL` |
| Veřejný bez thumbnailu | `302` na `DEFAULT_THUMBNAIL_URL` |
| Veřejný s thumbnailu | `302` na presigned S3 URL |
| Chyba presignu | `302` na `DEFAULT_THUMBNAIL_URL` |

- `Cache-Control: no-store, max-age=0`.

---

## 12. Thumbnaily

Thumbnail se nahrává přes backend. Frontend pošle soubor jako `multipart/form-data` na `POST /api/clip/thumbnail` a backend ho zkontroluje, uloží do R2 a zapíše `thumbnail_key` do DB. Přes backend to jde schválně: backend pozná formát podle obsahu souboru (magic bytes), ne podle přípony, a jméno souboru v R2 vymýšlí sám. Nejde tak nahrát HTML převlečené za obrázek (XSS) ani přepsat cizí náhled.

Chyby vrací jako kód `{"error": "<kód>"}`. Frontend je překládá přes `js/lang/` (`thumb.err.code.<kód>`).

| Kód | Status | Význam |
|---|---|---|
| `thumbnail_too_large` | `413` | Soubor (nebo celý požadavek) je větší než 1 MiB (+ 64 KiB na režii formuláře). Také když požadavek nemá `Content-Length`. |
| `invalid_public_id` | `400` | `public_id` / `c` chybí nebo není UUID. |
| `missing_file` | `400` | Ve formuláři chybí pole `file`. |
| `empty_file` | `400` | Soubor je prázdný. |
| `unsupported_format` | `400` | Obsah souboru není JPEG, PNG, WebP ani GIF. |
| `clip_not_found` | `404` | Klip neexistuje. |
| `storage_upload_failed` | `502` | Chyba při uploadu do R2. |

### 12.1 `POST /api/clip/thumbnail`

Přijme thumbnail, nahraje ho do R2 a uloží `thumbnail_key`. Starý thumbnail nahradí.

**Auth:** ano  
**Form fields (`multipart/form-data`):**

| Pole | Význam |
|---|---|
| `public_id` | UUID klipu. |
| `file` | Obrázek: JPEG, PNG, WebP nebo GIF, max. 1 MiB. |

**Úspěch `200`:**

```json
{ "ok": true }
```

**Chyby:** `401` nepřihlášený, jinak kódy z tabulky výše.

Poznámky:

- Max. velikost je 1 MiB (`1024 * 1024`). Frontend vlastní obrázek nad limit sám zmenší a převede na JPEG (`fitThumbnail` v `upload.js`), GIF zmenšit nejde.
- Formát (a tedy přípona a `Content-Type` v R2) se určí podle prvních bajtů souboru. Přípona a typ od klienta se ignorují.
- Klíč v R2 vymýšlí backend: `thumbnails/<uuid>.<ext>`.
- Starý thumbnail se po úspěšném uložení smaže z R2.
- Nekontroluje se vlastnictví klipu (záměr: náhled smí měnit kdokoli z whitelistu).

### 12.2 `GET /api/clip/thumbnail?c=<public_id>`

Redirect na thumbnail konkrétního klipu.

**Auth:** ano  
**Query param:** `c` = `public_id`

Chování:

- `c` chybí nebo není UUID → `400` `{"error": "invalid_public_id"}`.
- Klip neexistuje → `404` `{"error": "clip_not_found"}`.
- Klip má thumbnail → `302` na presigned S3 URL s platností 30 sekund.
- Klip nemá thumbnail → `302` na `DEFAULT_THUMBNAIL_URL`.
- Chyba presignu → `302` na `DEFAULT_THUMBNAIL_URL`.

Poznámky:

- Vrací redirect, ne JSON.
- Pro `<img src>` je potřeba, aby prohlížeč poslal cookie. Pokud to dělá problém, použij `thumbnail_url` z `/api/clips/search`, které je presigned a nepotřebuje auth.
- Pro soukromé klipy tento endpoint vrací default thumbnail, ne private placeholder.

### 12.3 `DELETE /api/clip/thumbnail?c=<public_id>`

Smaže thumbnail klipu z DB a z R2.

**Auth:** ano  
**Query param:** `c` = `public_id`

**Úspěch `200`** (i když klip thumbnail neměl):

```json
{ "ok": true }
```

**Chyby:** `401` nepřihlášený, `400` `invalid_public_id`, `404` `clip_not_found`.

Poznámky:

- Nekontroluje se vlastnictví klipu.

### 12.4 Doporučený flow thumbnailu

```js
async function uploadThumbnail(publicId, file) {
  const formData = new FormData();
  formData.append("public_id", publicId);
  formData.append("file", file);

  await api("/api/clip/thumbnail", {
    method: "POST",
    body: formData,
  });
}

async function deleteThumbnail(publicId) {
  await api(`/api/clip/thumbnail?c=${encodeURIComponent(publicId)}`, {
    method: "DELETE",
  });
}
```

---

## 13. Health

### 13.1 `GET /health`

**Auth:** ne

Zkusí `SELECT 1` do DB a `head_bucket` na R2.

**Úspěch `200`:**

```json
{
  "status": "ok",
  "web": "https://clipshare.tech/spa.html",
  "name": "Naše parta"
}
```

- `web`: adresa webu (`SPA_REDIRECT_URL` + `/spa.html`).
- `name`: jméno party z `INSTANCE_NAME`, může být prázdné.
- Obojí čte klient pro Windows.

**Chyba `503`:**

```json
{
  "status": "error"
}
```

Poznámky:

- Není potřeba pro běžný FE.
- Rate limiting je řešený na Cloudflare, ne v backendu.

---

## 14. Chybové stavy a doporučené chování FE

### 14.1 Status kódy

| Status | Význam | Doporučené chování FE |
|---|---|---|
| `200` | OK | Zpracovat data. |
| `201` | Created | Tag nebo uživatel vytvořen. |
| `302` | Redirect | U `/s/*`, `/login`, `GET /callback`, thumbnail redirectů nechat prohlížeč sledovat. |
| `400` | Bad Request | Zobrazit chybu validace, neopakovat stejný request bez opravy. U `POST /callback` chybí `code`. |
| `401` | Unauthorized | Uživatel není přihlášený. Zobrazit login, vyčistit stav. |
| `403` | Forbidden | Uživatel nemá oprávnění (delete cizího klipu, zrušení share cizího klipu, `POST /api/user` bez admina, `POST /api/user/ban` bez admina nebo pokus zabanovat `ADMIN_UID`, `POST /callback` uživatel není v `users`). |
| `404` | Not Found | Klip/tag/share/uživatel neexistuje. Zobrazit 404 stav. |
| `409` | Conflict | Duplicitní tag, aktivní uživatel při `POST /api/user` nebo race při delete. Obnovit data. |
| `500` | Server Error | Zobrazit obecnou chybu, případně retry. |
| `502` | Bad Gateway | R2/S3 chyba nebo selhání Discord token exchange/profilu. Zobrazit chybu úložiště nebo loginu. |
| `503` | Service Unavailable | Health/DB nedostupné. |

### 14.2 Auth 401

`401` z chráněného endpointu má tělo:

```json
{
  "authenticated": false
}
```

FE by měl:

1. Nastavit `currentUser = null`.
2. Zobrazit login UI.
3. Nezobrazovat surovou chybu `401`.
4. Nezkoušet request znovu dokud se uživatel nepřihlásí.

### 14.3 Ne-JSON odpovědi

V produkci může Cloudflare vrátit HTML chybovou stránku (rate limit, outage). FE by měl JSON parsovat defenzivně:

```js
let data = null;
try {
  data = await res.json();
} catch {
  data = null;
}
```

### 14.4 Doporučené hlášky

| Situace | Text |
|---|---|
| `not_allowed` | „Tento Discord účet nemá přístup do ClipShare.“ |
| `token_exchange` | „Přihlášení přes Discord selhalo. Zkus to znovu.“ |
| `missing_code` | „Discord nevrátil přihlašovací kód. Zkus to znovu.“ |
| `profile` | „Nepodařilo se načíst tvůj Discord profil.“ |
| `401` | „Nejsi přihlášený.“ |
| `403` delete | „Tento klip může smazat jen jeho majitel.“ |
| `403` admin | „Tuto akci může provést jen admin.“ |
| `403` ban admina | „Admina nelze zabanovat.“ |
| `404` klip | „Klip neexistuje nebo byl smazán.“ |
| `404` user | „Uživatel neexistuje.“ |
| `409` tag | „Tag s tímto názvem už existuje.“ |
| `409` user | „Uživatel už existuje.“ |
| `200` ban | „Uživatel byl zabanován.“ |
| `200` ban už banovaného | „Uživatel už byl zabanován.“ |

---

## 15. Mapování obrazovek na endpointy

### 15.1 App shell / login

| Akce | Endpoint |
|---|---|
| Zjistit přihlášení | `GET /api/me` |
| Přihlásit | navigace na `GET /login` |
| Odhlásit | `POST /logout` |
| Zobrazit chybu z callbacku | číst `?error=` z URL |

### 15.2 Seznam klipů

| Akce | Endpoint |
|---|---|
| První načtení | `GET /api/clips/search?count=24&sort=uploaded` |
| Další stránka | `GET /api/clips/search?count=24&sort=uploaded&cursor=<next_cursor>` |
| Zobrazit thumbnail | `clip.thumbnail_url` |
| Zobrazit majitele | `clip.owner` |
| Přehrát | `GET /api/clip/stream?c=<public_id>` |
| Detail | `GET /api/clip/info?c=<public_id>` |
| Sdílet | `POST /api/clip/share` |
| Zrušit sdílení | `DELETE /api/clip/share?c=<public_id>` |
| Upravit | otevřít modal s `clip` daty |
| Smazat | `DELETE /api/clip/delete?c=<public_id>` |

### 15.3 Upload

| Krok | Endpoint |
|---|---|
| Zjistit duration z videa | lokálně ve FE |
| Start | `POST /api/upload/start` |
| URL pro část | `POST /api/upload/part-url` |
| Nahrát část | `PUT <presigned url>` |
| Dokončit | `POST /api/upload/complete` |
| Nastavit metadata | `POST /api/clip/edit` |
| Nastavit tagy | `POST /api/clip/tags` |
| Nahrát thumbnail | `POST /api/clip/thumbnail` (multipart) |
| Smazat thumbnail | `DELETE /api/clip/thumbnail?c=<public_id>` |
| Obnovit seznam | `GET /api/clips/search?sort=uploaded` |

### 15.4 Detail/přehrávač

| Akce | Endpoint |
|---|---|
| Metadata | `GET /api/clip/info?c=<public_id>` |
| Stream | `GET /api/clip/stream?c=<public_id>` |
| Thumbnail | `clip.thumbnail_url` nebo `GET /api/clip/thumbnail?c=<public_id>` |
| Owner profil | `GET /api/user/<owner_discord_uid>` |

### 15.5 Edit modal

| Akce | Endpoint |
|---|---|
| Uložit metadata | `POST /api/clip/edit` |
| Načíst tagy | `GET /api/tags` |
| Uložit tagy klipu | `POST /api/clip/tags` |
| Nahrát thumbnail | `POST /api/clip/thumbnail` (multipart) |
| Smazat thumbnail | `DELETE /api/clip/thumbnail?c=<public_id>` |
| Smazat klip | `DELETE /api/clip/delete?c=<public_id>` |

### 15.6 Správa tagů

| Akce | Endpoint |
|---|---|
| Seznam | `GET /api/tags` |
| Vytvořit | `POST /api/tags` |
| Detail | `GET /api/tag?t=<id>` |
| Upravit | `PUT /api/tag?t=<id>` |
| Smazat | `DELETE /api/tag?t=<id>` |
| Propojit s Discordem | `GET /api/discord/members`, `POST /api/tag/link`, `DELETE /api/tag/link?id=<id>` |
| Přesunout klipy do jiného tagu | `GET /api/tag/migrate` (náhled), `POST /api/tag/migrate`, případně `DELETE /api/tag?t=<id>` |
| Otagovat automaticky (upload, úprava klipu) | `POST /api/autotag` |

### 15.7 Share stránka

| Akce | Endpoint |
|---|---|
| Info o share | `GET /s/<token>/info` |
| Veřejné video | `<video src="{PUBLIC_BASE_URL}/s/<token>/stream">` |
| Veřejný thumbnail | `<img src="{PUBLIC_BASE_URL}/s/<token>/thumbnail">` |
| Soukromý klip – login CTA | žádný endpoint, jen UI |
| Soukromý klip po loginu | `GET /api/clip/stream?c=<public_id>` |
| Soukromý klip – metadata po loginu | `GET /api/clip/info?c=<public_id>` |

### 15.8 Uživatelé

| Akce | Endpoint |
|---|---|
| Seznam všech uživatelů | `GET /api/users` |
| Přidat uživatele podle Discord UID (admin) | `POST /api/user` |
| Zabanovat uživatele (admin) | `POST /api/user/ban` |
| Odhlásit se ze všech zařízení | `POST /api/user/logouteverywhere` |

---

## 16. Příklady volání – curl a fetch

### 16.1 curl s cookie

```bash
# Přihlášení se dělá v prohlížeči, cookie relace se získává z něj.
# Pro ruční test použij cookie z DevTools:
COOKIE="relace=..."

curl -sS \
  -H "Cookie: $COOKIE" \
  "https://api.clipshare.tech/api/me"
```

### 16.2 Seznam klipů

```bash
curl -sS \
  -H "Cookie: $COOKIE" \
  "https://api.clipshare.tech/api/clips/search?count=10&sort=uploaded"
```

### 16.3 Info klipu

```bash
curl -sS \
  -H "Cookie: $COOKIE" \
  "https://api.clipshare.tech/api/clip/info?c=1b82b6c8-2f3e-4b55-834a-1874c80d7cbd"
```

### 16.4 Stream

```bash
curl -sS \
  -H "Cookie: $COOKIE" \
  "https://api.clipshare.tech/api/clip/stream?c=1b82b6c8-2f3e-4b55-834a-1874c80d7cbd"
```

### 16.5 Edit

```bash
curl -sS \
  -X POST \
  -H "Cookie: $COOKIE" \
  -H "Content-Type: application/json" \
  -d '{
    "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
    "title": "Nový titulek",
    "can_be_public": true
  }' \
  "https://api.clipshare.tech/api/clip/edit"
```

### 16.6 Share

```bash
curl -sS \
  -X POST \
  -H "Cookie: $COOKIE" \
  -H "Content-Type: application/json" \
  -d '{"public_id":"1b82b6c8-2f3e-4b55-834a-1874c80d7cbd"}' \
  "https://api.clipshare.tech/api/clip/share"
```

### 16.7 Zrušení share

```bash
curl -sS \
  -X DELETE \
  -H "Cookie: $COOKIE" \
  "https://api.clipshare.tech/api/clip/share?c=1b82b6c8-2f3e-4b55-834a-1874c80d7cbd"
```

### 16.8 Tagy klipu

```bash
curl -sS \
  -X POST \
  -H "Cookie: $COOKIE" \
  -H "Content-Type: application/json" \
  -d '{
    "public_id": "1b82b6c8-2f3e-4b55-834a-1874c80d7cbd",
    "tag_ids": [1, 3, 5]
  }' \
  "https://api.clipshare.tech/api/clip/tags"
```

### 16.9 Share info bez auth

```bash
curl -sS "https://api.clipshare.tech/s/1Cu_-jiIRA/info"
```

### 16.10 Fetch s cookies

```js
const res = await fetch(`${API_BASE_URL}/api/clips/search?count=10&sort=uploaded`, {
  credentials: "include",
});
const { clips, next_cursor } = await res.json();
```

### 16.11 Fetch upload start

```js
const res = await fetch(`${API_BASE_URL}/api/upload/start`, {
  method: "POST",
  credentials: "include",
  headers: {
    "Content-Type": "application/json",
  },
  body: JSON.stringify({
    filename: file.name,
    duration: 11.017,
  }),
});

const upload = await res.json();
```

### 16.12 Fetch PUT do R2

```js
const putRes = await fetch(presignedUrl, {
  method: "PUT",
  body: chunk,
  headers: {
    "Content-Type": "application/octet-stream",
  },
});

const etag = putRes.headers.get("ETag");
```

### 16.13 Activity callback (POST)

```js
const res = await fetch(`${API_BASE_URL}/callback`, {
  method: "POST",
  credentials: "include",
  headers: {
    "Content-Type": "application/json",
  },
  body: JSON.stringify({ code }),
});

if (!res.ok) {
  const error = await res.json();
  console.error("Login failed:", error.error);
} else {
  const data = await res.json();
  console.log(data.user);
}
```

### 16.14 Přidání uživatele (admin)

```bash
curl -sS \
  -X POST \
  -H "Cookie: $COOKIE" \
  -H "Content-Type: application/json" \
  -d '{"discord_uid":"123456789012345678"}' \
  "https://api.clipshare.tech/api/user"
```

### 16.15 Logout ze všech zařízení

```bash
curl -sS \
  -X POST \
  -H "Cookie: $COOKIE" \
  "https://api.clipshare.tech/api/user/logouteverywhere"
```

### 16.16 Seznam uživatelů

```bash
curl -sS \
  -H "Cookie: $COOKIE" \
  "https://api.clipshare.tech/api/users"
```

---

## 17. Databázové předpoklady a env proměnné

### 17.1 Tabulky, které backend používá

| Tabulka | Význam |
|---|---|
| `users` | Discord uživatelé. `discord_uid` primary key, `username`, `global_name`, `avatar_hash`, `created_at`, `updated_at`, `banned_at` (`NULL` = není zabanovaný). |
| `sessions` | Aktivní session. `id`, `discord_uid`, `token_hash`, `created_at`, `expires_at`, `last_used_at`, `ip_address`, `user_agent`. |
| `clips` | Klipy. `id`, `public_id`, `owner_discord_uid`, `title`, `description`, `storage_key`, `thumbnail_key`, `duration`, `can_be_public`, `clipped_at`, `uploaded_at`, `uploaded_via`, `start_time`, `end_time`, `filename`, `status`, `size_bytes` (velikost videa v bajtech, `NULL` = neznámá). |
| `tags` | Tagy. `id`, `label`, `category`, `text_color`, `background_color`. |
| `clips_tags` | Vazba klip–tag. `clip_id`, `tag_id`. |
| `share_links` | Share tokeny. `id`, `clip_id`, `token`, `created_at`. |
| `activity_reports` | Reporty od Discord bota. `id`, `reported_at`, `data` (jsonb). Starší než 5 dní maže trigger. |
| `discord_members` | Kopie členů Discord serveru od bota. `discord_uid` primary key, `username`, `nickname`, `avatar_url`, `updated_at`. |
| `tag_links` | Propojení tagu s Discordem. `id`, `tag_id` (→ `tags`, `ON DELETE CASCADE`), `kind`, `external_id`, `created_at`. |
| `moments` | Multi-POV momenty. `id`, `audio_marks` (jsonb), `created_at`, `updated_at`. |
| `moment_clips` | Klipy v momentu. `clip_id` primary key (→ `clips`, `ON DELETE RESTRICT`: klip je nejvýš v jednom momentu), `moment_id` (→ `moments`, `ON DELETE CASCADE`), `offset_sec`, `volume`. |
| `moment_dismissed` | Odmítnutí kandidáti. `clip_id`, `candidate_id` (obojí → `clips`, `ON DELETE CASCADE`), `created_at`. |

### 17.2 Důležité DB předpoklady

- `users.discord_uid` je primární klíč (tedy unikátní).
- `users.username` je unikátní Discord handle z API, ne display name.
- `users.global_name` je Discord display name. Může obsahovat mezery, diakritiku a emoji.
- `users.username` i `users.global_name` můžou být `NULL`. Při přidání přes `POST /api/user` se uloží jen `discord_uid`; `/callback` jména doplní při prvním loginu. `username IS NULL` = pozvaný, ještě nepřihlášený člen.
- `users` obsahuje `avatar_hash`, ne `avatar_url`. URL se počítá v backendu.
- Discord může vrátit `global_name=null` (člověk nemá zobrazované jméno); sloupec to dovoluje.
- `clips.public_id` je UUID a je unikátní.
- `clips.storage_key` je NOT NULL.
- `share_links.token` je unikátní.
- `tags.label` je unikátní bez ohledu na velikost písmen (index na `lower(label)`; backend spoléhá na `UniqueViolation` → `409`).
- `tag_links` má unikátní dvojici `(kind, external_id)`: jedna věc patří nejvýš jednomu tagu.
- `clips_tags` by měl mít unikátní dvojici `(clip_id, tag_id)`.

### 17.3 Env proměnné

Proměnné se načítají v `config.py` z kořenového `.env` pomocí `load_dotenv(SCRIPT_DIR.parent / ".env", override=True)`. Pro změny CORS uprav `ALLOWED_CORS_ORIGINS` v `config.py`. Nastavení auto-taggingu (`TAG_LINK_KINDS`, `AUTOTAG_IGNORED_GAMES`, `AUTOTAG_TAG_COLORS`) je přímo v `config.py`, ne v `.env`.

| Proměnná | Povinná | Význam |
|---|---|---|
| `DATABASE_URL` | ano | PostgreSQL connection string. |
| `S3_ENDPOINT` | ano | Endpoint S3 úložiště (např. Backblaze B2, Cloudflare R2). |
| `S3_ACCESS_KEY` | ano | S3 access key. |
| `S3_SECRET_KEY` | ano | S3 secret key. |
| `S3_BUCKET` | ano | S3 bucket name. |
| `S3_REGION` | ne | Region úložiště, default `auto` (stačí pro R2). |
| `DISCORD_CLIENT_ID` | ano | Discord OAuth client ID. |
| `DISCORD_CLIENT_SECRET` | ano | Discord OAuth client secret. |
| `ADMIN_UID` | ano (bez ní se backend nespustí) | Discord UID admina, který smí volat `POST /api/user` a `POST /api/user/ban`. |
| `FRONTEND_URL` | doporučeno | Origin frontendu pro CORS. |
| `REDIRECT_URI` | ano | Discord OAuth callback, musí mířit na backend `/callback`. |
| `PUBLIC_BASE_URL` | doporučeno | Základ pro share URL a média. |
| `SPA_REDIRECT_URL` | doporučeno | Základ pro `SPA_PAGE_URL`, 404 stránku a placeholder obrázky. |
| `INSTANCE_NAME` | ne | Jméno party pro klienta (`/health`). |
| `EMBED_TIMEZONE` | ne | Časová zóna datumů v embedu, default `Europe/Prague`. |
| `EMBED_PRESIGN_TTL` | ne | Platnost share stream/thumbnail URL, default `604800`. |
| `EMBED_ACCENT_COLOR_PUBLIC` | ne | Barva embedu pro veřejný klip. |
| `EMBED_ACCENT_COLOR_PRIVATE` | ne | Barva embedu pro soukromý klip. |
| `BOT_API_TOKEN_HASH` | ne (bez ní jsou `/bot/*` vypnuté) | SHA-256 otisk klíče Discord bota (`bot/make_token.py`). |

### 17.4 Soubory, které musí existovat ve frontendu

| Soubor | Význam |
|---|---|
| `frontend/spa.html` | SPA. |
| `frontend/default-thumbnail.jpg` | Fallback pro veřejné klipy bez thumbnailu. |
| `frontend/private-placeholder.jpg` | Placeholder pro soukromé klipy. |
| `frontend/404.html` | Frontendová 404 pro neplatné share odkazy. |

---

## 18. Co backend nedělá a známá omezení

### 18.1 Vlastnictví

Backend záměrně nekontroluje vlastníka u většiny endpointů:

| Endpoint | Kontrola vlastníka |
|---|---|
| `GET /api/clips/search` | ne |
| `GET /api/clip/info` | ne |
| `GET /api/clip/stream` | ne |
| `POST /api/clip/edit` | ne |
| `POST /api/clip/tags` | ne |
| `POST /api/clip/share` | ne |
| `DELETE /api/clip/share` | ano |
| Thumbnail endpointy | ne |
| `DELETE /api/clip/delete` | ano |

To znamená, že jakýkoliv přihlášený uživatel může číst a upravovat cizí klipy. Smazat klip může jen vlastník nebo admin, zrušit jeho share odkaz jen vlastník.

### 18.2 Žádná registrace

`GET /callback` i `POST /callback` povolí jen Discord UID, který už existuje v tabulce `users`. Samoregistrace neexistuje. Uživatele přidává admin přes `POST /api/user` (nebo ručně do DB). Seznam uživatelů vrací `GET /api/users` všem přihlášeným uživatelům.

### 18.3 Žádné CSRF tokeny

Backend nemá CSRF tokeny. Spoléhá na cookie (web `SameSite=Lax`, Activity `SameSite=None; Secure; Partitioned`) a CORS s credentials. FE by neměl vytvářet cross-site formuláře na API.

### 18.4 Cookie podle login flow

Webový `GET /callback` nastavuje `SameSite=Lax` a `Secure`, když `REDIRECT_URI` začíná na `https://`. Na lokálním HTTP je `Secure` vypnuté, aby login fungoval. Activity `POST /callback` nastavuje `SameSite=None; Secure=True; Partitioned=True`, jak vyžaduje iframe Discord Activity.

### 18.5 Rate limiting

Backend neobsahuje rate limiting. Řeší se na Cloudflare. FE by měl počítat s tím, že v produkci může dostat HTML odpověď od Cloudflare.

### 18.6 Žádné API verzování

Cesty neobsahují `/v1`. Při breaking change je potřeba upravit FE i dokumentaci.

### 18.7 Omezení uploadu

- Povolené video formáty: `.mp4`, `.webm`.
- `parts` max. 10000.
- Backend nekontroluje velikost částí ani celkového videa.
- R2 musí mít správně nastavené CORS pro `PUT` a expose `ETag`.
- Thumbnail max. 1 MiB, pouze `jpg/jpeg/png/webp/gif`; přípona i `Content-Type` se určí podle prvních bajtů souboru.

### 18.8 Neplatné UUID

Endpointy s `public_id` / `c` vrací u neplatného UUID `400` `invalid_public_id`. FE by měl vždy posílat platné UUID.

### 18.9 `GET /api/clip/thumbnail` a cookies

`GET /api/clip/thumbnail` je chráněný a vrací `302`. Pokud ho použiješ v `<img src>` cross-origin, prohlížeč musí poslat cookie. Pokud to nefunguje, použij `thumbnail_url` z `/api/clips/search`, které je presigned a nepotřebuje cookies.

### 18.10 Share info neobsahuje ownera

`GET /s/<token>/info` neobsahuje `owner_discord_uid` ani owner profil. Pro ownera je potřeba přihlášené `/api/clip/info` + `/api/user/<uid>`.

### 18.11 Datumy v `/api/clip/info`

Vyřešeno: `/api/clip/info` vrací ISO 8601 jako ostatní endpointy.

### 18.12 Discord Activity a cookies

`POST /callback` používá Activity token exchange a nastavuje cookie `relace` jako `SameSite=None; Secure; Partitioned`, aby fungovala v Discord Activity iframe. Webový `GET /callback` používá `SameSite=Lax` a na https taky `Secure`.

Pokud v konkrétním Activity prostředí cookie nefunguje, je alternativou vracet token v JSON a používat `Authorization: Bearer <token>`; backend tuto variantu zatím neimplementuje.

---

## 19. Checklist pro frontend agenta

- [ ] Všechny requesty na `/api/*` posílají `credentials: "include"`.
- [ ] Login je navigace na `GET /login`, ne `fetch`.
- [ ] Po startu appky se volá `GET /api/me`; `401` znamená nepřihlášený.
- [ ] Callback chyby u `GET /callback` se čtou z `?error=missing_code|token_exchange|profile|not_allowed`.
- [ ] Callback chyby u `POST /callback` se čtou z JSON pole `error`.
- [ ] Activity login volá `POST /callback` s `{ code }` a `credentials: "include"`.
- [ ] Jméno se zobrazuje jako `global_name || username`; handle jako `@username`.
- [ ] Logout aktuálního prohlížeče je `POST /logout`, potom reset stavu a login UI.
- [ ] Logout ze všech zařízení je `POST /api/user/logouteverywhere`.
- [ ] Seznam uživatelů se načítá přes `GET /api/users` (stačí přihlášení).
- [ ] Admin UI pro přidání uživatele používá `POST /api/user` a počítá s `403`/`409`.
- [ ] Seznam klipů používá `GET /api/clips/search` a umí stránkovat přes `cursor` (`next_cursor`).
- [ ] Thumbnail v seznamu bere z `clip.thumbnail_url`.
- [ ] Owner v seznamu bere z `clip.owner`.
- [ ] Detail klipu používá `GET /api/clip/info?c=<public_id>`.
- [ ] Přehrávač používá `GET /api/clip/stream?c=<public_id>` a respektuje `start_time`/`end_time`.
- [ ] Upload používá multipart flow: start → part-url → PUT → complete.
- [ ] U PUT do R2 se čte `ETag` z response headeru a posílá se do complete.
- [ ] R2 CORS povoluje `PUT` a expose `ETag`.
- [ ] Po complete se volá `POST /api/clip/edit` s titulkem a dalšími metadaty.
- [ ] Tagy klipu se nastavují přes `POST /api/clip/tags` s `tag_ids`.
- [ ] Thumbnail se nahrává jedním `POST /api/clip/thumbnail` jako `multipart/form-data` (`public_id` + `file`). Chyby jsou kódy (`thumb.err.code.*`).
- [ ] Thumbnail se maže přes `DELETE /api/clip/thumbnail?c=<public_id>`.
- [ ] Share se vytváří přes `POST /api/clip/share`; `share_url` se kopíruje uživateli.
- [ ] Share se ruší přes `DELETE /api/clip/share?c=<public_id>`; po úspěchu se stará URL přestane zobrazovat.
- [ ] Share stránka načítá `GET /s/<token>/info`.
- [ ] Veřejný share přehrává přes `/s/<token>/stream`.
- [ ] Soukromý share po loginu přehrává přes `/api/clip/stream?c=<public_id>`.
- [ ] Mazání klipu je jen pro vlastníka a admina (`is_admin`); `403` se zobrazí jako „jen majitel nebo admin“.
- [ ] Datumy ze všech endpointů jsou ISO 8601.
- [ ] FE neočekává JSON z `/login`, `GET /callback`, `/s/<token>` ani z redirect endpointů.
- [ ] FE naopak očekává JSON z `POST /callback`.
- [ ] FE má fallback pro ne-JSON odpovědi (Cloudflare HTML).
- [ ] Propojení tagu s Discordem: `links` z `GET /api/tags`, při `409` z `POST /api/tag/link` se ptá na přesun a posílá `force: true`.
- [ ] Přesun klipů mezi tagy: nejdřív náhled `GET /api/tag/migrate`, pak `POST`; smazání zdrojového tagu je zvláštní `DELETE /api/tag`.
- [ ] Auto-tagging posílá `discord_uid` autora klipu (ne přihlášeného) a vrácené tagy jen předvyplní; chybové kódy překládá přes `js/lang/`.


---

## 20. Discord bot a auto-tagging

Discord bot (složka `bot/`) sleduje hlasové kanály jednoho serveru a posílá jejich stav na backend. Auto-tagging z těch reportů navrhuje tagy klipu. Podrobný návrh bota, JSON reportů a výpočet auto-taggingu je v `bot/README.md`.

### 20.1 Autentizace bota

- Bot posílá `Authorization: Bearer <BOT_API_TOKEN>`.
- Backend zná jen SHA-256 otisk (`BOT_API_TOKEN_HASH` v `.env`) a porovná ho přes `hmac.compare_digest` (`bot_required` v `auth_helpers.py`).
- Bez hlavičky, se špatným klíčem nebo bez nastaveného `BOT_API_TOKEN_HASH` vrací `401 {"error": "unauthenticated"}`.
- Cookie `relace` se tu nepoužívá; bot nikdy nevolá `/api/*` a uživatelé nemůžou volat `/bot/*`.

### 20.2 Endpointy pro bota

| Metoda | Cesta | Body / odpověď |
|---|---|---|
| `POST` | `/bot/reportactivity` | Body `{"users": [{"discord_uid", "channel_id", "muted", "deafened", "games": [{"id", "name"}]}]}` (celý stav všech hlasových kanálů). Odpověď `200 {"ok": true}`. Čas doplní DB. |
| `POST` | `/bot/members` | Body `{"members": [{"discord_uid", "username", "nickname", "avatar_url"}]}` (celý seznam, přepíše tabulku). `avatar_url` musí začínat `https://cdn.discordapp.com/`. Odpověď `200 {"ok": true, "members": 42}`. |
| `GET` | `/bot/stats` | Odpověď `200 {"clips": 248}` (počet všech klipů, i soukromých). |

Chyby: `400` (`invalid_json`, `invalid_users`, `invalid_members`), `401` (viz 20.1).

### 20.3 `POST /api/autotag`

Navrhne tagy pro klip: hru, kterou autor hrál, a lidi, kteří s ním byli ve voicu. Na klip nic neukládá; FE vrácené tagy jen předvyplní a uloží je s klipem. Chybějící tagy (pro hru nebo člověka) ale vytvoří a propojí hned.

**Auth:** ano (cookie). Smí ho volat kdokoliv přihlášený, i pro cizí klip.

**Body:**

```json
{
  "discord_uid": "123456789012345678",
  "start": "2026-11-27T18:24:00Z",
  "end": "2026-11-27T18:25:00Z"
}
```

- `discord_uid` = autor klipu (u úpravy klipu majitel, ne přihlášený).
- `start`, `end` = ISO 8601 čas **s časovým pásmem** (`Z` nebo `+01:00`; bez pásma → `invalid_time`). Musí platit `start < end` a rozsah nejvýš 1 hodina.
- Upload: `end` = datum změny souboru, `start` = `end − délka videa`. Úprava: `end` = `clipped_at`, `start` = `end − délka` (ořez se ignoruje).

**Úspěch `200`:** tag objekty (bez `links`).

```json
{
  "tags": [
    { "id": 3, "label": "Valorant", "category": "games", "text_color": "#ffffff", "background_color": "#1d4ed8" },
    { "id": 1, "label": "Petík", "category": "members", "text_color": "#ffffff", "background_color": "#6a3eff" }
  ],
  "voice": { "with_others": true, "listening": true, "same_game": false }
}
```

`voice` říká, co měl autor s ostatními ve voicu společného. Klient pro Windows podle toho pozná, jestli má klip poslat sám:
- `with_others`: ve stejném kanálu byl ještě někdo,
- `listening`: ještě někdo tam byl a autor nebyl ohlušený,
- `same_game`: někdo další v kanálu hrál stejnou hru jako autor.

Když nic nenajde (bot neběžel, rozsah je starší než 5 dní, autor nebyl ve voicu), je `tags` prázdné a ve `voice` je všechno `false`.

**Chyby:** `error` je kód (ne česká věta), FE ho překládá (`autotag.error.<kód>` v `js/lang/`).

| Status | `error` | Význam |
|---|---|---|
| `400` | `invalid_discord_uid` | `discord_uid` není Discord ID. |
| `400` | `invalid_time` | `start` nebo `end` chybí nebo není platný čas. |
| `400` | `invalid_range` | `start >= end` nebo rozsah delší než 1 hodina. |
| `401` | | Nepřihlášený. |
| `500` | `autotagging_failed` | Chyba při hledání nebo vytváření tagů. |

---

## 21. Multi-POV (momenty)

Moment = víc klipů stejné chvíle natočené z různých pohledů. V UI se jmenuje **multiclip**. Kód je v `backend/moments.py`, tabulky `moments`, `moment_clips` a `moment_dismissed` (viz `deploy/initdb/schema.sql`, migrace `deploy/migrations/2026-12-02_multipov.sql`).

### 21.1 Pojmy

| Pojem | Význam |
|---|---|
| `offset` | Kde na ose momentu začíná video klipu (jeho 0. sekunda, **bez ohledu na ořez**). Osa začíná nulou u klipu, který začíná nejdřív. Žádný klip není „hlavní“. |
| `volume` | Hlasitost klipu v multi-POV, celé číslo 0–100. |
| `audio_marks` | Střih zvuku `[{ "t": 8.4, "c": "<public_id>" }]` seřazený podle `t`: od času `t` (sekundy na ose) hraje zvuk klipu `c`. Před první značkou, a když klip `c` v tu chvíli nenahrává, hraje klip, který začal nejdřív. |
| kandidát | Klip (i od stejného člověka) se `status = "ready"`, jehož čas (`clipped_at − duration` … `clipped_at`) se překrývá s klipem nebo momentem, s rezervou `MOMENT_CANDIDATE_WINDOW_SEC` (60 s) na obě strany. |
| `clipped_at` | Okamžik, kdy se klip uložil = **konec** videa. |

Upravovat momenty i odmítat kandidáty smí kdokoli přihlášený. Pro nepřihlášené (share odkazy) multi-POV není.

### 21.2 Moment a kandidáti v `GET /api/clip/info`

Odpověď `/api/clip/info` má navíc:

```json
{
  "moment": {
    "id": 7,
    "audio_marks": [{ "t": 8.4, "c": "bbbbbbbb-…" }],
    "clips": [
      {
        "public_id": "aaaaaaaa-…",
        "title": "Ace v poslední rundě",
        "filename": "clip.mp4",
        "duration": 20.0,
        "start_time": 0.0,
        "end_time": 20.0,
        "clipped_at": "2026-11-04T18:00:30+00:00",
        "uploaded_at": "2026-11-04T18:01:30+00:00",
        "can_be_public": true,
        "owner": { "discord_uid": "…", "username": "…", "global_name": "…", "avatar_url": "…" },
        "offset": 0.0,
        "volume": 100
      }
    ]
  },
  "candidates": [
    { "…stejná pole klipu jako výše bez offset/volume…": "",
      "moment_id": null,
      "dismissed": false }
  ]
}
```

- `moment` je `null`, když klip v žádném momentu není. `moment.clips` jsou seřazené podle `offset`.
- `candidates`:
  - klip **v momentu**: kandidáti celého momentu (překryv s kterýmkoli jeho klipem), jen klipy, které v žádném momentu nejsou (`moment_id` je vždy `null`),
  - klip **mimo moment**: kandidáti můžou být i z momentu (`moment_id` je jeho ID) → FE nabídne „Přidat do multi-POV“,
  - `dismissed: true` = odmítnutý kandidát (FE ho ukáže v seznamu „Skryté“, odkud jde vrátit). Počet pro přehrávač = kandidáti s `dismissed: false`.
- `clipped_at` v `moment` a `candidates` je ISO 8601.
- Náhled (`thumbnail_url`) se neposílá, FE ho bere z `/api/clips/search`.

### 21.3 `POST /api/moment` a `PUT /api/moment?id=<id>`

Založí moment / přepíše celý moment (bez verzí a kontroly souběhu, poslední vyhrává).

```json
{
  "clips": [
    { "public_id": "aaaaaaaa-…", "offset": 4.0, "volume": 100 },
    { "public_id": "eeeeeeee-…", "offset": 0.0, "volume": 80 }
  ],
  "audio_marks": [{ "t": 9.0, "c": "aaaaaaaa-…" }]
}
```

- Aspoň 2 klipy, nejvýš `MOMENT_MAX_CLIPS` (12). `volume` je nepovinné (výchozí 100), `audio_marks` taky (výchozí `[]`).
- Klipy se nemusí překrývat, ale mezi nimi smí být mezera nejvýš `MOMENT_MAX_GAP_SEC` (20 s). Přehrávač ji přeskočí. Počítá se z `offset` a ořezu (`start_time`–`end_time`), ne z `clipped_at`.
- `PUT` odebere klipy, které v těle nejsou. Zrušení momentu = `DELETE`, ne `PUT` s jedním klipem.

**Úspěch:** `POST` → `201 {"id": 7}`, `PUT` → `200 {"id": 7}`.

**Chyby** (`{"error": "<kód>", …}`):

| Status | `error` | Význam |
|---|---|---|
| `400` | `too_few_clips` | Méně než 2 klipy. |
| `400` | `too_many_clips` | Víc než `max` klipů (`"max": 12`). |
| `400` | `invalid_clip` | Klip není objekt nebo neplatné `public_id`. |
| `400` | `duplicate_clip` | Stejný klip dvakrát (`"clip"`). |
| `400` | `invalid_offset` | `offset` není číslo (`"clip"`). |
| `400` | `invalid_volume` | `volume` není celé číslo 0–100 (`"clip"`). |
| `400` | `invalid_audio_marks` | Špatný tvar značek nebo značka na klip mimo moment. |
| `400` | `gap_too_long` | Před klipem `"clip"` je mezera delší než `max` sekund (`"max": 20`). |
| `400` | `clip_not_ready` | Klip nemá délku. |
| `400` | `invalid_moment_id` | `PUT`: `id` není číslo. |
| `404` | `clip_not_found` | Klip `"clip"` neexistuje. |
| `404` | `moment_not_found` | `PUT`: moment neexistuje. |
| `409` | `clip_in_moment` | Některý klip už je v jiném momentu (někdo ho mezitím propojil). Vrací jen `{"error": "clip_in_moment"}`, FE si stav načte znovu přes `/api/clip/info`. |

### 21.4 `DELETE /api/moment?id=<id>`

Zruší moment, klipy zůstanou. **Úspěch:** `200 {"id": 7}`. **Chyby:** `400 invalid_moment_id`, `404 moment_not_found`.

### 21.5 Odmítnutí kandidáta

`POST /api/moment/dismiss`:

```json
{ "clip": "<public_id klipu, na který se díváš>", "candidates": ["<public_id>", "…"] }
```

`DELETE /api/moment/dismiss?clip=<public_id>&candidate=<public_id>&candidate=…` vrátí odmítnuté. Smaže odmítnutí vůči `clip` i vůči všem ostatním klipům jeho momentu.

- Kandidát je skrytý, když je odmítnutý vůči kterémukoli klipu momentu (v obou směrech dvojice).
- Odmítnout dvakrát není chyba.
- **Úspěch:** `200 {"dismissed": […]}` / `200 {"restored": […]}`. **Chyby:** `400 invalid_request`, `404 clip_not_found`.

### 21.6 Mazání klipu v momentu

`DELETE /api/clip/delete` klip v momentu odmítne (`409 clip_in_moment`) ještě před mazáním souborů. FE ho nejdřív z momentu odebere:

1. zůstanou aspoň 2 klipy → `PUT /api/moment` bez něj (posuny od nuly, bez jeho značek); když je mezi zbylými klipy moc velká mezera (`gap_too_long`) → `DELETE /api/moment`,
2. zůstal by 1 klip → `DELETE /api/moment`,
3. potom `DELETE /api/clip/delete`.

### 21.7 Konfigurace (`backend/config.py`)

| Konstanta | Výchozí | Význam |
|---|---|---|
| `MOMENT_CANDIDATE_WINDOW_SEC` | `60` | Rezerva při hledání kandidátů (s, na každou stranu). |
| `MOMENT_MAX_GAP_SEC` | `20` | Nejdelší mezera mezi klipy při uložení. |
| `MOMENT_MAX_CLIPS` | `12` | Nejvíc klipů v momentu. |

Na FE je v `frontend/js/config.js` `multiPovDateFixSec` (2 s): o kolik se musí čas klipnutí lišit od času ze srovnání, aby editor nabídl jeho opravu (přes `POST /api/clip/edit` s `clipped_at`).
