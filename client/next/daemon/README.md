# Clipshare daemon

Background program of the Clipshare client for Windows: tray icon, clip folder watcher, own recorder, end-of-game detection, AV1 encode and upload. It is the only one that writes the queue and the settings; the window (`../ui`) reads them and sends commands.

- Decisions and how things work: [`../../docs/recorder.md`](../../docs/recorder.md)
- Conversion before upload: [`../../docs/prevod-videa.md`](../../docs/prevod-videa.md)
- Backend API: [`../../../API.md`](../../../API.md), what the client needed from it: [`../../docs/backend-zmeny.md`](../../docs/backend-zmeny.md)

## Build

Needs Rust (`rustup`) and Visual Studio Build Tools with the C++ workload. Build from "Developer PowerShell for VS" (in Git Bash the coreutils `link` hides MSVC `link.exe`), in `client/`:

```powershell
cargo build --release
```

```powershell
cargo test
```

The binary is `target/release/clipshare-next.exe`. Debug builds keep a console window for log output, release builds have none. It runs next to `clipshare-next-ui.exe` (the window), `clipshare-capture.exe` (the recorder, `../../capture`) and `ffmpeg.exe`. Without ffmpeg there it looks on PATH, or uploads the original files.

`..\dist.ps1` builds everything into the installer `client\dist\Clipshare-<version>-setup.exe` from `../installer/clipshare.iss` (needs Inno Setup 6: `winget install JRSoftware.InnoSetup`). It takes `client\vendor\ffmpeg.exe`, a minimal LGPL ffmpeg built by `..\..\ffmpeg\build.sh`. The installer is per user, without admin.

The icon of the programs comes from the same logo renderer as the tray: `cargo run -p clipshare-next-daemon --example make_ico`.

## Switches

| Switch | What it does |
|---|---|
| `--autostart` | Start with Windows: no window opens |
| `--show` | Opens the window |
| `--quit` | Closes the running daemon and waits for it |
| `--take-over` | Moves the sign-in, settings and queue of the older client (`adopt.rs`) |
| `--remove-data` | For the uninstaller: deletes settings, queue and keys. Clips on disk and on the server stay |

## Files it uses

| Path | Content |
|---|---|
| `%APPDATA%\Clipshare Next\config.json` | Settings: parties, clip folder, recorder, own tags, games |
| `%LOCALAPPDATA%\Clipshare Next\queue.json` | Local clip queue, survives restarts and resumes uploads |
| `%LOCALAPPDATA%\Clipshare Next\recorder.json` | What the recorder does now, for the window |
| `%LOCALAPPDATA%\Clipshare Next\encoded\` | AV1 encodes waiting for upload, deleted after it |
| `%LOCALAPPDATA%\Clipshare Next\encoders.json` | Working AV1 encoders, best first (deleted = probe again) |
| `%LOCALAPPDATA%\Clipshare Next\games.txt`, `games-ids.txt` | Discord's game list, at most a day old |
| `%LOCALAPPDATA%\Clipshare Next\sounds\` | Own sounds of the user |
| `%LOCALAPPDATA%\Clipshare Next\logs\daemon.log` | Log |
| Credential Manager `Clipshare Next:<api>` | Session key of each party (an ordinary session, 72 h since its last use) |

A JSON file that cannot be read is kept as `.bad`, never overwritten.

## Modules

| File | Job |
|---|---|
| `main.rs` | Hidden window, message loop, tray menu, what happens with a clip and a game |
| `commands.rs` | Commands of the window |
| `recording.rs`, `recorder.rs` | When the own recorder runs and what happens with its clips; its process and its lines |
| `msg.rs` | Messages from the other threads to the main one |
| `watcher.rs` | `ReadDirectoryChangesW` on the clip folder |
| `finalize.rs`, `mp4.rs` | Is a clip finished: file lock, stable size, `moov` atom, length |
| `detect.rs`, `names.rs` | Which program fills a clip folder; time of a clip from its file name |
| `game.rs`, `games.rs` | Which game runs and when it ends; Discord's public list of games |
| `pipeline.rs` | Auto-tags, decision for each clip, multipart upload, thumbnail, Discord login |
| `transcode.rs`, `tracks.rs` | AV1 conversion through ffmpeg; mix of the sound tracks |
| `gif.rs` | Animated GIF thumbnail, a port of `frontend/js/gif.js` |
| `api.rs` | HTTP client for the backend |
| `tray.rs`, `icons.rs` | Tray icon, drawn from the logo path |
| `queue.rs`, `config.rs`, `creds.rs` | Queue, settings and session keys on disk |
| `adopt.rs` | Taking over the data of the older client |
| `util.rs` | Texts (`lang/`), paths, logging, Recycle Bin, hash of a clip |

## How it is built

- **One main thread owns the state** (`App` in `main.rs`). It sleeps in the message loop; other threads do slow work and post their results with `msg::post`. A command that comes while the state is in use waits in `LATER`.
- **No polling.** The clip folder, the end of a game and the recorder all wake the daemon. A timer runs only for a pause that has an end, a retry, or a clip folder that is missing.
- **The network lives only while there is work.** The HTTP client and TLS are made on the worker thread and dropped with it.
- **A crash elsewhere stays there.** The recorder, ffmpeg and the window are separate processes. The recorder and ffmpeg run in a job object, so they end with the daemon.

## Way of a clip

1. A clip appears: reported by the own recorder, or found by the watcher and checked by `finalize.rs`.
2. While a game runs, it waits (`WaitingGame`). Its time (`clipped_at`) is the end of the clip.
3. After the game `pipeline::route` picks the party and `pipeline::decide` says whether it goes there by itself:
   - the author was in voice with somebody else and was not deafened all the time, or played the same game as somebody from the voice (field `voice` of `/api/autotag`),
   - an older server without `voice`: at least two tags of people,
   - otherwise the clip stays in the library and the user can send it.
4. `transcode.rs` converts it to AV1 when it is worth it and checks the result.
5. `pipeline.rs` uploads it in parts, saves title, tags and trim, and sends the thumbnail.

A failed try keeps its finished parts and is repeated later. A missing connection or a server that is down never turns a clip into `Failed`. Pausing auto-upload or stopping a clip sets `util::STOP`, which ends ffmpeg and the upload of the current part. A game that starts stops only the conversion, the clip that is just being sent is finished.

| State (`queue::State`) | Meaning |
|---|---|
| `Finalizing` | The file may still be written to |
| `WaitingGame` | Waits for the end of the game |
| `Ready` | Waits for the worker |
| `Converting`, `Uploading` | The worker is on it |
| `Manual` | In the library, `decision` says why |
| `Failed` | Gave up, the user can try again |
| `Done` | On the server |
| `Ignored` | Removed by the user; recognized by its `hash`, so a renamed copy stays removed |

## Commands of the window

JSON in `WM_COPYDATA` (`dwData = 2`), handled by `on_ui_command`. The window calls the backend directly only for clips that are already uploaded, tags and the player.

| Command | What it does |
|---|---|
| `upload`, `cancel`, `reorder` | Send a clip now, stop it, order of the queue |
| `edit` | Title, tags, trim, thumbnail, time |
| `add_files` | Files picked or dropped in the window |
| `ignore`, `unignore`, `delete`, `delete_file` | Remove from the library and back; the file to the Recycle Bin |
| `remote_gone`, `tag_deleted`, `local_tag` | A clip or tag deleted on the server; a tag without a party |
| `login`, `expired`, `unpair`, `party_name` | Parties |
| `set`, `pause`, `resume`, `reprobe`, `language`, `reset` | Settings |
| `set_source`, `library_add`, `library_remove` | Folders with clips |
| `recording`, `rec_pause`, `key_capture`, `practice` | Own recorder |

## Login

The user signs in to a party with Discord in the browser. The daemon listens on a random port of `127.0.0.1` and opens `{api}/login?desktop=<port>&state=<random secret>`. After the user authorizes it, the page of the backend posts the session key and `state` to that port as a form, and the daemon takes the key only when `state` is its own secret. The key goes with each request as `Cookie: relace=…`. No server address is built in: the user enters it when joining a party.
