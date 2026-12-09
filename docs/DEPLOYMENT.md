# Self-hosting Clipshare

From a fresh Debian server to your own Clipshare in about 20 minutes. Most of that is clicking through the Discord and Cloudflare dashboards; the server part is one script. The server runs the backend, database, tunnel and optional bot; the website is hosted on Cloudflare.

## What you need

- A server with **Debian 13** (or 12) and root access. A home PC, a small VPS or a 64-bit Raspberry Pi is enough.
- A **domain managed by Cloudflare** (its nameservers point to Cloudflare).
- A **Cloudflare account** (free).
- **S3 storage** for the videos: Backblaze B2 (recommended, cheapest), Cloudflare R2, or your own S3 server.
- A **Discord account**. Everyone signs in with Discord.

You do **not** need a public IP, port forwarding or TLS certificates.

The examples use `example.com` for the website and `api.example.com` for the API. Both must be under the same domain, otherwise sign-in will not work. On a subdomain, use for example `clips.example.com` and `clips-api.example.com`.

Keep a text file open while you go: steps 1–3 give you the values the script asks for.

## 1. Discord application

1. Open the [Discord Developer Portal](https://discord.com/developers/applications) → **New Application**.
2. **OAuth2**: copy the **Client ID** and the **Client Secret** (**Reset Secret** shows it). Write both down, `setup.sh` asks for them.
3. **OAuth2 → Redirects**: add `https://api.example.com/callback` and `https://example.com`, then save. Use your own domain. The `127.0.0.1` addresses in the picture are only for development.

<img src="images/discord-oauth2.png" alt="OAuth2 page with the two required redirects marked" width="800">

4. **General Information** (optional but recommended): set an app icon, **Terms of Service URL** `https://example.com/terms` and **Privacy Policy URL** `https://example.com/privacy`.

<img src="images/discord-general.png" alt="General Information with terms and privacy links" width="800">

5. Your user ID: in Discord enable **Settings → Advanced → Developer Mode**, right-click your name → **Copy User ID**. Write it down.

**Only if you want the bot** (it tags clips automatically based on who was in voice and which game they played; tell your members before enabling it):

1. **Bot**: **Reset Token** and write the token down. Enable **Presence Intent** and **Server Members Intent**, then save.

<img src="images/discord-bot.png" alt="Bot page with Presence and Server Members intents enabled" width="800">

2. **Installation**: only **Guild Install**, **Discord Provided Link**, scopes `applications.commands` and `bot`, permission **View Channels**. Save, then open the install link and add the bot to your server.

<img src="images/discord-installation.png" alt="Installation page with scopes and the View Channels permission" width="800">

3. Right-click your server → **Copy Server ID**. Write it down.

## 2. Storage

Pick **one**: 2A Backblaze B2, 2B Cloudflare R2, or 2C your own server. At the end you need five values:

| `setup.sh` asks for | Name in `.env` | Backblaze B2 | Cloudflare R2 |
|---|---|---|---|
| Endpoint | `R2_ENDPOINT` | `https://` + the bucket's **Endpoint** | **S3 endpoint** of the token |
| Access key ID | `R2_ACCESS_KEY` | **keyID** | **Access Key ID** |
| Secret key | `R2_SECRET_KEY` | **applicationKey** | **Secret Access Key** |
| Bucket name | `R2_BUCKET` | your bucket name | your bucket name |
| Region | `S3_REGION` | the middle of the endpoint, e.g. `eu-central-003` | `auto` |

The names start with `R2_` even when you use another provider.

### 2A. Backblaze B2

Create a Backblaze account with B2 Cloud Storage. Add a payment method and set the spending caps to fit your usage.

**Bucket.** **Buckets → Create a Bucket**. The name must be unique among all Backblaze users, so choose your own, for example `clips-yourname`. Files are **Private**, Object Lock **disabled**.

<img src="images/b2-create-bucket.png" alt="Create a Bucket: private, object lock disabled" width="450">

Note the **Endpoint** shown on the bucket, for example `s3.eu-central-003.backblazeb2.com`.

**Delete old versions.** On the bucket open **Lifecycle Settings** and choose **Keep only the last version of the file**. Without this, deleted clips stay stored and you keep paying for them.

<img src="images/b2-lifecycle.png" alt="Lifecycle Settings: keep only the last version of the file" width="450">

**Application key.** **Application Keys → Add a New Application Key**: access to **your bucket only**, **Read and Write**, other fields empty.

<img src="images/b2-application-key.png" alt="Add Application Key: one bucket, read and write" width="450">

After **Create New Key** you see this (your values will differ):

```
Success! Your new application key has been created. It will only appear here once.
keyID:           003xxxxxxxxxxxxxxxxxxxxxx
keyName:         clipshare
applicationKey:  K003xxxxxxxxxxxxxxxxxxxxxxxxxxx
```

**Write down now**, you will type these into `setup.sh`. The applicationKey is never shown again; treat it like a password.

| Write down | Example |
|---|---|
| keyID | `003…` |
| applicationKey | `K003…` |
| Bucket name | `clips-yourname` |
| Endpoint | `https://s3.eu-central-003.backblazeb2.com` |
| Region | `eu-central-003` |

**CORS rules.** The browser uploads straight to Backblaze, so the bucket must allow your website. The presets in the web page are not enough to rely on; set a custom rule with the Backblaze command line tool. On your server (or any Linux computer), with your website address and bucket name:

```bash
cat > cors.json <<'JSON'
[
  {
    "corsRuleName": "clipshare",
    "allowedOrigins": ["https://example.com"],
    "allowedHeaders": ["*"],
    "allowedOperations": ["s3_get", "s3_head", "s3_put"],
    "exposeHeaders": ["ETag"],
    "maxAgeSeconds": 3600
  }
]
JSON
curl -fsSL -o b2 https://github.com/Backblaze/B2_Command_Line_Tool/releases/latest/download/b2-linux
chmod +x b2
./b2 account authorize
./b2 bucket update --cors-rules "$(cat cors.json)" YOUR_BUCKET
./b2 account clear
```

What happens:

- `./b2 account authorize` asks for a key ID and an application key. Use the **Master Application Key** here, because the key you made for Clipshare may not change bucket settings. On the **Application Keys** page, **Generate New Master Application Key** shows it (once). This disables any previous master key.
- `./b2 bucket update` sets the rule. Check it with `./b2 bucket get YOUR_BUCKET`: the output should contain `corsRules` with your website.
- `./b2 account clear` forgets the master key on this computer.

Never put the master key into Clipshare. The **CORS Rules** window on the website now says that custom rules are in place; leave it as it is.

### 2B. Cloudflare R2

R2 asks for a payment method, even on the free tier.

1. Cloudflare dashboard → **R2** → create a bucket. Keep it private.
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

### 2C. Your own S3 server

Any S3 compatible storage should work, but it has not been tested. It must be reachable **from the internet over HTTPS**, because browsers download and upload videos directly. It needs the same CORS rule as above (`GET`, `HEAD`, `PUT`, exposed `ETag`).

## 3. Cloudflare Tunnel

The tunnel connects your server to Cloudflare, so you do not open any ports.

1. Open the [Cloudflare dashboard](https://dash.cloudflare.com) and find **Tunnels** (under **Networking**, or in **Zero Trust → Networks**).
2. **Create a tunnel** of type **Cloudflared** and name it `clipshare`.
3. Cloudflare shows an install command. Copy only the **token**, the long string starting with `eyJ` at its end. Do not run the command, Clipshare starts the tunnel itself.

## 4. Install

On the server, as root:

```bash
apt update && apt install -y git
git clone https://github.com/petikwastaken/clipshare.git
cd clipshare
./setup.sh
```

The script installs Docker if it is missing, asks for the values from steps 1–3 (type `<` to go back a question), shows a summary you can still change, generates the passwords, and starts everything: backend, database, tunnel and optionally the bot. It all starts again automatically after a reboot.

## 5. Point the API domain to the server

Open your tunnel again and add a route of type **Published application** (older dashboards call it a **public hostname**):

| Field | Value |
|---|---|
| Subdomain | `api` |
| Domain | `example.com` |
| Service type | `HTTP` |
| URL | `backend:8080` |

Cloudflare creates the DNS record by itself. If it says a record with that name already exists, delete the old one under **DNS → Records** and try again. `https://api.example.com/health` should now answer.

You do not add any DNS records by hand: the website's record is created in step 6.

## 6. Put the website on Cloudflare

You do this once. Later updates deploy by themselves.

1. **Fork** this repository on GitHub.
2. Cloudflare dashboard → **Workers & Pages** → create an application → import **your fork**.
3. Project name `clipshare`, build command `bash build.sh`. Leave the deploy command as it is (`npx wrangler deploy`).
4. Add the variables that `setup.sh` printed at the end as **build variables** (under *Advanced settings*, or later in the project's *Settings → Build*), then deploy. If you add them later, start a new build.
5. In the project, open **Domains** → **Add Domain** → `example.com`. Cloudflare creates this DNS record too.

Without the build variables your website would talk to the original Clipshare server instead of yours.

Do not edit `frontend/js/config.js`: the build fills it from those variables, so your fork stays identical to the original and updates without conflicts.

## 7. Sign in

Open `https://example.com` and sign in with Discord. You are the admin. Add your friends under **People** using their Discord user IDs, then upload a short clip to check that everything works.

As the operator you are responsible for the privacy policy and terms of your instance: review `frontend/privacy.html` and `frontend/terms.html`.

---

## Everyday commands

Run these in the `clipshare` folder.

| Task | Command |
|---|---|
| Status | `docker compose ps` |
| Logs | `docker compose logs -f backend` (or `bot`, `tunnel`, `db`) |
| Apply a change in `.env` | `docker compose up -d` |
| Update the server | `git pull && docker compose up -d --build --remove-orphans` |
| Stop | `docker compose down` |
| Back up the database | `docker compose exec -T db pg_dump -U clipshare clipshare > backup.sql` |

> `docker compose down -v` also **deletes the database**.

**Updating:** update the server with the command above and the website with **Sync fork** on GitHub (Cloudflare rebuilds it). Do both together.

Back up before updating, and keep a copy of `backup.sql` and `.env` off the server. Videos stay in your storage.

Database changes are applied automatically when the server starts, also if you skipped several versions. If an update fails, the backend does not start; see `docker compose logs migrate`.

## Move to another server (or restore a backup)

Videos stay in your storage. You only move the database and `.env`.

**Old server**, in the `clipshare` folder. Stop everything that writes, then make the backup:

```bash
docker compose stop tunnel bot backend
docker compose exec -T db pg_dump -U clipshare clipshare > backup.sql
docker compose down
```

Copy `backup.sql` and `.env` to your computer and from there to `/root` on the new server. Both contain private data.

**New server**, as root. Put `.env` into the cloned folder *before* running the script, so it keeps your settings and passwords:

```bash
apt update && apt install -y git
git clone https://github.com/petikwastaken/clipshare.git
cd clipshare
cp /root/.env /root/backup.sql .
./setup.sh
docker compose stop tunnel bot backend
docker compose exec -T db dropdb -U clipshare clipshare
docker compose exec -T db createdb -U clipshare clipshare
docker compose exec -T db psql -U clipshare -d clipshare -q -v ON_ERROR_STOP=1 < backup.sql
docker compose up -d
```

`dropdb` deletes the database on that server, so run it only on the new, empty one (or when you really want to replace the data with the backup). The tunnel, domains, website and Discord settings do not change. Do not start the old server again: two servers with the same tunnel token would share the traffic.

If you use an external database, copy only `.env`.

## Optional: Discord Activity

To open Clipshare inside Discord: Developer Portal → your application → **Activities → Settings**, turn on **Enable Activities** and keep **Web**, **iOS** and **Android** checked.

<img src="images/discord-activity.png" alt="Activity Settings with activities enabled" width="800">

Then in **Activities → URL Mappings** add these (root last) and save:

| Prefix | Target |
|---|---|
| `/backend` | `api.example.com` |
| `/s3` | your storage endpoint without `https://` |
| `/` | `example.com` |

<img src="images/discord-url-mappings.png" alt="Activity URL Mappings" width="800">

## Optional: enable the bot later

Do the bot steps in section 1. Then create a key:

```bash
token=$(openssl rand -hex 32)
echo "BOT_API_TOKEN=$token"
echo "BOT_API_TOKEN_HASH=$(printf %s "$token" | sha256sum | cut -d' ' -f1)"
```

Add both lines to `.env` together with `DISCORD_BOT_TOKEN=…` and `DISCORD_GUILD_ID=…`, set `COMPOSE_PROFILES=db,bot`, and run `docker compose up -d --build`.

## Advanced: external database

To use your own PostgreSQL, remove `db` from `COMPOSE_PROFILES` in `.env`, set `DATABASE_URL=postgresql://user:password@host:5432/database`, and load `deploy/initdb/schema.sql` into the empty database. Then add yourself: `INSERT INTO users (discord_uid) VALUES ('YOUR_ID');`

## Troubleshooting

| Symptom | What to check |
|---|---|
| The script says the backend is not healthy | Storage endpoint, region, keys and bucket name in `.env`. Then `docker compose logs backend`. |
| The API address shows "There is nothing here yet" | A Worker answers instead of the tunnel. In **Workers & Pages → your project → Domains**, add only `example.com`, never `*.example.com`. |
| Cloudflare error 502 or 530 | `docker compose ps`: are `tunnel` and `backend` running? Is the hostname in step 5 exact? |
| Discord: invalid redirect URI | The redirect in step 1 must be `https://<API domain>/callback`. |
| `not_allowed` after sign-in | Your Discord ID is not a user. It is added from `ADMIN_UID` only when the database is first created. |
| Signed in, then immediately signed out | Website and API are on different domains. |
| Upload fails | The CORS rule from step 2: exact website address, `ExposeHeaders: ["ETag"]`. |
| The bot does not connect | Both intents in step 1 are enabled. |

If you mistyped `ADMIN_UID` during setup, fix it in `.env`, run `docker compose up -d`, and add yourself:

```bash
docker compose exec db psql -U clipshare -d clipshare -c "INSERT INTO users (discord_uid) VALUES ('YOUR_ID')"
```
