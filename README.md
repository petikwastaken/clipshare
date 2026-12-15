# Clipshare

Self-hosted game clip sharing for your party. Keep clipping with NVIDIA, Medal or SteelSeries; Clipshare uploads the clips after the game and everyone finds them in one place, on the web and inside Discord.

[![Clipshare: your whole party's clips in one place](frontend/landing/og-en.png)](https://clipshare.tech/en/)

**[Website](https://clipshare.tech/en/)** · **[Self-hosting guide](docs/DEPLOYMENT.md)** · **[Development](docs/DEVELOPMENT.md)** · **[API](API.md)**

## What it does

- **Automatic uploads.** The Windows client watches your clip folder and does nothing on the network while you play. After the game it converts clips to AV1 and uploads the ones you took while in voice with your party.
- **One library for the whole party.** Clips are tagged by who was in voice and which game you played, so you search by friend or game, not by file name.
- **Works inside Discord.** Open the library as a Discord Activity, or share a link that shows a preview in chat.
- **Multi-POV.** When several people clip the same moment, Clipshare lines the clips up by time and sound and plays them side by side.
- **Private.** Everyone signs in with Discord, and only accounts added by the admin have access.
- **Your storage.** Videos live in your own S3 storage (Backblaze B2, Cloudflare R2 or your own server). No ads, no watermark.

## Host your own

You need a Debian server (an old laptop or a Raspberry Pi is enough), a domain on Cloudflare, S3 storage and a Discord account. No public IP or port forwarding. It takes about 20 minutes:

```sh
git clone https://github.com/petikwastaken/clipshare.git
cd clipshare
sudo ./setup.sh
```

The [self-hosting guide](docs/DEPLOYMENT.md) walks through every step with screenshots.

## What is in the repository

| Folder | Contents |
|---|---|
| `frontend/` | Website and Discord Activity, plain JavaScript without a framework |
| `backend/` | API in Python with PostgreSQL |
| `client/` | Windows client in Rust |
| `bot/` | Optional Discord bot that tags clips by voice channel and game |
| `deploy/` | Docker setup |
