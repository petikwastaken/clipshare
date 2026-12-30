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

**How to work through this:** do steps 1–3 one platform at a time, and after each one write the values into a text file (Notepad is fine). Do not type anything into the server yet. In step 4 you then just copy from your notes. The script asks for everything in one go, so nothing is lost between platforms.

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

3. Right-click your server → **Copy Server ID** (needs Developer Mode, see above). Write it down. The bot works on exactly one server, the one with this ID. It leaves every other server it is added to, so tagging cannot leak into servers you did not choose.

**Public Bot** (**Bot** page): the screenshot above has it enabled, which is recommended. It is only a switch, there is no review or waiting. If you uncheck it, only you can add the bot. The bot leaves every server it does not belong to by itself, so leaving it on is safe.

## 2. Storage

Pick **one**: 2A Backblaze B2, 2B Cloudflare R2, or 2C your own server. At the end you need five values:

| `setup.sh` asks for | Name in `.env` | Backblaze B2 | Cloudflare R2 |
|---|---|---|---|
| Endpoint | `S3_ENDPOINT` | `https://` + the bucket's **Endpoint** | **S3 endpoint** of the token |
| Access key ID | `S3_ACCESS_KEY` | **keyID** | **Access Key ID** |
| Secret key | `S3_SECRET_KEY` | **applicationKey** | **Secret Access Key** |
| Bucket name | `S3_BUCKET` | your bucket name | your bucket name |
| Region | `S3_REGION` | the middle of the endpoint, e.g. `eu-central-003` | `auto` |

### 2A. Backblaze B2

Create a Backblaze account with B2 Cloud Storage. Add a payment method and set the spending caps to fit your usage.

#### Bucket

**Buckets → Create a Bucket**. The name must be unique among all Backblaze users, so choose your own, for example `clips-yourname`. Files are **Private**, Object Lock **disabled**.

<img src="images/b2-create-bucket.png" alt="Create a Bucket: private, object lock disabled" width="450">

After it is created, the **Buckets** list shows an **Endpoint** column with the address of your bucket, for example `s3.eu-central-003.backblazeb2.com`. This is the address Clipshare uses to reach your videos. You need it below, with `https://` in front.

#### Delete old versions

On the bucket open **Lifecycle Settings** and choose **Keep only the last version of the file**.

<img src="images/b2-lifecycle.png" alt="Lifecycle Settings: keep only the last version of the file" width="450">

Why: Backblaze keeps old versions of files. Without this, deleted clips stay stored and you keep paying for them.

#### Application key

**Application Keys → Add a New Application Key**: access to **your bucket only**, **Read and Write**, other fields empty.

<img src="images/b2-application-key.png" alt="Add Application Key: one bucket, read and write" width="450">

Why: Clipshare gets a key that works only on this one bucket, so a leaked key cannot touch anything else in your account.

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

#### CORS rules

Open a terminal on any Linux computer. The easiest is your server: connect with SSH and stay in the folder you land in (the files are tiny).

**First, create the rule file** and open it for editing:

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
nano cors.json
```

In `nano`, replace `https://example.com` with your website address (no slash at the end). Save with `Ctrl+O`, `Enter`, and exit with `Ctrl+X`.

**Then download the Backblaze tool** (`b2`) into the same folder:

```bash
curl -fsSL -o b2 https://github.com/Backblaze/B2_Command_Line_Tool/releases/latest/download/b2-linux
chmod +x b2
```

**Sign in.** Run this command **alone**, because it asks you questions:

```bash
./b2 account authorize
```

It asks for **Backblaze application key ID** (type the keyID of the Master Application Key, see below) and then for the **application key** (the typing is hidden, that is normal). Press `Enter` after each. Afterwards it prints a block of JSON that contains your key in plain text. That is normal, but do not copy it anywhere or send it to anyone.

**Apply the rule and sign out.** Replace `YOUR_BUCKET` with your bucket name:

```bash
./b2 bucket update --cors-rules "$(cat cors.json)" YOUR_BUCKET
./b2 account clear
```

Do not paste all the `b2` commands in one go: the lines after `authorize` would be typed into its questions.

Why: videos go from the browser straight to Backblaze, not through your server. The browser only allows that when the bucket says your website may do it. That is the CORS rule. The presets in the Backblaze web page are not enough, so the rule is set with Backblaze's command line tool.

What each command does:

- `curl` and `chmod` download the Backblaze tool (`b2`) into the same folder and make it runnable.
- `./b2 account authorize` logs you in. Use the **Master Application Key** here, because the key you made for Clipshare may not be allowed to change bucket settings. On the **Application Keys** page, **Generate New Master Application Key** shows it (once). This disables any previous master key.
- `./b2 bucket update` sets the rule on your bucket. Check it with `./b2 bucket get YOUR_BUCKET`: the output should contain `corsRules` with your website.
- `./b2 account clear` makes the tool forget the master key.

Never put the master key into Clipshare. The **CORS Rules** window on the Backblaze website will now say that custom rules are in place; leave it as it is.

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
2. **Create a tunnel** of type **Cloudflared** and give it a name, for example your domain.

<img src="images/cf-tunnel-create.png" alt="Create a Tunnel: name" width="450">

3. On the next page Cloudflare shows installation commands. **Do not run them**, Clipshare starts the tunnel itself. Under **Install as service** (or **Or, run tunnel**) press the copy button next to the command and paste it into your notes. Your **token** is the long string starting with `eyJ` at the end of it. (The page hides most of it, the copy button copies all of it.)

<img src="images/cf-tunnel-token.png" alt="Tunnel page with the token command and the copy button" width="450">

**Leave this browser tab open** and do not press **Continue** yet. Run the install in step 4 first. When the script has started the tunnel, **Connection Status** here changes to connected and you can press **Continue**. If you closed the page by mistake, open the tunnel from the list: the token is still there.

## 4. Install

On the server, as a user that can use `sudo`:

```bash
sudo apt update
sudo apt install -y git
git clone https://github.com/petikwastaken/clipshare.git
cd clipshare
sudo ./setup.sh
```

The script installs Docker if it is missing, asks for the values from steps 1–3 (a value in `[brackets]` is a suggestion that Enter accepts, for example your time zone, which is detected from the server; type `<` to go back a question), shows a summary you can still change, generates the passwords, and starts everything: backend, database, tunnel and optionally the bot. It all starts again automatically after a reboot.

## 5. Point the API domain to the server

The tunnel is running but does not know yet which address leads to it. In your tunnel (after **Continue** you are already there, otherwise open it from the list) go to **Routes → Add route** and choose **Published application**. It is the first card, "Publish local applications to the Internet via public hostname". **Do not choose Private hostname**: that one is for private networks and does not make your API reachable.

<img src="images/cf-route-type.png" alt="Add a route: choose Published application" width="450">

Fill in the form:

| Field | Value |
|---|---|
| Subdomain | `api` |
| Domain | `example.com` |
| Path | leave empty |
| Service URL | `http://backend:8080` (keep the `http://`) |

<img src="images/cf-route-form.png" alt="Published application form with api, your domain and http://backend:8080" width="450">

Leave **Additional application settings** untouched. The backend inside Docker speaks plain HTTP, so there is no certificate to verify and you do not need **Disable TLS verification**. (That option is only for developers who run the backend directly with its own self-signed certificate.)

Cloudflare creates the DNS record `api` by itself when you save the route, so you will not see it in **DNS → Records** before that. If it says a record with that name already exists, delete the old one under **DNS → Records** and try again. `https://api.example.com/health` should now answer.

You do not add any DNS records by hand: the website's record is created in step 6.

## 6. Put the website on Cloudflare

You do this once. Later updates deploy by themselves.

1. **Fork** this repository on GitHub, so you get your own copy that Cloudflare can build.
2. Cloudflare dashboard → **Workers & Pages** → **Create application** → **From Git repository** → **Continue with GitHub**.

<img src="images/cf-workers-create.png" alt="Create application, From Git repository, Continue with GitHub" width="450">

3. Select **your fork** and press **Next**.

<img src="images/cf-workers-repo.png" alt="Select a repository" width="450">

4. Project name `clipshare`. As **Build command** type `./build.sh` (the box is empty by default). Leave the deploy command as it is (`npx wrangler deploy`). Switch **Enable Preview builds** off, you do not need it.

<img src="images/cf-workers-setup.png" alt="Set up your application: project name, build and deploy commands" width="450">

5. Scroll down in *Advanced settings*. Leave **API token** as it is and add the variables from the table below, one by one, as **build variables**. `setup.sh` printed them with your values at the end. Then press **Deploy**. You can also add them later: **Workers & Pages** → your `clipshare` project → **Settings → Build** (then start a new build).

<img src="images/cf-workers-variables.png" alt="Build variables DOMAIN and API_DOMAIN" width="450">

| Variable | Example | What it is |
|---|---|---|
| `INSTANCE_NAME` | `My group` | Name of your group, shown on the sign-in button |
| `DOMAIN` | `example.com` | Domain of the website |
| `API_DOMAIN` | `api.example.com` | Domain of the API |
| `S3_ENDPOINT` | `https://s3.eu-central-003.backblazeb2.com` | Your storage, only for the Discord Activity |
| `DISCORD_CLIENT_ID` | `123456789012345678` | Your Discord application |
| `DEFAULT_LANGUAGE` | `en` | `en` or `cs` |

Write the values without quotes. None of them is secret.

After the build finishes, the log ends with `Success! Build completed.` The warnings about `workers_dev` and `preview_urls` are harmless.

<img src="images/cf-workers-build-log.png" alt="Successful build log" width="800">

6. In the same project (**Workers & Pages** → `clipshare`), open **Domains** → **Add Domain** → `example.com`. Cloudflare creates this DNS record too.

**Optional:** if you want to keep developing on the same repository, use a separate branch for your live site. In the project open **Settings → Build** and set that branch as the **production branch** (look for *Branch control*). Clone the server from the same branch. Pushes to other branches then do not change your live site.

`INSTANCE_NAME` is the name of your group. The sign-in button on the home page then says *Sign in to …*. The Windows app gets the name from the backend (`INSTANCE_NAME` in `.env`, written by `setup.sh`), so after a change update it in both places.

**Installed Clipshare before `INSTANCE_NAME` existed?** Add the variable in Cloudflare and start a new build, add the line `INSTANCE_NAME='My group'` to `.env` on the server and run `docker compose up -d`.

The home page is built in Czech and English, each with its own address. `DEFAULT_LANGUAGE` (`cs` or `en`) decides which one is at `example.com/`; the other is at `example.com/en/` or `example.com/cs/`. The build also creates `sitemap.xml` for Google Search Console.

Without the build variables your website would talk to the original Clipshare server instead of yours.

Do not edit `frontend/js/config.js`: the build fills it from those variables, so your fork stays identical to the original and updates without conflicts.

## 7. Sign in

Open `https://example.com` and sign in with Discord. You are the admin. Add your friends under **People** using their Discord user IDs, then upload a short clip to check that everything works.

As the operator you are responsible for the privacy policy and terms of your instance: review `frontend/privacy.html` and `frontend/terms.html`.

---

## Everyday commands

Run these in the `clipshare` folder.

If you are not root, put `sudo` in front of `docker` (and of anything that reads `.env`, which only root can read).

| Task | Command |
|---|---|
| Status | `docker compose ps` |
| Logs | `docker compose logs -f backend` (or `bot`, `tunnel`, `db`) |
| Apply a change in `.env` | `docker compose up -d` |
| Update | see [Updating](#updating) |
| Stop | `docker compose down` |
| Back up the database | `docker compose exec -T db pg_dump -U clipshare clipshare > backup.sql` |

> `docker compose down -v` also **deletes the database**.

## Updating

1. **Back up the database** (command above). Keep a copy of `backup.sql` and `.env` off the server. Videos stay in your storage.
2. **Server**, in the `clipshare` folder:

   ```bash
   git pull && docker compose up -d --build --remove-orphans
   ```

3. **Website**: on GitHub open your fork and click **Sync fork**. Cloudflare rebuilds it by itself.

Do steps 2 and 3 right after each other, so the server and the website are the same version.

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
| `/s3` | only the host of your storage endpoint, e.g. `s3.eu-central-003.backblazeb2.com` |
| `/games` | `restless-art-1ccc.clipshare.workers.dev`, the game-list proxy (see "Game-list proxy" below) |
| `/` | `example.com` |

For `/s3` write just the host: no `https://`, no `/` at the end and **no bucket name** (not `/clipshare`). Clipshare adds the bucket name itself. With Cloudflare R2 it is `<account-id>.r2.cloudflarestorage.com`. This must be the same host as the storage endpoint from step 2.

<img src="images/discord-url-mappings.png" alt="Activity URL Mappings" width="800">

**Servers with more than 25 members.** The Activity works for everyone in small servers. In larger servers (over 25 members) your Discord application must be **verified** by Discord. If your friends' servers are small, you can skip this.

**Cover image.** Under **Activities → Art Assets** you can upload a **Cover Art** (1024×576, PNG/JPG/WEBP). Discord shows it on the Activity shelf. Without it the Activity has no picture. Background and Video Preview are optional.

<img src="images/discord-activity-assets.png" alt="Activity Art Assets with a cover image" width="500">

## Game-list proxy

The bot tags clips automatically by the games people were playing. This works only for game tags that are **linked to a Discord game** (the bot reports Discord's game IDs). You link a tag on the website, in the tag editor, by searching Discord's list of games. Discord's endpoint sends no CORS headers, so the browser cannot read it directly and the website asks a small proxy instead.

You do not have to set anything up: by default your website uses the public proxy of the Clipshare author (`discordGamesUrl` in `frontend/js/config.js`). In the Discord Activity this is the `/games` URL Mapping from the table above, which points to that proxy's host.

## Optional: enable the bot later

Do the bot steps in section 1. Then create a key:

```bash
token=$(openssl rand -hex 32)
echo "BOT_API_TOKEN=$token"
echo "BOT_API_TOKEN_HASH=$(printf %s "$token" | sha256sum | cut -d' ' -f1)"
```

Add both lines to `.env` together with `DISCORD_BOT_TOKEN=…` and `DISCORD_GUILD_ID=…`, set `COMPOSE_PROFILES=db,bot`, and run `docker compose up -d --build`.

## Check that the bot works

1. `docker compose logs -f bot` should show that the bot connected to Discord and no repeated warnings. A line like `Backend odmítl … (404)` or a timeout means the bot cannot reach your API (check step 5).
2. In your Discord server the bot appears in the member list as online. In **Server Settings → Emoji** you find the emoji `clipshare`, which the bot uploads to your application at its first start.
3. Type `/clipshare` in any channel: the bot answers.
4. Join a voice channel and start a game (or ask a friend to). Within about 15 seconds the bot reports it. Upload a clip afterwards and the people and the game in the voice channel are suggested as tags.

## Advanced: external database

To use your own PostgreSQL, remove `db` from `COMPOSE_PROFILES` in `.env`, set `DATABASE_URL=postgresql://user:password@host:5432/database`, and load `deploy/initdb/schema.sql` into the empty database. Then add yourself: `INSERT INTO users (discord_uid) VALUES ('YOUR_ID');`

## Troubleshooting

| Symptom | What to check |
|---|---|
| The script says the backend is not healthy | Storage endpoint, region, keys and bucket name in `.env`. Then `docker compose logs backend`. |
| The API address shows "There is nothing here yet" | A Worker answers instead of the tunnel. In **Workers & Pages → your project → Domains**, add only `example.com`, never `*.example.com`. |
| "Server Not Found" right after creating the route | Often only your computer's DNS cache, which remembered that the name did not exist. Wait a few minutes, try a private window, another browser, another network (your phone) or an online checker. If it works there, nothing is wrong. |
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
