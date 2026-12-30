# Soubory pro Docker

Návod pro uživatele je v [`docs/DEPLOYMENT.md`](../docs/DEPLOYMENT.md). Stack popisuje `compose.yaml` v kořeni repa.

## Vlastní (externí) databáze
V `.env` nech `COMPOSE_PROFILES` bez `db` (stačí prázdné, nebo `bot`) a do `DATABASE_URL` dej svoji databázi. Pak běží jen backend a tunel. Web není součást stacku, staví ho Cloudflare přes `build.sh`.
S profilem `bot` patří `DISCORD_BOT_TOKEN`, `DISCORD_GUILD_ID` a `BOT_API_TOKEN` do kořenového `.env` (Docker nečte `bot/.env`).

- Spuštění / aktualizace z kořene repa: `git pull && docker compose up -d --build`
- Tunel: adresa API → **HTTP** `backend:8080`.
- Firewall databáze musí pustit IP serveru.
- Stejný `TUNNEL_TOKEN` na dvou strojích naráz rozdělí provoz mezi oba.
- Ověření: `https://<adresa API>/health` (200 = DB i úložiště jedou).

## Databáze
`initdb/` se spustí jen při prvním vytvoření přibalené DB (`schema.sql`, pak `zz-admin.sh` přidá `ADMIN_UID`).
Externí DB: `psql "$DATABASE_URL" -f deploy/initdb/schema.sql`.
Aktualizace po vydání: `updates/` + `migrate.sh` (služba `migrate` v compose), viz [`updates/README.md`](updates/README.md).
