# Soubory pro Docker

Návod pro uživatele je v [`docs/DEPLOYMENT.md`](../docs/DEPLOYMENT.md). Stack popisuje `compose.yaml` v kořeni repa.

## Naše instance (Pages + Azure Postgres)
V `.env` nech `COMPOSE_PROFILES` bez `db` (stačí prázdné, nebo `bot`). Pak běží jen backend a tunel. Web není součást stacku, staví ho Cloudflare přes `build.sh`.
S profilem `bot` patří `DISCORD_BOT_TOKEN`, `DISCORD_GUILD_ID` a `BOT_API_TOKEN` do kořenového `.env` (Docker nečte `bot/.env`).

- Spuštění / aktualizace z kořene repa: `git pull && docker compose up -d --build`
- `.env`: `DATABASE_URL` (Azure), `FRONTEND_URL`, `SPA_REDIRECT_URL`, `PUBLIC_BASE_URL`, `REDIRECT_URI`, `TUNNEL_TOKEN` a ostatní jako dřív.
- Tunel: `api.clipshare.tech` → **HTTP** `backend:8080`.
- Firewall Azure databáze musí pustit IP serveru.
- Stejný `TUNNEL_TOKEN` na dvou strojích naráz rozdělí provoz mezi oba.
- Ověření: `https://api.clipshare.tech/health` (200 = DB i R2 jedou).

## Databáze
`initdb/` se spustí jen při prvním vytvoření přibalené DB (`schema.sql`, pak `zz-admin.sh` přidá `ADMIN_UID`).
Externí DB: `psql "$DATABASE_URL" -f deploy/initdb/schema.sql`.
Aktualizace po vydání: `updates/` + `migrate.sh` (služba `migrate` v compose), viz [`updates/README.md`](updates/README.md).
