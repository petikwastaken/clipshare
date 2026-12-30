<div align="center">

<h3>🇬🇧 English &nbsp;|&nbsp; <a href="README.cs.md">🇨🇿 Česky</a></h3>

<a href="https://clipshare.tech/en/"><img src="docs/images/banner.webp" alt="Clipshare: clip like you always do, the clip uploads itself after the game and your whole party has it" width="100%"></a>

<h3>Self-hosted game clips for your whole party</h3>

<a href="https://clipshare.tech/en/">Website</a> · <a href="docs/DEPLOYMENT.md">Self-hosting guide</a> · <a href="docs/DEVELOPMENT.md">Development</a> · <a href="API.md">API reference (Czech)</a>

</div>

Clip with Clipshare itself, or keep using NVIDIA, Medal or SteelSeries. Clipshare picks the clips up, converts them to AV1, uploads them after the game and tags them with who was in voice and what you played. Everyone finds them in one library, on the web or inside Discord.

You run it on your own hardware and your videos stay in your own storage.

## Features

| | |
|---|---|
| **Built-in recording** | The Windows client can save the last moments of your screen with one key. If you already use NVIDIA, Medal or SteelSeries, it takes their clips instead. |
| **Automatic uploads** | A Windows client watches your clip folder. It stays off the network while you play and uploads after the game, if you were in voice with your party. |
| **Smaller files** | Clips are converted to AV1 on the GPU when it supports it, otherwise on the CPU. Resolution and frame rate stay the same. |
| **Tags itself** | An optional Discord bot reports who is in voice and what they are playing, so you can search by friend or game. |
| **Discord Activity** | The whole library opens inside a voice channel. Shared links show a preview in chat. |
| **Multi-POV** | Clips of the same moment are matched by time and sound, then play side by side on one timeline. |
| **Private by default** | Sign-in is through Discord and only accounts added by the admin get in. You choose which clips are public. |

## Screenshots

<img src="docs/images/app-multipov.webp" alt="Three views of one moment playing side by side">

| Library | Discord Activity |
|---|---|
| <img src="docs/images/app-library.webp" alt="Clip library"> | <img src="docs/images/app-activity.webp" alt="Clipshare in a voice channel"> |

## How it works

```mermaid
flowchart LR
    client["Windows client<br/>Rust"]
    web["Website and Activity<br/>Cloudflare"]
    bot["Discord bot<br/>optional"]
    s3[("S3 storage<br/>B2, R2 or your own")]

    subgraph server["Your server, Docker Compose"]
        tunnel["cloudflared"] --> api["API<br/>Flask, gunicorn"] --> db[("PostgreSQL")]
    end

    client -->|HTTPS| tunnel
    web -->|HTTPS| tunnel
    bot -->|voice and games| tunnel
    client ==>|video| s3
    web <==>|video| s3
```

- **Video does not pass through your server.** Clients upload multipart directly to S3 with presigned URLs and playback streams from S3 too, so an old laptop or a Raspberry Pi is enough.
- **No open ports.** The API is reachable only through Cloudflare Tunnel. You do not need a public IP or your own TLS certificates.
- **The client is idle when you are.** It uses file system and process events instead of polling, and 2 to 4 MB of private memory when it is not recording.

### Stack

| Folder | Part | Built with |
|---|---|---|
| [`frontend/`](frontend) | Website and Discord Activity | Vanilla JavaScript, no framework or bundler |
| [`backend/`](backend) | REST API, sign-in, share pages | Python, Flask, psycopg, boto3 |
| [`client/`](client) | Tray app and its window | Rust, Tauri, a trimmed ffmpeg build |
| [`bot/`](bot) | Voice and game reporting | Python, discord.py |
| [`deploy/`](deploy) | Images, database schema, updates | Docker, PostgreSQL 18 |

## Self-hosting

**You need:** a Debian 12 or 13 server, a domain on Cloudflare, S3-compatible storage and a Discord application.

```sh
git clone https://github.com/petikwastaken/clipshare.git
cd clipshare
sudo ./setup.sh
```

The script asks for your keys and starts the server part. The website is then deployed to Cloudflare from your fork. The whole setup takes about 20 minutes. Follow the **[self-hosting guide](docs/DEPLOYMENT.md)**, which has screenshots along the way.

**Already running it?** See [Updating](docs/DEPLOYMENT.md#updating).

**What it costs:** with your own server and a free domain, only storage. Backblaze B2 charges $6.95 per TB per month and the first 10 GB are free, so 300 GB of clips is about $2 a month for the whole party.

## Development

```sh
cd backend && python backend.py      # API on https://127.0.0.1:5000
cd frontend && python3 dev-server.py # website on https://127.0.0.1:8080
```

The backend needs a `.env` with local URLs, a PostgreSQL database and local certificates. For local work, change its port from 8080 to 5000 at the end of `backend.py`. Ports, tunnel and database notes are in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). To build the Windows client, run `cargo build --release` in `client/` with Rust and the Visual Studio C++ Build Tools.

The interface is in Czech and English. Texts live in [`frontend/js/lang/`](frontend/js/lang), one file per language.

## Special thanks

Special thanks to **louze.cz** for UX testing.

## License

Clipshare is free software under the [GNU Affero General Public License v3.0](LICENSE). You can use, change and share it. If you run a modified version for other people, you must offer them its source code.
