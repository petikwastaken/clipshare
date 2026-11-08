# Nasazení backendu (Docker + Cloudflare Tunnel)

Frontend běží na Cloudflare Pages. V Dockeru je jen **backend** a **cloudflared** (tunnel).
Databáze je externí (Azure Postgres), videa a náhledy v R2. Díky tunelu jde stejný stack pustit
kdekoli s Dockerem a odchozím internetem – bez veřejné IP, otevřených portů, routeru a origin certifikátu.

## Jednorázově v Cloudflare
1. Zero Trust → Networks → Tunnels → Create tunnel (Cloudflared) → zkopíruj **token**.
2. Public hostname: `api.clipshare.tech` → Service **HTTP** `backend:8080`.
   (Starý A záznam na domácí IP smaž, tunnel si vytvoří vlastní CNAME.)
3. Do kořenového `.env` přidej `TUNNEL_TOKEN=…` a produkční URL (FRONTEND_URL, SPA_REDIRECT_URL, PUBLIC_BASE_URL, REDIRECT_URI).

## Spuštění
```bash
cd deploy
docker compose --env-file ../.env up -d --build
docker compose logs -f
```
Ověření: `https://api.clipshare.tech/health` (200 = DB i R2 jedou, 503 = jedno z nich ne).

## Databáze
- `DATABASE_URL` míří na Azure Postgres. **Firewall databáze musí pustit IP stroje, kde kontejner běží**
  (při přesunu na jiný server ji přidej, jinak spojení vyprší).
- `initdb/schema.sql` je jen schéma pro novou prázdnou DB (`psql "$DATABASE_URL" -f initdb/schema.sql`).
  Do `users` je potřeba vložit aspoň jednoho uživatele: `INSERT INTO users (discord_uid) VALUES ('TVOJE_DISCORD_ID');`

## Provoz
```bash
git pull && docker compose --env-file ../.env up -d --build     # aktualizace
docker compose logs -f backend
```
Stejný `TUNNEL_TOKEN` jde pustit na víc strojích naráz – Cloudflare provoz rozdělí (záložní běh zdarma).

Zbytky po starém řešení (`Caddyfile`, `certs/`) už nejsou potřeba, můžeš je smazat.
