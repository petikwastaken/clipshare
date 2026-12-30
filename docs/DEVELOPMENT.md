# Development notes (the author's instance)

Self-hosting guide: [DEPLOYMENT.md](DEPLOYMENT.md).

## Modes
| Mode | Start | Backend | Tunnel service |
|---|---|---|---|
| Local development | `python backend.py` in `backend/` + `python3 dev-server.py` in `frontend/` | `https://127.0.0.1:5000` | none |
| Development on the domain | `./dev.sh` | `https://localhost:8080` | `https://localhost:8080` + *No TLS Verify* |
| Docker | `docker compose up -d --build` in the repo root | `backend:8080` | `http://backend:8080` |

- `backend.py` has port 8080 hardcoded; switch it to 5000 for local development.
- Open everything on `127.0.0.1` (not `localhost`) and use local URLs in `.env` (see `.env.example`). The frontend is at `https://127.0.0.1:8080`.
- Never run the same `TUNNEL_TOKEN` on two machines at once, traffic would be split between them. Use a second tunnel for development.
- Local HTTPS uses `backend/cert.pem` and `backend/key.pem`. Both are ignored by git.

## Frontend
Cloudflare builds it from GitHub (`bash build.sh`, config in `wrangler.jsonc`). After changing JS or CSS, bump `?v=`:

`sed -i -E "s#\?v=[0-9]{12}#?v=$(date +%Y%m%d%H%M)#g" frontend/spa.html frontend/index.html frontend/404.html frontend/activity.html`

## Database
The backend uses the PostgreSQL from `DATABASE_URL` in `.env`.
- `deploy/migrations/` are old changes from before the release, already part of `deploy/initdb/schema.sql`. Do not add new ones.
- A new change: only add a file to `deploy/updates/`, it is applied automatically ([rules](../deploy/updates/README.md)).

## Bot
In Docker it is the `bot` profile, with variables in the root `.env`. By hand: `cd bot && source .venv/bin/activate && python bot.py` (variables in `bot/.env`).
`530` in the bot log means the tunnel or the backend is not running. Details in `bot/README.md`.

## Discord Activity
URL Mappings: `/backend` → `api.clipshare.tech`, `/s3` → storage host (R2/B2), `/games` → game-list proxy (see `DEPLOYMENT.md`), `/` → `clipshare.tech` (root last).
When the storage changes, also update `storageHost` in `frontend/js/config.js`.
