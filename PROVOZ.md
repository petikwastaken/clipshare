# Provoz Clipshare – jak co spouštět

## Porty (dohoda)
| Režim | Backend | Frontend |
|---|---|---|
| **Lokální vývoj** | `127.0.0.1:5000` (https, `cert.pem`) | `https://127.0.0.1:8080` (`dev-server.py`) |
| **Veřejný (tunel / Docker)** | `8080` | Cloudflare Pages (`clipshare.tech`) |

`frontend/js/core.js` volá lokálně API na `:5000` (`localApiPort` v `frontend/js/config.js`). Backend má port napevno v `backend.py` (8080), takže pro lokální vývoj ho musíš dočasně přepnout na 5000.

## Tři režimy
| Režim | Co spustit | `.env` |
|---|---|---|
| **1. Lokální vývoj** | `python backend.py` v `backend/` (port 5000) a `python3 dev-server.py` ve `frontend/`. Vše na `127.0.0.1` (ne `localhost`, cookie je SameSite=Lax). | Lokální URL (blok „Lokální vývoj“ v `.env.example`). |
| **2. Dev s doménou** | `./dev.sh` (backend na 8080 + `cloudflared` s tokenem z `.env`). Frontend je na `clipshare.tech`. | Produkční URL + `TUNNEL_TOKEN`. |
| **3. Produkce (Docker)** | `cd deploy && docker compose --env-file ../.env up -d --build` | Produkční URL + `TUNNEL_TOKEN`. |

## Cloudflare Tunnel – nastavení služby
V Zero Trust u hostname `api.clipshare.tech` je jen **jedna** služba, proto se musí měnit podle režimu:
- Režim 2 (`dev.sh`): `https://localhost:8080` + zapnout *No TLS Verify* (backend má vlastní certifikát).
- Režim 3 (Docker): `http://backend:8080` (gunicorn běží bez TLS).

Chceš-li přepínat bez klikání, vytvoř dva tunely (každý s vlastním tokenem a hostname).

## Po změně frontendu
Zvedni `?v=` u skriptů a CSS v `spa.html`:
`sed -i -E "s#\?v=[0-9]{12}#?v=$(date +%Y%m%d%H%M)#g" frontend/spa.html frontend/index.html frontend/404.html`

## Databáze
`deploy/initdb/schema.sql` je jen schéma pro **novou prázdnou** databázi (jednou, ručně):
`psql "$DATABASE_URL" -f deploy/initdb/schema.sql`
Pak přidej aspoň jednoho uživatele: `INSERT INTO users (discord_uid) VALUES ('TVOJE_DISCORD_ID');`
Docker ho sám nepoužívá, DB je externí (Azure Postgres).

## Discord bot
Bot (`bot/`) běží zvlášť, kdekoliv s internetem, a volá backend přes `api.clipshare.tech`. Podrobně v `bot/README.md`.
- Jednou: `python3 bot/make_token.py`. `BOT_API_TOKEN` patří do `bot/.env`, `BOT_API_TOKEN_HASH` do `.env` backendu. Pak restartuj backend.
- Spuštění: `cd bot && source .venv/bin/activate && python bot.py`.
- Bot potřebuje běžící backend i tunel. Když v logu bota vidíš `530`, neběží `cloudflared` nebo backend (režim 2: `./dev.sh`). Bot to sám zkouší znovu.
- Tabulky bota (`activity_reports`, `discord_members`, `tag_links`) přidává do existující DB `deploy/migrations/2026-11-24_bot_autotag.sql`.

## Discord Activity
URL Mappings v Developer Portalu: `/backend` → `api.clipshare.tech`, `/r2` → R2 host, `/` → `clipshare.tech` (kořen vždy poslední). Při změně úložiště uprav i `frontend/js/config.js` (`storageHost`).

## Vlastní nasazení (jiná doména)
Frontend: uprav jen `frontend/js/config.js` (`domain`, `apiUrl`, `storageHost`, `discordClientId`, `defaultLanguage`).
Backend: `.env` (FRONTEND_URL, SPA_REDIRECT_URL, PUBLIC_BASE_URL, REDIRECT_URI, DISCORD_CLIENT_ID).
Úvodní stránka (`index.html`) a `404.html` berou doménu z `config.js` a texty z `js/lang/` (klíče `land.*`, `nf.*`).
