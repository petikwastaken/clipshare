# Clipshare daemon

Background client for Windows: tray icon, clip folder watcher, end-of-game detection, AV1 encode and upload. Rules: `../CLAUDE.md`. Backend API: `../../API.md`. Backend changes the client needs: `../docs/backend-zmeny.md`.

## Build

Needs Rust (`rustup`) and Visual Studio Build Tools with the C++ workload.

```bash
cargo build --release
```

Build from "Developer PowerShell for VS 2022" (in Git Bash the coreutils `link` hides MSVC `link.exe`).

The binary is `target/release/clipshare.exe` (about 1.5 MB). Debug builds keep a console window for log output; release builds have none.

`ffmpeg.exe` must sit next to `clipshare.exe` (an LGPL build with SVT-AV1 is enough; NVENC/AMF/QSV are used when the GPU can encode AV1). Without it the client finds ffmpeg on PATH, or uploads the original files.

```bash
cargo test
```

## Files it uses

| Path | Content |
|---|---|
| `%APPDATA%\Clipshare\config.json` | Settings (server, Discord ID, clip folder, default visibility, pause) |
| `%LOCALAPPDATA%\Clipshare\queue.json` | Local clip queue, survives restarts and resumes uploads |
| `%LOCALAPPDATA%\Clipshare\encoded\` | AV1 encodes waiting for upload, deleted after it |
| `%LOCALAPPDATA%\Clipshare\encoders.json` | Working AV1 encoders, best first (deleted = probe again) |
| `%LOCALAPPDATA%\Clipshare\games.txt` | Windows exe names from Discord's game list (max 3 days old) |
| `%LOCALAPPDATA%\Clipshare\logs\daemon.log` | Log |
| Credential Manager `Clipshare:<api>` | Session key (`relace`, an ordinary 24 h session, extended on use) |

## Modules

| File | Job |
|---|---|
| `main.rs` | Hidden window, message loop, tray menu, state |
| `watcher.rs` | `ReadDirectoryChangesW` on the clip folder |
| `finalize.rs` | Lock probe, size stability, MP4 `moov` check |
| `game.rs` | Game at clip time: a running hand-added game (`custom_games` in config, picked in the window from programs with a visible window), then a process on Discord's game list, else the foreground app; wait for its exit (`RegisterWaitForSingleObject`) |
| `games.rs` | Discord's public list of detectable games (`discord.com/api/v9/applications/detectable`), refreshed when older than 3 days, at start and after uploads |
| `gif.rs` | Animated GIF thumbnail, port of `frontend/js/gif.js` (same segment, sizes, palette, lossy LZW) |
| `pipeline.rs` | `/api/autotag`, per-clip decision, multipart upload, thumbnail, Discord login |
| `transcode.rs` | AV1 conversion (`docs/prevod-videa.md`: encoder detection cached in `encoders.json`, skip rules, output checks), frames for the GIF and JPEG fallback through ffmpeg, idle priority |
| `api.rs` | HTTP client for the backend |
| `tray.rs`, `icons.rs` | Tray icon in four state colors, drawn from the logo path |
| `queue.rs`, `config.rs`, `creds.rs` | Persistence |

## Window (ui/)

`clipshare-ui.exe` is a separate Tauri app (`../ui`), built by the same `cargo build --release` into the same folder. The daemon starts it from the tray (left click, "Otevřít frontu", the summary notification opens it on the clips to tag). It reads `queue.json` and `config.json`, sends changes to the daemon as JSON over `WM_COPYDATA` (`dwData = 2`, see `on_ui_command`), and calls the backend directly only for clips that are already uploaded. Closing the window ends the process.

The frontend is plain HTML in `ui/web/index.html` (no Node build). The exe icon `ui/icons/icon.ico` comes from `cargo run -p clipshare-daemon --example make_ico`.

## Login

Tray menu or first-start window: "Přihlásit přes Discord". The daemon listens on a random `127.0.0.1` port, opens `{api}/login?desktop=<port>&state=<random secret>` in the browser; after "Autorizovat" the backend's page POSTs the session key and `state` to that port as a form, and the daemon keeps the key only when `state` is its secret. The key is then sent as `Cookie: relace=…`; `/api/me` gives the Discord ID and name. Details: `../docs/backend-zmeny.md`.

## Upload decision

After the game ends, each clip gets `POST /api/autotag` (author = `discord_uid` from `/api/me`, `end` = file time, `start` = `end − duration`). Tags returned: the author was in voice, so the clip is encoded and uploaded with those tags. No tags: manual queue in the window.
