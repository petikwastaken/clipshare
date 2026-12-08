# Clipshare daemon

Background client for Windows: tray icon, clip folder watcher, end-of-game detection, AV1 encode and upload. Rules: `../CLAUDE.md`. Backend API: `../../API.md`. Backend changes the client needs: `../docs/backend-zmeny.md`.

## Build

Needs Rust (`rustup`) and Visual Studio Build Tools with the C++ workload.

```bash
cargo build --release
```

Build from "Developer PowerShell for VS 2022" (in Git Bash the coreutils `link` hides MSVC `link.exe`).

The binary is `target/release/clipshare.exe` (about 1.5 MB). Debug builds keep a console window for log output; release builds have none.

`..\dist.ps1` builds a release folder and zip with `ffmpeg.exe` bundled (from `client\vendor\ffmpeg.exe`, PATH or `-Ffmpeg <path>`; it must have `libsvtav1`). `client\vendor\ffmpeg.exe` is built by `..\ffmpeg\build.sh` in MSYS2: a minimal LGPL ffmpeg with only the formats, codecs and filters the client uses (about 24 MB). `ffmpeg.exe` must sit next to `clipshare.exe` (an LGPL build with SVT-AV1 is enough; NVENC/AMF/QSV are used when the GPU can encode AV1). Without it the client finds ffmpeg on PATH, or uploads the original files.

```bash
cargo test
```

## Files it uses

| Path | Content |
|---|---|
| `%APPDATA%\Clipshare\config.json` | Settings (server, Discord ID, clip folder, default visibility, `paused_until`: 0 = on, unix time = auto-upload turns back on then, `u64::MAX` = until the user turns it on) |
| `%LOCALAPPDATA%\Clipshare\queue.json` | Local clip queue, survives restarts and resumes uploads |
| `%LOCALAPPDATA%\Clipshare\encoded\` | AV1 encodes waiting for upload, deleted after it |
| `%LOCALAPPDATA%\Clipshare\encoders.json` | Working AV1 encoders, best first (deleted = probe again) |
| `%LOCALAPPDATA%\Clipshare\games.txt` | Discord's game list, one line `<exe path suffix>\t<game name>` (max 3 days old; an old file without names is downloaded again) |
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

`clipshare-ui.exe` is a separate Tauri app (`../ui`), built by the same `cargo build --release` into the same folder. The daemon starts it from the tray (left click, "Otevřít frontu", the summary notification opens it on the clips to tag). It reads `queue.json` and `config.json`, sends changes to the daemon as JSON over `WM_COPYDATA` (`dwData = 2`, see `on_ui_command`), and calls the backend directly only for clips that are already uploaded. Closing the window ends the process. Only one window runs: a second start (tray click while it is open) brings the open one to the front and exits (named mutex `Local\ClipshareUI`). It can be maximized (minimum 640×520); F11 = window fullscreen. In the editor the video goes fullscreen (button, F, double-click; Esc ends it) together with the timeline, which can be clicked and dragged to seek. While it is open (every 3 s, only when visible) the header shows the game being played with its exe icon: the game the daemon waits for (`game_pid` of a `WaitingGame` clip), else a running hand-added game or one from Discord's list. The name comes from Discord's list (the same as Discord shows, e.g. "R.E.P.O."), else the window title, else the exe name; it stays the same while the same process runs. The window never guesses from the foreground app. The custom clip folder is picked with the Windows folder dialog (`pick_folder`). In the editor, "Autotag z Discordu" calls `/api/autotag` for the clip's time range and adds the returned tags; before saving, tag ids the server no longer has are dropped. Uploaded clips are shown as the server has them (`remote_clips`: `/api/clips/search?owners=…` every 60 s and when the window shows; title, description, tags, trim, thumbnail URL); a clip deleted on Clipshare (`/api/clip/info` 404) disappears from the window. Auto-upload pause (header button, command `pause` with optional `until`): without `until` it lasts until the user turns it on; the menu next to it offers 30 min, 1 h, 3 h, tomorrow 8:00 or a custom time.

Clip states the window shows: `Converting` (AV1 conversion, `convert_pct` from ffmpeg `-progress`), `Uploading` (parts sent), `Manual` with decision `Picked` (added by hand: "Nahrát ručně" button or drag & drop, command `add_files`), `Ignored` ("Odebrat z fronty", command `ignore`, any state except converting/uploading; section "Odebrané"; "Vrátit do fronty" = `unignore`: uploaded clips back to `Done`, the rest to `Manual`). Clip time: `names.rs` reads the save time from NVIDIA/Medal/SteelSeries file names (local time), the modified time is the fallback. Ignored clips are remembered by `hash` (`util::quick_hash`: size + first and last MiB), so a renamed or moved copy stays ignored. The editor can set the thumbnail (`thumb`: animated GIF as on the web, the same GIF from a chosen start `{"gif": s}`, a frame at a time, or an own image ≤ 1 MiB; the window shows a live preview of it) and `clipped_at` ("Čas natočení"); for an uploaded clip the daemon sends the new thumbnail right away. "Pokročilé možnosti" span the whole width and show the file path with "Přehrát v přehrávači" / "Ukázat ve složce" (`open_clip`, `reveal_clip`). Tags are edited in a dialog over the editor. Text fields have `autocomplete=off` (no browser suggestions). The window plays clips straight from disk (asset protocol); its scope lasts only while the window runs, so `get_state` allows the folder of every queued clip again (`allow_clip_folders`). Expired sign-in: the window calls `check_login` (`/api/me`) when it opens; any 401 in the window sends the daemon `expired` (it forgets the key like on a 401 in the worker, without the tray notification) and the window goes straight to "Přihlášení vypršelo" + Discord sign-in. Program logos (NVIDIA, Medal, SteelSeries) are bundled in `ui/web/img/`, so they show even when the program is not installed. A folder picked by hand is classified by its clip names (`detect::classify`), also on start for a saved "Custom" source; for NVIDIA the watcher only takes files with NVIDIA names (`detect::name_filter`). Clips deleted on Clipshare: after `remote_clips` the window sends `remote_gone` with their ids; the daemon drops uploaded ones and makes the rest forget `public_id`, so adding the file again works. Adding a file that is already in the queue only shows "už je ve frontě / nahraný". Settings → "Resetovat aplikaci" (command `reset`, after a confirmation in the window): like a fresh install — signed out, default config (the server address stays), empty queue including removed clips, converted copies deleted; clip files are never touched. Upload progress: `put_part` streams the part in 64 KiB pieces and the worker writes `up_sent` / `up_bps` to queue.json at most every 0.7 s (the window reads it every 1.5 s and shows "Nahrávám 51 % · 21 Mbit/s"). A failed try stores `error` (`network`, `server`, `file`, `auth`, `rejected`) and `retry_unix`; the window shows the reason and the retry time on the card and a toast when `attempts` goes up; after 5 tries the clip is `Failed` ("Zkusit znovu"). A clip whose `complete` already went through (it has `public_id` and `upload`) only gets the edits on the next try: completing the same multipart upload twice fails on the server (it returned 502). New tag in the window: the tag search keeps the typed name (similar tags stay visible) and people/games tags can be linked with Discord like on the web (`discord_members`, `discord_games` from `games-ids.txt` = `<id>\t<name>\t<aliases>` written with games.txt, `tag_link` with `force`); members show their Discord profile picture and games their Discord icon (`games-ids.txt` 4th column = icon hash), the initial when it does not load. Existing tags: the pencil on a tag in the tag dialog opens the same form filled (`update_tag` = PUT, links saved as a difference: `tag_unlink` first, then `tag_link`), with "Smazat tag…" (`delete_tag` after a confirmation; the window then sends the daemon `tag_deleted`, which drops the tag ID from queued clips so their upload is not rejected). A finished file is recognized by the MP4 `moov` atom, a WebM (added by hand) by its length from ffmpeg.

The frontend is plain HTML in `ui/web/index.html` (no Node build), with its fonts in `ui/web/fonts/` (nothing loaded from the internet). Language follows Windows: Czech on a Czech or Slovak system, else English (`util::tr` in the daemon, `tr` in the window's Rust, `L(cs, en)` in the HTML). The exe icon `ui/icons/icon.ico` comes from `cargo run -p clipshare-daemon --example make_ico`.

## Login

Tray menu or first-start window: "Přihlásit přes Discord". The daemon listens on a random `127.0.0.1` port, opens `{api}/login?desktop=<port>&state=<random secret>` in the browser; after "Autorizovat" the backend's page POSTs the session key and `state` to that port as a form, and the daemon keeps the key only when `state` is its secret. The key is then sent as `Cookie: relace=…`; `/api/me` gives the Discord ID and name. Details: `../docs/backend-zmeny.md`.

## Upload decision

After the game ends, each clip gets `POST /api/autotag` (author = `discord_uid` from `/api/me`, `end` = file time, `start` = `end − duration`). Tags returned: the author was in voice, so the clip is encoded and uploaded with those tags. No tags: manual queue in the window.
