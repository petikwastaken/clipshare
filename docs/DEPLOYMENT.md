# Self-hosting Clipshare

From a fresh Debian server to your own Clipshare in about 20 minutes. Most of that is clicking through the Discord and Cloudflare dashboards; the server part is one script.

## What you need

- A server with **Debian 13** (or 12) and root access. A home PC, a small VPS or a 64-bit Raspberry Pi is enough.
- A **domain managed by Cloudflare** (its nameservers point to Cloudflare).
- A **Cloudflare account with R2** enabled (R2 asks for a payment method, even on the free tier).
- A **Discord account**. Everyone signs in with Discord.

You do **not** need a public IP, port forwarding or TLS certificates.

The examples use `example.com` for the website and `api.example.com` for the API. Both must be under the same domain, otherwise sign-in will not work. On a subdomain, use for example `clips.example.com` and `clips-api.example.com`.

Keep a text file open while you go: steps 1–3 give you the values the script asks for.

## 1. Discord application

1. Open the [Discord Developer Portal](https://discord.com/developers/applications) → **New Application**.
2. **OAuth2**: copy the **Client ID** and **Client Secret**.
3. **OAuth2 → Redirects**: add `https://api.example.com/callback` and save.
4. Your user ID: in Discord enable **Settings → Advanced → Developer Mode**, right-click your name → **Copy User ID**.

**Only if you want the bot** (it tags clips automatically based on who was in voice and which game they played; tell your members before enabling it):

1. **Bot → Reset Token**: copy the token.
2. Same page: enable **Server Members Intent** and **Presence Intent**.
3. **OAuth2 → URL Generator**: scopes `bot` and `applications.commands`, permission **View Channels**. Open the generated link to invite the bot.
4. Right-click your server → **Copy Server ID**.

## 2. Storage (Cloudflare R2)

1. Cloudflare dashboard → **R2** → create a bucket named `clipshare`. Keep it private.
2. Create an **API token** with **Object Read & Write** for that bucket. Copy the **Access Key ID**, **Secret Access Key** and the **S3 endpoint** (`https://<account-id>.r2.cloudflarestorage.com`).
3. Bucket → **Settings → CORS Policy**: paste this, with your website address.

```json
[
  {
    "AllowedOrigins": ["https://example.com"],
    "AllowedMethods": ["GET", "HEAD", "PUT"],
    "AllowedHeaders": ["*"],
    "ExposeHeaders": ["ETag"],
    "MaxAgeSeconds": 3600
  }
]
```

## 3. Cloudflare Tunnel

Cloudflare **Zero Trust → Networks → Tunnels** → create a **Cloudflared** tunnel. Copy the **token**: the long string at the end of the install command Cloudflare shows you. Do not run that command, Clipshare starts the tunnel itself.

## 4. Install

On the server, as root:

```bash
apt update && apt install -y git
git clone https://github.com/petikwastaken/clipshare.git
cd clipshare
./setup.sh
```

The script installs Docker if it is missing, asks for the values from steps 1–3, generates the passwords, and starts everything: backend, database, website, tunnel and optionally the bot. It all starts again automatically after a reboot.

## 5. Point your domain to the server

Back in your tunnel, add two **public hostnames**:

| Public hostname | Service type | URL |
|---|---|---|
| `api.example.com` | HTTP | `backend:8080` |
| `example.com` | HTTP | `web:80` |

If Cloudflare says a DNS record already exists, delete the old record first.

## 6. Sign in

Open `https://example.com` and sign in with Discord. You are the admin. Add your friends under **People** using their Discord user IDs, then upload a short clip to check that everything works.

As the operator you are responsible for the privacy policy and terms of your instance: review `frontend/privacy.html` and `frontend/terms.html`.

---

## Everyday commands

Run these in the `clipshare` folder.

| Task | Command |
|---|---|
| Status | `docker compose ps` |
| Logs | `docker compose logs -f backend` (or `bot`, `tunnel`, `web`, `db`) |
| Apply a change in `.env` | `docker compose up -d` |
| Update | `git pull && docker compose up -d --build` |
| Stop | `docker compose down` |
| Back up the database | `docker compose exec -T db pg_dump -U clipshare clipshare > backup.sql` |

> `docker compose down -v` also **deletes the database**.

Back up before updating, and keep a copy of `backup.sql` and `.env` off the server. Videos stay in R2.

If an update adds a file to `deploy/migrations/`, run it once:

```bash
docker compose exec -T db psql -U clipshare -d clipshare -v ON_ERROR_STOP=1 < deploy/migrations/FILE.sql
```

## Optional: Discord Activity

To open Clipshare inside Discord: Developer Portal → your application → enable **Activities**, then add these **URL Mappings** (root last):

| Prefix | Target |
|---|---|
| `/backend` | `api.example.com` |
| `/r2` | `<account-id>.r2.cloudflarestorage.com` |
| `/` | `example.com` |

## Optional: enable the bot later

Do the bot steps in section 1. Then create a key:

```bash
token=$(openssl rand -hex 32)
echo "BOT_API_TOKEN=$token"
echo "BOT_API_TOKEN_HASH=$(printf %s "$token" | sha256sum | cut -d' ' -f1)"
```

Add both lines to `.env` together with `DISCORD_BOT_TOKEN=…` and `DISCORD_GUILD_ID=…`, set `COMPOSE_PROFILES=db,web,bot`, and run `docker compose up -d --build`.

## Advanced: external database or frontend hosting

`COMPOSE_PROFILES` in `.env` controls the optional parts:

- **Your own PostgreSQL:** remove `db`, set `DATABASE_URL=postgresql://user:password@host:5432/database`, and load `deploy/initdb/schema.sql` into the empty database. Then add yourself: `INSERT INTO users (discord_uid) VALUES ('YOUR_ID');`
- **Frontend elsewhere** (for example Cloudflare Pages): remove `web`, edit `frontend/js/config.js` in your fork, and deploy with build command `bash build.sh` and output directory `dist`.

## Troubleshooting

| Symptom | What to check |
|---|---|
| The script says the backend is not healthy | R2 endpoint, keys and bucket name in `.env`. Then `docker compose logs backend`. |
| Cloudflare error 502 or 530 | `docker compose ps`: are `tunnel`, `backend` and `web` running? Are the hostnames in step 5 exact? |
| Discord: invalid redirect URI | The redirect in step 1 must be `https://<API domain>/callback`. |
| `not_allowed` after sign-in | Your Discord ID is not a user. It is added from `ADMIN_UID` only when the database is first created. |
| Signed in, then immediately signed out | Website and API are on different domains. |
| Upload fails | The CORS policy from step 2: exact website address, `ExposeHeaders: ["ETag"]`. |
| The bot does not connect | Both intents in step 1 are enabled. |

If you mistyped `ADMIN_UID` during setup, fix it in `.env`, run `docker compose up -d`, and add yourself:

```bash
docker compose exec db psql -U clipshare -d clipshare -c "INSERT INTO users (discord_uid) VALUES ('YOUR_ID')"
```
