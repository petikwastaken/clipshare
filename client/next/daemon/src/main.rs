//! Clipshare background client.
//!
//! One main thread runs a hidden window and the tray icon. It sleeps in
//! GetMessageW until something happens: a file event from the watcher, a game
//! process exit, a menu click. Network work runs on short-lived threads only
//! after the game ended (client rules 1, 3 and 5).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adopt;
mod api;
mod config;
mod creds;
mod detect;
mod finalize;
mod game;
mod games;
mod gif;
mod icons;
mod mp4;
mod names;
mod msg;
mod pipeline;
mod queue;
mod recorder;
mod tracks;
mod transcode;
mod tray;
mod util;
mod watcher;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::Shell::{ShellExecuteW, NIN_BALLOONUSERCLICK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetWindowThreadProcessId, KillTimer, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    TrackPopupMenu, TranslateMessage, EVENT_SYSTEM_FOREGROUND, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MSG, SW_SHOWNORMAL, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINEVENT_OUTOFCONTEXT,
    WM_CLOSE, WM_CONTEXTMENU, WM_COPYDATA, WM_DESTROY, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};

use config::Config;
use msg::{Final, Pair, Worker};
use queue::{Clip, Queue, State};
use tray::{Tray, TrayState};
use util::w;

const CLASS: &str = "ClipshareNextDaemonWindow";
const TIMER_PAUSE: usize = 1;
const TIMER_RETRY: usize = 2;
const TIMER_TRIM: usize = 3;
/// Clip folder missing (drive unplugged, program not installed yet): try again.
const TIMER_WATCH: usize = 4;
/// Start the recorder again after it ended by itself (crash, driver reset).
const TIMER_REC: usize = 5;
/// End of a recording pause.
const TIMER_REC_PAUSE: usize = 6;
/// The window is picking the clip key, so the recorder gave it up. When the window dies meanwhile, the key comes back.
const TIMER_KEY: usize = 7;
const KEY_CAPTURE_MS: u32 = 120_000;
const WATCH_RETRY_MS: u32 = 60_000;

const CMD_LOGIN: usize = 10;
const CMD_PAUSE: usize = 12;
const CMD_RESUME: usize = 13;
const CMD_OPEN_FOLDER: usize = 14;
const CMD_UNPAIR: usize = 15;
const CMD_QUIT: usize = 16;
const CMD_OPEN_UI: usize = 17;
const CMD_REC_PAUSE_20: usize = 18;
const CMD_REC_PAUSE_60: usize = 19;
const CMD_REC_PAUSE_ON: usize = 20;
const CMD_REC_RESUME: usize = 21;

/// What the own recorder is doing; also written to `recorder.json` for the window.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Rec {
    /// Another source is chosen (NVIDIA, Medal...).
    Off,
    Starting,
    Recording {
        key: String,
        moved: bool,
        codec: String,
        fps: u64,
        bitrate: u64,
        /// Keys of these clips (`long`, `party`) are held by another program.
        taken: Vec<String>,
    },
    Paused { until: u64 },
    /// `code` from the recorder (`key_taken`, `no_encoder`...) or `missing` (no clipshare-capture.exe).
    Failed { code: String },
}

struct App {
    hwnd: HWND,
    tray: Tray,
    cfg: Config,
    /// Sign-ins by the address of the party.
    tokens: HashMap<String, String>,
    queue: Arc<Mutex<Queue>>,
    finalizer: Sender<finalize::Job>,
    watcher: Option<watcher::Watcher>,
    /// Game processes we wait for, by pid.
    waits: HashMap<u32, Option<game::ExitWait>>,
    /// Games we could not open (anti-cheat): checked on foreground changes instead.
    fallback_games: Vec<game::GameProc>,
    fg_hook: HWINEVENTHOOK,
    worker_busy: bool,
    /// Uploaded clips per game of runs cut by a pause or "Zastavit", for the one summary.
    pending_summary: Vec<(String, usize)>,
    /// Paused and the user has not sent a clip by hand since: nothing uploads, not even
    /// clips marked `upload_now` earlier (a pause stops them too).
    hold: bool,
    retry_secs: u32,
    status: String,
    taskbar_created: u32,
    recorder: Option<recorder::Recorder>,
    /// Number of the recorder run; lines of older runs are ignored.
    rec_run: u32,
    rec: Rec,
    /// The run was asked to end; once it has, `sync_recorder` decides what next (the hotkey is free by then).
    rec_stopping: bool,
    rec_failures: u32,
    /// Tries to start again after `no_encoder` (`recorder::encoder_retry`).
    rec_encoder_tries: u32,
    rec_started: std::time::Instant,
    /// The own sound could not be loaded, the default one plays (shown in the window).
    rec_sound_failed: bool,
    /// The microphone should be recorded and cannot be (shown in the window).
    rec_no_microphone: bool,
    /// The user is picking the clip key in the window (`TIMER_KEY`).
    key_capture: bool,
    /// The first start asks the user to try the clip key: until then new clips stay here (`Picked`), so a picture of
    /// the desktop never goes to the party.
    practice_until: Option<std::time::Instant>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Messages that came while another one was being handled (`postpone`).
    static LATER: RefCell<Vec<(HWND, u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
}

/// The argument in the autostart value: it only tells the log who has started the client.
const AUTOSTART: &str = "--autostart";

/// Start with Windows (the same value as the switch in the window, `set_autostart`). `first`: turn it on. Later it only
/// follows the exe when that one moved, so what the user turned off stays off.
fn autostart(first: bool) {
    use windows_sys::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};
    let Ok(exe) = std::env::current_exe() else { return };
    let (key, name) = (w("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), w("Clipshare Next"));
    let want = w(&format!("\"{}\" {AUTOSTART}", exe.display()));
    let mut now = [0u16; 1024];
    let mut size = std::mem::size_of_val(&now) as u32;
    unsafe {
        let there = RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), now.as_mut_ptr() as *mut _, &mut size) == 0;
        if there && now.starts_with(&want) || !there && !first {
            return;
        }
        RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, want.as_ptr() as *const _, (want.len() * 2) as u32);
    }
}

/// Run `f` with the app. Re-entrant calls (a message pumped inside another
/// handler) are skipped instead of panicking; `postpone` keeps the messages for later.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let out = APP.with(|a| a.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)));
    if out.is_some() {
        for (hwnd, m, wp, lp) in LATER.with(|l| std::mem::take(&mut *l.borrow_mut())) {
            unsafe { PostMessageW(hwnd, m, wp, lp) };
        }
    }
    out
}

/// Windows delivers messages also inside some calls (the Recycle Bin, starting a program). The app is in use then, so
/// they come again once it is free: a clip saved at that moment must not get lost. `None` = handle it now.
unsafe fn postpone(hwnd: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if APP.with(|a| a.try_borrow_mut().is_ok()) {
        return None;
    }
    let (message, result) = match m {
        WM_TIMER => {
            SetTimer(hwnd, wp, 200, None);
            return Some(0);
        }
        // Its text is gone after this returns.
        WM_COPYDATA => ((hwnd, msg::WM_UI_COMMAND, 0, Box::into_raw(Box::new(ui_command(lp)?)) as LPARAM), 1),
        msg::WM_TRAY..=msg::WM_UI_COMMAND | WM_DISPLAYCHANGE => ((hwnd, m, wp, lp), 0),
        _ => return None,
    };
    LATER.with(|l| l.borrow_mut().push(message));
    Some(result)
}

/// JSON command of the window (clipshare-next-ui.exe).
unsafe fn ui_command(lp: LPARAM) -> Option<String> {
    let cds = &*(lp as *const COPYDATASTRUCT);
    (!cds.lpData.is_null() && cds.dwData == 2)
        .then(|| String::from_utf8_lossy(std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize)).into_owned())
}

fn run_ui_command(text: &str) {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
        with_app(|a| a.on_ui_command(&v));
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        // Installer: close the running daemon (and with it its ffmpeg) before replacing files.
        "--quit" => return quit_running(),
        // Uninstaller, when the user wants it: sign-in, settings, queue and logs.
        "--remove-data" => {
            quit_running();
            return remove_data();
        }
        // Installer, when the older client is here: its settings, sign-in and waiting clips.
        "--take-over" => return adopt::take_over(),
        _ => {}
    }
    unsafe {
        let mutex_name = w("Local\\ClipshareNextDaemon");
        CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Started again (Start menu): show the window. Not through the running one: right after Windows starts it can
            // be busy for a long time, and a click that does nothing looks broken.
            if arg != AUTOSTART {
                launch_ui(None);
            }
            return;
        }
    }

    let hwnd = create_window();
    if hwnd.is_null() {
        util::log("cannot create window");
        return;
    }
    util::log(&format!("started {}{}", env!("CARGO_PKG_VERSION"), if arg == AUTOSTART { " with Windows" } else { "" }));

    let mut cfg = Config::load();
    autostart(!cfg.autostart_set);
    if !cfg.autostart_set {
        cfg.autostart_set = true;
        cfg.save();
    }
    // No source yet: the window asks at the first start, and nothing is recorded until the user picks Clipshare.
    if let Some(s) = cfg.source.as_mut().filter(|s| s.kind == config::SourceKind::Custom) {
        // Picked by hand earlier: recognize the program from the clip names now.
        let kind = detect::classify(&s.folder);
        if kind != config::SourceKind::Custom {
            s.kind = kind;
            cfg.save();
        }
    }
    // Once a day at start, but not while the user already plays (no network during a game).
    if game::other_running(&cfg, 0).is_none() {
        games::spawn_refresh();
    }
    if cfg.adopt_party(creds::load(&cfg.api_base).is_some()) {
        cfg.save();
    }
    let tokens: HashMap<String, String> = cfg.parties.iter().filter_map(|p| Some((p.api.clone(), creds::load(&p.api)?))).collect();
    let mut q = Queue::load();
    q.prune();
    // Clips from before there could be more parties: they belong to the only one.
    let theirs = |c: &Clip| c.api.is_none() && (c.public_id.is_some() || c.upload.is_some() || c.tag_ids.iter().chain(c.user_tags.iter().flatten()).any(|t| *t > 0));
    if !cfg.parties.is_empty() {
        q.clips.iter_mut().filter(|c| theirs(c)).for_each(|c| c.api = Some(cfg.api_base.clone()));
    }

    let finalizer = finalize::spawn(hwnd as usize);
    let watcher = watched(&cfg)
        .and_then(|s| watcher::Watcher::start(hwnd as usize, s.folder.clone(), detect::ignored_dirs(s), new_clips(s)));

    let tray = Tray::new(hwnd);
    let taskbar_created = unsafe { RegisterWindowMessageW(w("TaskbarCreated").as_ptr()) };

    let app = App {
        hwnd,
        tray,
        cfg,
        tokens,
        queue: Arc::new(Mutex::new(q)),
        finalizer,
        watcher,
        waits: HashMap::new(),
        fallback_games: Vec::new(),
        fg_hook: std::ptr::null_mut(),
        worker_busy: false,
        pending_summary: Vec::new(),
        hold: true,
        retry_secs: 60,
        status: String::new(),
        taskbar_created,
        recorder: None,
        rec_run: 0,
        rec: Rec::Off,
        rec_stopping: false,
        rec_failures: 0,
        rec_encoder_tries: 0,
        rec_started: std::time::Instant::now(),
        rec_sound_failed: false,
        rec_no_microphone: false,
        key_capture: false,
        practice_until: None,
    };
    APP.with(|a| *a.borrow_mut() = Some(app));

    with_app(|a| {
        a.tray.add();
        a.restore_queue();
        a.refresh();
        // First start (or right after installing): the window asks for the Discord login.
        if !a.cfg.setup_done || arg == "--show" {
            launch_ui(None);
        }
        if a.watcher.is_none() && watched(&a.cfg).is_some() {
            a.arm_watch_timer();
        }
        a.arm_pause_timer();
        a.sync_recorder();
        a.maybe_start_worker();
        a.schedule_trim();
    });

    unsafe {
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    APP.with(|a| a.borrow_mut().take());
    util::log("stopped");
}

fn create_window() -> HWND {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = w(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        // A normal (never shown) window, not message-only, so it receives TaskbarCreated.
        CreateWindowExW(
            0,
            class.as_ptr(),
            w("Clipshare").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(result) = postpone(hwnd, m, wp, lp) {
        return result;
    }
    match m {
        msg::WM_TRAY => {
            match lp as u32 {
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                WM_LBUTTONUP => launch_ui(None),
                NIN_BALLOONUSERCLICK => launch_ui(Some("tag")),
                _ => {}
            }
            0
        }
        msg::WM_CLIP_SEEN => {
            let path: PathBuf = msg::take(lp);
            with_app(|a| a.on_clip_seen(path));
            0
        }
        msg::WM_CLIP_GONE => {
            let path: PathBuf = msg::take(lp);
            with_app(|a| a.on_clip_gone(path));
            0
        }
        msg::WM_CLIP_MOVED => {
            let (old, new): (PathBuf, PathBuf) = msg::take(lp);
            with_app(|a| a.on_clip_moved(&old, &new));
            0
        }
        msg::WM_UI_COMMAND => {
            let text: String = msg::take(lp);
            run_ui_command(&text);
            0
        }
        msg::WM_CLIP_FINAL => {
            let f: Final = msg::take(lp);
            with_app(|a| a.on_clip_final(f));
            0
        }
        msg::WM_GAME_ENDED => {
            with_app(|a| a.on_game_ended(wp as u32));
            0
        }
        msg::WM_WORKER => {
            let ev: Worker = msg::take(lp);
            with_app(|a| a.on_worker(ev));
            0
        }
        msg::WM_PAIR => {
            let ev: Pair = msg::take(lp);
            with_app(|a| a.on_pair(ev));
            0
        }
        msg::WM_FOREGROUND => {
            with_app(|a| a.on_foreground());
            0
        }
        msg::WM_RECORDER => {
            let (run, ev): (u32, recorder::Event) = msg::take(lp);
            with_app(|a| a.on_recorder(run, ev));
            0
        }
        WM_DISPLAYCHANGE => {
            // Also a game that changes the resolution, so the recorder says whether it has to start again.
            with_app(|a| {
                if let Some(r) = &mut a.recorder {
                    r.send("screens");
                } else if a.encoder_lost() {
                    // A driver that has just been installed: the encoder may be back.
                    a.rec_encoder_tries = 0;
                    a.arm_encoder_retry();
                }
            });
            0
        }
        WM_TIMER => {
            KillTimer(hwnd, wp);
            with_app(|a| match wp {
                TIMER_PAUSE => {
                    // Long pauses are timed in steps (a timer lasts at most ~24 days).
                    if a.cfg.is_paused() {
                        a.arm_pause_timer();
                    } else {
                        a.cfg.paused_until = 0;
                        a.cfg.save();
                        a.refresh();
                        a.maybe_start_worker();
                    }
                }
                TIMER_RETRY => a.maybe_start_worker(),
                TIMER_TRIM => trim_memory(),
                TIMER_WATCH => a.start_watcher(),
                TIMER_REC => {
                    if a.encoder_lost() {
                        util::log("trying the encoder again");
                        a.rec = Rec::Starting;
                    }
                    a.sync_recorder()
                }
                TIMER_KEY => a.capture_key(false),
                TIMER_REC_PAUSE => {
                    if !a.cfg.recording.is_paused() {
                        a.cfg.recording.paused_until = 0;
                        a.cfg.save();
                    }
                    a.arm_rec_pause_timer();
                    a.sync_recorder();
                }
                _ => {}
            });
            0
        }
        WM_COPYDATA => {
            if let Some(text) = ui_command(lp) {
                run_ui_command(&text);
            }
            1
        }
        msg::WM_WATCH_LOST => {
            with_app(|a| {
                a.watcher = None;
                a.arm_watch_timer();
            });
            0
        }
        WM_ENDSESSION => {
            if wp != 0 {
                util::log("Windows ends");
            }
            0
        }
        msg::WM_SHOW_UI => {
            launch_ui(None);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => {
            let tc = with_app(|a| a.taskbar_created).unwrap_or(0);
            if tc != 0 && m == tc {
                with_app(|a| a.tray.add());
                return 0;
            }
            DefWindowProcW(hwnd, m, wp, lp)
        }
    }
}

unsafe extern "system" fn on_foreground_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _obj: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    // Runs on the main thread; hand it to the window so the app borrow is clean. (Skipped while the app is in use:
    // the next change comes soon.)
    if let Some(hwnd) = with_app(|a| a.hwnd as usize) {
        msg::post_plain(hwnd, msg::WM_FOREGROUND, 0);
    }
}

/// The clip folder to watch. Also the own recorder's: its clips come straight from it, but one deleted in Explorer
/// has to go from the library too.
fn watched(cfg: &Config) -> Option<&config::Source> {
    cfg.source.as_ref()
}

/// Which new files in the watched folder are clips to take: none of the own recorder's (it says so itself).
fn new_clips(s: &config::Source) -> fn(&std::path::Path) -> bool {
    if s.kind == config::SourceKind::Clipshare {
        |_| false
    } else {
        detect::name_filter(s)
    }
}

/// A folder with clips that the window sent: one picked by hand gets recognized by the names of its clips.
fn picked_source(v: &serde_json::Value) -> Option<config::Source> {
    let folder = PathBuf::from(v["folder"].as_str()?);
    let kind = match v["kind"].as_str() {
        Some("Clipshare") => config::SourceKind::Clipshare,
        Some("Nvidia") => config::SourceKind::Nvidia,
        Some("Medal") => config::SourceKind::Medal,
        Some("SteelSeries") => config::SourceKind::SteelSeries,
        Some("Amd") => config::SourceKind::Amd,
        _ => detect::classify(&folder),
    };
    folder.is_dir().then_some(config::Source { kind, folder })
}

/// `Videos\Clipshare\Clipshare <time>.mp4` -> `Videos\Clipshare\<game>\<game> <time>.mp4`. It stays where it was when that fails.
fn into_folder(path: PathBuf, game: &str) -> PathBuf {
    let Some((dir, file)) = path.parent().zip(path.file_name().and_then(|f| f.to_str())) else { return path };
    let dir = dir.join(game);
    let new = dir.join(file.strip_prefix("Clipshare ").map_or(file.to_string(), |time| format!("{game} {time}")));
    if new.exists() || std::fs::create_dir_all(&dir).is_err() || std::fs::rename(&path, &new).is_err() {
        util::log(&format!("{} stays outside of the folder {game}", path.display()));
        return path;
    }
    new
}

fn trim_memory() {
    unsafe {
        K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Menu built without holding the app borrow: TrackPopupMenu runs its own message loop.
fn show_menu(hwnd: HWND) {
    let Some((status, paired, member, paused, rec)) = with_app(|a| (a.status.clone(), a.signed(), !a.cfg.parties.is_empty(), a.cfg.is_paused(), a.rec.clone())) else {
        return;
    };
    unsafe {
        let menu = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            let t = w(text);
            AppendMenuW(menu, flags, id, t.as_ptr());
        };
        add(MF_STRING | MF_GRAYED, 0, &status);
        // The own recorder: it is always clear that the screen is being recorded, and how to stop it.
        match &rec {
            Rec::Off => {}
            Rec::Paused { .. } => {
                add(MF_STRING | MF_GRAYED, 0, util::t("tray.recordingPaused"));
                add(MF_STRING, CMD_REC_RESUME, util::t("tray.resumeRecording"));
            }
            Rec::Failed { .. } => add(MF_STRING | MF_GRAYED, 0, util::t("tray.recorderFailed")),
            Rec::Starting | Rec::Recording { .. } => {
                let line = match &rec {
                    Rec::Recording { key, .. } => util::tf("tray.recordingKey", &[("key", key.clone())]),
                    _ => util::t("tray.recording").to_string(),
                };
                add(MF_STRING | MF_GRAYED, 0, &line);
                let sub = CreatePopupMenu();
                for (id, key) in [(CMD_REC_PAUSE_20, "tray.pauseFor20"), (CMD_REC_PAUSE_60, "tray.pauseFor60"), (CMD_REC_PAUSE_ON, "tray.pauseUntilOn")] {
                    let t = w(util::t(key));
                    AppendMenuW(sub, MF_STRING, id, t.as_ptr());
                }
                let t = w(util::t("tray.pauseRecording"));
                AppendMenuW(menu, MF_STRING | MF_POPUP, sub as usize, t.as_ptr());
            }
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        add(MF_STRING, CMD_OPEN_UI, util::t("tray.openQueue"));
        if paired {
            if paused {
                add(MF_STRING, CMD_RESUME, util::t("tray.resumeAutoUpload"));
            } else {
                add(MF_STRING, CMD_PAUSE, util::t("tray.pauseAutoUpload"));
            }
        } else {
            add(MF_STRING, CMD_LOGIN, util::t("tray.signDiscord"));
        }
        add(MF_STRING, CMD_OPEN_FOLDER, util::t("tray.openClipFolder"));
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        if paired {
            add(MF_STRING, CMD_UNPAIR, util::t("tray.signOut"));
        }
        add(MF_STRING, CMD_QUIT, util::t("tray.quit"));

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        if cmd as usize == CMD_QUIT {
            DestroyWindow(hwnd);
        } else if cmd as usize == CMD_OPEN_UI {
            launch_ui(None);
        } else if cmd as usize == CMD_LOGIN && !member {
            // No party yet: the window asks for its address.
            launch_ui(Some("login"));
        } else if cmd != 0 {
            with_app(|a| a.on_command(cmd as usize));
        }
    }
}

fn shell_open(target: &str) {
    shell_open_args(target, None);
}

fn shell_open_args(target: &str, args: Option<&str>) {
    let t = w(target);
    let op = w("open");
    let a = args.map(w);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            t.as_ptr(),
            a.as_ref().map_or(std::ptr::null(), |a| a.as_ptr()),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Close the running daemon and wait (max 10 s) until it is gone.
fn quit_running() {
    quit_window(CLASS);
}

fn quit_window(class: &str) {
    unsafe {
        let hwnd = FindWindowW(w(class).as_ptr(), std::ptr::null());
        if hwnd.is_null() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        if !process.is_null() {
            WaitForSingleObject(process, 10_000);
            CloseHandle(process);
        }
    }
}

/// Everything the client stored for this Windows user, except the clips themselves.
fn remove_data() {
    let cfg = Config::load();
    creds::delete(&cfg.api_base);
    cfg.parties.iter().for_each(|p| creds::delete(&p.api));
    remove_tree(&util::config_dir());
    remove_tree(&util::data_dir());
}

/// `remove_dir_all`, with a plain walk as fallback: std refuses paths with a
/// junction in them (redirected AppData, error 4395), the walk just follows the path.
fn remove_tree(dir: &std::path::Path) {
    if std::fs::remove_dir_all(dir).is_ok() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            // A link inside is removed itself, never what it points to.
            match e.file_type() {
                Ok(t) if t.is_symlink() => {
                    if std::fs::remove_file(&p).is_err() {
                        let _ = std::fs::remove_dir(&p);
                    }
                }
                Ok(t) if t.is_dir() => remove_tree(&p),
                _ => {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Open the window (clipshare-ui.exe next to this exe). It is a separate
/// process that exits when closed, so it costs nothing while hidden.
fn launch_ui(view: Option<&str>) {
    let ui = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("clipshare-next-ui.exe")));
    match ui {
        Some(path) if path.exists() => {
            let args = view.map(|v| format!("--view={v}"));
            shell_open_args(&path.to_string_lossy(), args.as_deref());
        }
        _ => util::log("clipshare-next-ui.exe not found"),
    }
}

/// "3 klipy" / "3 clips" in the system language.
fn klipy(n: usize) -> String {
    // Czech plural forms; English uses the same words for few and many.
    let key = match n {
        1 => "clips.one",
        2..=4 => "clips.few",
        _ => "clips.many",
    };
    util::tf(key, &[("n", n.to_string())])
}

impl App {
    /// In a party, at least one.
    fn signed(&self) -> bool {
        !self.tokens.is_empty()
    }

    /// Recompute the tray color and tooltip from the queue.
    fn refresh(&mut self) {
        let q = self.queue.lock().unwrap();
        let converting = q.count(State::Converting);
        let uploading = q.count(State::Uploading) + converting;
        let waiting = q.count(State::WaitingGame);
        let ready = q.count(State::Ready);
        let failed = q.count(State::Failed);
        drop(q);
        let recording = matches!(self.rec, Rec::Recording { .. } | Rec::Starting);
        let (state, tip) = if matches!(self.rec, Rec::Failed { .. }) {
            (TrayState::Red, util::t("tray.recorderFailed").to_string())
        } else if self.cfg.solo && !self.signed() {
            (if recording { TrayState::Yellow } else { TrayState::Gray }, util::t("tray.solo").to_string())
        } else if !self.signed() {
            (TrayState::Gray, util::t("tray.signedOut").to_string())
        } else if self.cfg.source.is_none() {
            (TrayState::Red, util::t("tray.clipFolderNotFound").to_string())
        } else if failed > 0 {
            (TrayState::Red, util::tf("tray.failedUpload", &[("clips", klipy(failed))]))
        } else if self.cfg.is_paused() {
            (TrayState::Gray, util::t("tray.autoUploadPaused").to_string())
        } else if converting > 0 {
            (TrayState::Purple, util::tf("tray.optimizing", &[("n", (uploading + ready).to_string())]))
        } else if uploading > 0 || (self.worker_busy && ready > 0) {
            (TrayState::Purple, util::tf("tray.uploading", &[("n", (uploading + ready).to_string())]))
        } else if waiting > 0 {
            (TrayState::Yellow, util::t("tray.waitingGameEnd").to_string())
        } else {
            (TrayState::Yellow, util::t("tray.allSet").to_string())
        };
        self.status = tip.trim_start_matches("Clipshare: ").to_string();
        if let Some(c) = self.status.get(..1) {
            self.status = c.to_uppercase() + &self.status[1..];
        }
        self.tray.set(state, &tip, recording);
    }

    /// (Re)start watching the clip folder; when it is missing, try again in a minute.
    fn start_watcher(&mut self) {
        self.watcher = None; // stops the old watcher thread
        unsafe { KillTimer(self.hwnd, TIMER_WATCH) };
        let Some(s) = watched(&self.cfg) else { return };
        self.watcher = watcher::Watcher::start(self.hwnd as usize, s.folder.clone(), detect::ignored_dirs(s), new_clips(s));
        if self.watcher.is_none() {
            self.arm_watch_timer();
        } else {
            util::log(&format!("watching {}", s.folder.display()));
        }
    }

    fn arm_watch_timer(&self) {
        unsafe { SetTimer(self.hwnd, TIMER_WATCH, WATCH_RETRY_MS, None) };
    }

    fn schedule_trim(&self) {
        unsafe { SetTimer(self.hwnd, TIMER_TRIM, 5_000, None) };
    }

    /// After a restart: resume what was in flight.
    fn restore_queue(&mut self) {
        let mut q = self.queue.lock().unwrap();
        let procs = game::processes();
        let mut wait_for: Vec<(u32, String)> = Vec::new();
        // Deleted while the daemon did not run.
        q.clips.retain(|c| c.path.exists() || !queue::forgets_missing(c));
        for c in q.clips.iter_mut() {
            match c.state {
                State::Finalizing => {
                    let _ = self.finalizer.send(finalize::Job { path: c.path.clone(), done: false });
                }
                State::Uploading | State::Converting => {
                    c.state = State::Ready;
                    c.convert_pct = None;
                    // Continues from the last finished part.
                    c.up_sent = c.upload.as_ref().map_or(0, |u| u.etags.len() as u64 * pipeline::PART_SIZE).min(c.size);
                    c.up_bps = 0;
                }
                State::WaitingGame => {
                    let still = match (c.game_pid, &c.game_exe) {
                        (Some(pid), Some(exe)) => procs.iter().any(|(p, e)| *p == pid && e == exe),
                        _ => false,
                    };
                    if still {
                        wait_for.push((c.game_pid.unwrap(), c.game_exe.clone().unwrap()));
                    } else {
                        c.state = State::Ready;
                    }
                }
                _ => {}
            }
        }
        q.save();
        drop(q);
        for (pid, exe) in wait_for {
            self.watch_game(game::GameProc { pid, exe });
        }
    }

    fn watch_game(&mut self, g: game::GameProc) {
        if self.waits.contains_key(&g.pid) || self.fallback_games.iter().any(|f| f.pid == g.pid) {
            return;
        }
        match game::wait_for_exit(self.hwnd, g.pid) {
            Some(wait) => {
                self.waits.insert(g.pid, Some(wait));
            }
            None => {
                self.fallback_games.push(g);
                if self.fg_hook.is_null() {
                    self.fg_hook = unsafe {
                        SetWinEventHook(
                            EVENT_SYSTEM_FOREGROUND,
                            EVENT_SYSTEM_FOREGROUND,
                            std::ptr::null_mut(),
                            Some(on_foreground_event),
                            0,
                            0,
                            WINEVENT_OUTOFCONTEXT,
                        )
                    };
                }
            }
        }
    }

    // ---------- own recorder (docs/recorder.md part 15) ----------

    fn recording_wanted(&self) -> bool {
        self.cfg.source.as_ref().is_some_and(|s| s.kind == config::SourceKind::Clipshare) && !self.cfg.recording.is_paused()
    }

    /// Starts or stops the recorder to match the settings. While a run is ending, waits for it (it holds the key).
    fn sync_recorder(&mut self) {
        if !self.encoder_lost() || !self.recording_wanted() {
            unsafe { KillTimer(self.hwnd, TIMER_REC) }; // else the next try is waiting in it
        }
        if self.rec_stopping {
            return;
        }
        let wanted = self.recording_wanted();
        if wanted && self.recorder.is_none() {
            if matches!(&self.rec, Rec::Failed { code } if recorder::is_final(code)) {
                return; // waits for a change in the settings
            }
            let folder = self.cfg.source.as_ref().map(|s| s.folder.clone()).unwrap_or_else(|| config::recorder_source().folder);
            self.rec_run += 1;
            self.rec_started = std::time::Instant::now();
            self.rec_sound_failed = false;
            self.rec_no_microphone = false;
            match recorder::Recorder::start(self.hwnd as usize, self.rec_run, &self.cfg.recording, &folder) {
                Ok(r) => {
                    util::log(&format!("recorder started ({})", recorder::args(&self.cfg.recording, &folder).join(" ")));
                    self.recorder = Some(r);
                    self.rec = Rec::Starting;
                }
                Err(e) => {
                    util::log(&format!("recorder not started: {e}"));
                    self.rec = Rec::Failed { code: "missing".into() };
                }
            }
        } else if !wanted && self.recorder.is_some() {
            self.stop_recorder();
        } else if !wanted {
            self.rec = if self.recording_wanted_but_paused() { Rec::Paused { until: self.cfg.recording.paused_until } } else { Rec::Off };
        }
        self.write_rec_status();
        self.refresh();
    }

    /// There is no encoder now, but recording has worked on this PC.
    fn encoder_lost(&self) -> bool {
        self.cfg.recording_worked && matches!(&self.rec, Rec::Failed { code } if code == "no_encoder")
    }

    fn arm_encoder_retry(&mut self) {
        if let Some(secs) = recorder::encoder_retry(self.rec_encoder_tries) {
            self.rec_encoder_tries += 1;
            util::log(&format!("the encoder is gone, trying again in {secs} s"));
            unsafe { SetTimer(self.hwnd, TIMER_REC, secs * 1000, None) };
        }
    }

    fn recording_wanted_but_paused(&self) -> bool {
        self.cfg.source.as_ref().is_some_and(|s| s.kind == config::SourceKind::Clipshare) && self.cfg.recording.is_paused()
    }

    /// Asks the recorder to end (its buffer goes away with it); `on_recorder` gets `Exited` and syncs again.
    fn stop_recorder(&mut self) {
        if self.recorder.take().is_some() {
            self.rec_stopping = true;
        }
    }

    /// New settings: the recorder starts again with them (and an error waiting for a change is forgotten).
    fn restart_recorder(&mut self) {
        if matches!(self.rec, Rec::Failed { .. }) {
            self.rec = Rec::Off;
        }
        self.rec_failures = 0;
        self.rec_encoder_tries = 0;
        self.stop_recorder();
        self.sync_recorder();
    }

    /// Changed settings: what can change while recording does, so a look around the settings does not throw the
    /// buffer away. Only another length or quality starts the recorder again.
    fn apply_recording(&mut self, new: config::Recording) {
        let old = std::mem::replace(&mut self.cfg.recording, new);
        self.cfg.save();
        // A sound deleted in the window: its file here goes to the Recycle Bin, the original was never touched.
        for gone in old.sounds.iter().filter(|s| !self.cfg.recording.sounds.iter().any(|n| n.id == s.id)) {
            if let Some(file) = config::sound_file(&gone.id).map(|f| recorder::sounds_dir().join(f)).filter(|f| f.is_file()) {
                util::to_recycle_bin(&file);
            }
        }
        let live = recorder::live_changes(&old, &self.cfg.recording).filter(|_| matches!(self.rec, Rec::Recording { .. }));
        let (Some(lines), Some(r)) = (&live, &mut self.recorder) else {
            self.key_capture = false;
            return self.restart_recorder();
        };
        for line in lines {
            util::log(&format!("recorder <- {line}"));
            r.send(line);
            if line.starts_with("sound ") {
                self.rec_sound_failed = false;
            }
        }
        self.write_rec_status();
    }

    /// The window picks the clip key: the recorder gives its key up (otherwise the window would never see it pressed
    /// and a clip would be saved), then takes it back.
    fn capture_key(&mut self, on: bool) {
        unsafe { KillTimer(self.hwnd, TIMER_KEY) };
        if let (Some(r), true) = (&mut self.recorder, on || self.key_capture) {
            if on {
                r.send("release");
            } else {
                recorder::key_lines(&self.cfg.recording).iter().for_each(|l| r.send(l));
            }
        }
        self.key_capture = on;
        if on {
            unsafe { SetTimer(self.hwnd, TIMER_KEY, KEY_CAPTURE_MS, None) };
        }
    }

    fn on_recorder(&mut self, run: u32, ev: recorder::Event) {
        if run != self.rec_run {
            return;
        }
        match ev {
            recorder::Event::Ready { key, moved, codec, fps, bitrate } => {
                util::log(&format!("recording, key {key}, {codec}, {fps} FPS, {} Mbit/s", bitrate / 1_000_000));
                self.rec = Rec::Recording { key, moved, codec, fps, bitrate, taken: Vec::new() };
                self.rec_encoder_tries = 0;
                if !self.cfg.recording_worked {
                    self.cfg.recording_worked = true;
                    self.cfg.save();
                }
            }
            recorder::Event::Key { slot, key, moved } => {
                util::log(&format!("{slot} key {}", key.as_deref().unwrap_or("none")));
                if let Rec::Recording { key: k, moved: m, taken, .. } = &mut self.rec {
                    if slot == "clip" {
                        (*k, *m) = (key.unwrap_or_default(), moved);
                    } else {
                        taken.retain(|s| *s != slot);
                    }
                }
            }
            recorder::Event::KeyFailed { slot, code } => {
                util::log(&format!("{slot} key not set: {code}"));
                if let Rec::Recording { key, taken, .. } = &mut self.rec {
                    if slot == "clip" {
                        self.cfg.recording.key = Some(key.clone());
                        self.cfg.save();
                    } else if !taken.contains(&slot) {
                        taken.push(slot);
                    }
                }
            }
            recorder::Event::Saved { slot, path, end_ms, .. } => self.on_recorded_clip(slot, path, end_ms),
            recorder::Event::Skipped { reason, detail } => {
                util::log(&format!("clip not saved: {reason} {detail}"));
                // No sound has played, so the user knows only from this that the moment is not saved.
                match reason.as_str() {
                    "write" => {
                        let folder = self.cfg.source.as_ref().map_or(String::new(), |s| s.folder.display().to_string());
                        self.tray.notify(util::t("tray.clipNotSaved"), &util::tf("tray.clipNotWritten", &[("folder", folder), ("why", detail)]));
                    }
                    "empty" => self.tray.notify(util::t("tray.clipNotSaved"), util::t("tray.clipTooEarly")),
                    _ => {}
                }
            }
            recorder::Event::Microphone { ok } => {
                util::log(if ok { "microphone is back" } else { "no microphone to record" });
                self.rec_no_microphone = !ok;
            }
            recorder::Event::Playing { pids } => {
                let game = game::heard(&self.cfg, &pids);
                if let Some(r) = &mut self.recorder {
                    r.send(&game.map_or("game".into(), |pid| format!("game {pid}")));
                }
            }
            recorder::Event::MonitorChanged => {
                util::log("another monitor to record");
                return self.restart_recorder();
            }
            recorder::Event::SoundFailed => self.rec_sound_failed = true,
            recorder::Event::Error { code, detail } => {
                util::log(&format!("recorder error: {code}: {}", detail.split_whitespace().collect::<Vec<_>>().join(" ")));
                self.rec = Rec::Failed { code };
            }
            recorder::Event::Exited => {
                self.recorder = None;
                if std::mem::take(&mut self.rec_stopping) {
                    if !matches!(self.rec, Rec::Failed { .. }) {
                        self.rec = Rec::Off;
                    }
                    self.sync_recorder();
                    return;
                }
                if self.encoder_lost() && self.recording_wanted() {
                    self.arm_encoder_retry();
                }
                let failed_for_good = matches!(&self.rec, Rec::Failed { code } if recorder::is_final(code));
                if !failed_for_good && self.recording_wanted() {
                    // Crashed or the driver reset: start again, later each time it ends soon after starting.
                    self.rec_failures = if self.rec_started.elapsed().as_secs() > 60 { 1 } else { self.rec_failures + 1 };
                    let secs = (1u32 << self.rec_failures.min(6)).min(60);
                    util::log(&format!("recorder ended, starting again in {secs} s"));
                    self.rec = Rec::Starting;
                    unsafe { SetTimer(self.hwnd, TIMER_REC, secs * 1000, None) };
                }
            }
        }
        self.write_rec_status();
        self.refresh();
    }

    /// The game of a new clip goes to its tags right away, without a network and without anybody in voice.
    fn tag_game(&mut self, clip: &mut Clip, g: &game::GameProc) {
        let Some(known) = games::known(&g.exe, game::full_path(g.pid).as_deref(), &self.cfg.custom_games) else { return };
        let (tag, changed) = self.cfg.game_tag(&known);
        clip.user_tags = tag.map(|t| vec![t]);
        clip.game_name = Some(known.name);
        if changed {
            self.cfg.save();
        }
    }

    /// A clip from the own recorder goes straight to the queue. Only a game on a list counts (no foreground guess).
    fn on_recorded_clip(&mut self, slot: String, path: PathBuf, end_ms: i64) {
        if self.queue.lock().unwrap().has_path(&path) {
            return;
        }
        let game = game::detect_known(&self.cfg);
        if game.is_some() {
            self.stop_for_game();
        }
        let name = game.as_ref().map_or("Desktop".to_string(), |g| games::folder_name(&games::name_of(&g.exe, game::full_path(g.pid).as_deref(), &self.cfg.custom_games)));
        let path = into_folder(path, &name);
        let mut clip = Clip::new(path.clone());
        clip.end_unix = end_ms as f64 / 1000.0;
        clip.cut = true;
        clip.slot = slot;
        clip.manual = self.practice_until.is_some_and(|t| t > std::time::Instant::now());
        match game {
            Some(g) => {
                util::log(&format!("recorded clip {} during {} (pid {})", path.display(), g.exe, g.pid));
                self.tag_game(&mut clip, &g);
                clip.game_pid = Some(g.pid);
                clip.game_exe = Some(g.exe.clone());
                self.watch_game(g);
            }
            None => {
                util::log(&format!("recorded clip {} with no game", path.display()));
                clip.no_game = true;
            }
        }
        {
            let mut q = self.queue.lock().unwrap();
            q.clips.push(clip);
            q.save();
        }
        let _ = self.finalizer.send(finalize::Job { path, done: true });
        self.refresh();
    }

    /// `recorder.json` for the window: what the recorder does now (the window reads it, nothing else does).
    fn write_rec_status(&self) {
        let mut v = serde_json::to_value(&self.rec).unwrap_or_default();
        v["sound_failed"] = self.rec_sound_failed.into();
        v["no_microphone"] = self.rec_no_microphone.into();
        let path = util::data_dir().join("recorder.json");
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    fn pause_recording(&mut self, until: u64) {
        self.cfg.recording.paused_until = until;
        self.cfg.save();
        self.arm_rec_pause_timer();
        self.sync_recorder();
    }

    fn arm_rec_pause_timer(&self) {
        unsafe { KillTimer(self.hwnd, TIMER_REC_PAUSE) };
        let until = self.cfg.recording.paused_until;
        if !self.cfg.recording.is_paused() || until == config::PAUSED_FOREVER {
            return;
        }
        let left = (until as f64 - util::now_unix()).clamp(1.0, 7.0 * 86_400.0);
        unsafe { SetTimer(self.hwnd, TIMER_REC_PAUSE, (left * 1000.0) as u32, None) };
    }

    fn on_clip_seen(&mut self, path: PathBuf) {
        if self.queue.lock().unwrap().has_path(&path) {
            return;
        }
        let mut clip = Clip::new(path.clone());
        if let Some(g) = game::detect(&self.cfg) {
            self.stop_for_game();
            util::log(&format!("clip {} during {} (pid {})", path.display(), g.exe, g.pid));
            self.tag_game(&mut clip, &g);
            clip.game_pid = Some(g.pid);
            clip.game_exe = Some(g.exe.clone());
            self.watch_game(g);
        } else {
            util::log(&format!("clip {} with no game running", path.display()));
        }
        {
            let mut q = self.queue.lock().unwrap();
            q.clips.push(clip);
            q.save();
        }
        let _ = self.finalizer.send(finalize::Job { path, done: false });
        self.refresh();
    }

    /// A file deleted by hand goes from the list too. Uploaded ones stay (they are on Clipshare), and so does one the
    /// worker has open.
    fn on_clip_gone(&mut self, path: PathBuf) {
        if path.exists() {
            return;
        }
        let mut q = self.queue.lock().unwrap();
        let before = q.clips.len();
        q.clips.retain(|c| c.path != path || !queue::forgets_missing(c));
        if q.clips.len() != before {
            util::log(&format!("{} was deleted, forgotten", path.display()));
            q.save();
            drop(q);
            self.refresh();
        }
    }

    /// A clip or a whole folder with clips has another name in Explorer: the clips keep all they have.
    fn on_clip_moved(&mut self, old: &Path, new: &Path) {
        let mut q = self.queue.lock().unwrap();
        let n = q.moved(old, new);
        if n > 0 {
            util::log(&format!("{} is now {} ({n} clips)", old.display(), new.display()));
            q.save();
            drop(q);
            self.refresh();
        }
    }

    /// The user plays now: the clip that is just being sent is finished, the others wait for the end of the game
    /// (`maybe_start_worker`). Only a conversion stops, that would take the graphics card from the game.
    fn stop_for_game(&self) {
        let running = |c: &Clip| c.state == State::Converting && !c.upload_now;
        if self.worker_busy && self.queue.lock().unwrap().clips.iter().any(running) {
            util::log("a game runs, the conversion waits for its end");
            util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn game_running(&self, pid: u32) -> bool {
        self.waits.contains_key(&pid) || self.fallback_games.iter().any(|g| g.pid == pid)
    }

    fn on_clip_final(&mut self, f: Final) {
        let mut q = self.queue.lock().unwrap();
        match f {
            Final::Gone { path } => {
                q.clips.retain(|c| !(c.path == path && c.state == State::Finalizing));
            }
            Final::Broken { path } => {
                // Added by hand: say what is wrong with it. One that only lies in the folder is of no interest.
                q.clips.retain(|c| !(c.path == path && c.state == State::Finalizing && !c.manual));
                if let Some(c) = q.clips.iter_mut().find(|c| c.path == path && c.state == State::Finalizing) {
                    c.state = State::Failed;
                    c.error = Some("video".into());
                    c.upload_now = false;
                }
            }
            Final::Ready { path, duration, size, end_unix } => {
                let running: Vec<u32> = q.clips.iter().filter_map(|c| c.game_pid).filter(|p| self.game_running(*p)).collect();
                let hash = util::quick_hash(&path);
                let ignored = hash.as_deref().is_some_and(|h| q.ignored_hash(h));
                if let Some(c) = q.clips.iter_mut().find(|c| c.path == path) {
                    c.duration = duration;
                    c.size = size;
                    c.end_unix = end_unix;
                    // Recorder clip: the party gets the last N seconds, preselected in the editor too. Who asks for a
                    // longer or a party clip wants all of it, and who clips alone has no party to send a part to.
                    // The best part only: the whole clip goes to Clipshare unless the user cuts it (multi-POV moments).
                    if c.cut && !self.cfg.solo && c.trim.is_none() && !matches!(c.slot.as_str(), "long" | "party") {
                        c.trim = self.cfg.recording.send_len.map(|n| n as f64).filter(|n| duration > n + 0.5).map(|n| (duration - n, duration));
                    }
                    c.hash = hash;
                    c.state = if c.manual && c.upload_now && !self.cfg.solo {
                        c.decision = Some(queue::Decision::Upload);
                        State::Ready
                    } else if c.manual && c.decision == Some(queue::Decision::Solo) {
                        State::Manual
                    } else if ignored {
                        State::Ignored
                    } else if c.manual && !self.cfg.solo {
                        c.decision = Some(queue::Decision::Picked);
                        State::Manual
                    } else if self.cfg.solo {
                        c.decision = Some(queue::Decision::Solo);
                        State::Manual
                    } else {
                        match c.game_pid {
                            Some(pid) if running.contains(&pid) => State::WaitingGame,
                            _ => State::Ready,
                        }
                    };
                    util::log(&format!("clip ready {} ({duration:.1}s, {:?})", path.display(), c.state));
                }
            }
        }
        q.save();
        drop(q);
        self.refresh();
        self.maybe_start_worker();
    }

    fn on_game_ended(&mut self, pid: u32) {
        self.waits.remove(&pid); // drops the wait registration
        self.fallback_games.retain(|g| g.pid != pid);
        if self.fallback_games.is_empty() && !self.fg_hook.is_null() {
            unsafe { UnhookWinEvent(self.fg_hook) };
            self.fg_hook = std::ptr::null_mut();
        }
        util::log(&format!("game {pid} ended"));
        // Another game still running (one already holding clips, else any known game):
        // its clips wait for that one, so nothing uploads while the user still plays.
        let next = self
            .waits
            .keys()
            .copied()
            .chain(self.fallback_games.iter().map(|g| g.pid))
            .find(|p| *p != pid)
            .and_then(|p| self.queue.lock().unwrap().clips.iter().find(|c| c.game_pid == Some(p)).and_then(|c| c.game_exe.clone()).map(|exe| game::GameProc { pid: p, exe }))
            .or_else(|| game::other_running(&self.cfg, pid));
        {
            let mut q = self.queue.lock().unwrap();
            for c in q.clips.iter_mut() {
                if c.game_pid == Some(pid) && c.state == State::WaitingGame {
                    match &next {
                        Some(g) => {
                            c.game_pid = Some(g.pid);
                            c.game_exe = Some(g.exe.clone());
                        }
                        None => c.state = State::Ready,
                    }
                }
            }
            q.save();
        }
        if let Some(g) = next {
            util::log(&format!("{} (pid {}) still running, clips keep waiting", g.exe, g.pid));
            self.watch_game(g);
        }
        self.refresh();
        self.maybe_start_worker();
    }

    /// Fallback for games we could not open: the foreground changed, is the game still alive?
    fn on_foreground(&mut self) {
        let ended: Vec<u32> = self.fallback_games.iter().filter(|g| !game::is_running(g)).map(|g| g.pid).collect();
        for pid in ended {
            self.on_game_ended(pid);
        }
    }

    fn maybe_start_worker(&mut self) {
        if self.worker_busy {
            return;
        }
        if !self.signed() {
            return;
        }
        self.wait_for_game();
        {
            // Paused: only clips the user sent by hand ("Nahrát", "Nahrát hned") go.
            let paused = self.cfg.is_paused();
            let q = self.queue.lock().unwrap();
            if (paused && self.hold) || !q.clips.iter().any(|c| {
                // A clip of a party whose sign-in is over waits for the next one.
                // Also a clip still in the game, to know right away whether it is for the party.
                let open = c.state == State::Ready && (!paused || c.upload_now) || c.state == State::WaitingGame && c.decision.is_none() && !paused;
                open && c.api.as_ref().map_or(true, |a| self.tokens.contains_key(a))
            }) {
                return;
            }
        }
        self.worker_busy = true;
        pipeline::spawn_uploads(self.hwnd as usize, self.queue.clone(), self.cfg.clone(), self.accounts());
        self.refresh();
    }

    /// Clips left from before (a retry, the start of the PC) do not go out while the user already plays again.
    fn wait_for_game(&mut self) {
        let mut q = self.queue.lock().unwrap();
        let ours = |c: &Clip| c.state == State::Ready && !c.upload_now;
        if !q.clips.iter().any(ours) {
            return;
        }
        let Some(g) = game::other_running(&self.cfg, 0) else { return };
        for c in q.clips.iter_mut().filter(|c| ours(c)) {
            c.state = State::WaitingGame;
            c.game_pid = Some(g.pid);
            c.game_exe = Some(g.exe.clone());
        }
        q.save();
        drop(q);
        util::log(&format!("{} (pid {}) runs, clips wait for its end", g.exe, g.pid));
        self.watch_game(g);
        self.refresh();
    }

    fn accounts(&self) -> Vec<pipeline::Account> {
        let account = |p: &config::Party| Some(pipeline::Account { api: p.api.clone(), token: self.tokens.get(&p.api)?.clone(), uid: p.discord_uid.clone() });
        self.cfg.parties.iter().filter_map(account).collect()
    }

    /// One summary per game: a run cut by a pause, "Zastavit" or an error adds to the next one.
    fn add_summary(&mut self, summary: Vec<(String, usize)>) {
        for (g, n) in summary {
            match self.pending_summary.iter_mut().find(|(pg, _)| *pg == g) {
                Some(p) => p.1 += n,
                None => self.pending_summary.push((g, n)),
            }
        }
    }

    fn on_worker(&mut self, ev: Worker) {
        match ev {
            Worker::Progress => self.refresh(),
            Worker::Finished { summary, stopped } => {
                self.worker_busy = false;
                self.retry_secs = 60;
                self.refresh();
                self.add_summary(summary);
                let summary = if stopped { Vec::new() } else { std::mem::take(&mut self.pending_summary) };
                if self.cfg.notify_summary && !summary.is_empty() {
                    let total: usize = summary.iter().map(|(_, n)| n).sum();
                    // One game with a known name: "Nahrané 3 klipy ze hry Valorant".
                    let game = (summary.len() == 1 && !summary[0].0.is_empty()).then(|| summary[0].0.as_str());
                    let title = match game {
                        Some(g) => util::tf("tray.uploadedFromGame", &[("clips", klipy(total)), ("game", g.to_string())]),
                        None => util::tf("tray.uploaded", &[("clips", klipy(total))]),
                    };
                    self.tray.notify(&title, util::t("tray.clickAddTitlesTags"));
                }
                // Clips that became ready meanwhile.
                self.maybe_start_worker();
                self.schedule_trim();
            }
            Worker::Retry { secs, summary } => {
                self.worker_busy = false;
                self.add_summary(summary);
                let wait = secs.max(self.retry_secs);
                self.retry_secs = (self.retry_secs * 2).min(30 * 60);
                unsafe { SetTimer(self.hwnd, TIMER_RETRY, wait * 1000, None) };
                // The window shows when the next try runs.
                {
                    let mut q = self.queue.lock().unwrap();
                    let at = util::now_unix() + wait as f64;
                    for c in q.clips.iter_mut().filter(|c| c.state == State::Ready && c.error.is_some()) {
                        c.retry_unix = at;
                    }
                    q.save();
                }
                self.refresh();
                self.schedule_trim();
            }
            Worker::Unauthorized { api } => self.signed_out(&api, true),
        }
    }

    fn on_pair(&mut self, ev: Pair) {
        match ev {
            Pair::Open { url } => shell_open(&url),
            Pair::Token { api, token, discord_uid, name, party } => {
                creds::store(&api, &token);
                let known = self.cfg.parties.iter().position(|p| p.api == api);
                let mut new = config::Party { api: api.clone(), name: party, discord_uid, account_name: name };
                match known {
                    Some(i) => {
                        new.name = self.cfg.parties[i].name.take().or(new.name);
                        self.cfg.parties[i] = new;
                    }
                    None => self.cfg.parties.push(new),
                }
                // The first party is the main one.
                if !self.cfg.parties.iter().any(|p| p.api == self.cfg.api_base) {
                    self.cfg.api_base = api.clone();
                }
                self.tokens.insert(api, token);
                self.cfg.setup_done = true;
                self.cfg.solo = false;
                self.cfg.save();
                util::log("logged in");
                self.refresh();
                self.tray.notify(
                    util::t("tray.signed"),
                    util::t("tray.clipsWillUploadTheir"),
                );
                self.maybe_start_worker();
            }
            // An older try that nobody finished, while another one did work.
            Pair::Failed { api, .. } if self.tokens.contains_key(&api) => {}
            Pair::Failed { reason, .. } => {
                util::log(&format!("login failed: {reason}"));
                self.tray.notify(util::t("tray.signFailed"), &reason);
            }
        }
    }

    fn login(&self, api: String) {
        if !self.tokens.contains_key(&api) {
            pipeline::spawn_login(self.hwnd as usize, api);
        }
    }

    /// Leaves a party. Its clips here stay, what waited for it waits for another one.
    fn leave(&mut self, api: &str) {
        creds::delete(api);
        self.tokens.remove(api);
        self.cfg.parties.retain(|p| p.api != api);
        if self.cfg.api_base == api {
            self.cfg.api_base = self.cfg.parties.first().map(|p| p.api.clone()).unwrap_or_default();
        }
        self.cfg.save();
        let mut q = self.queue.lock().unwrap();
        if self.worker_busy && q.clips.iter().any(|c| c.api.as_deref() == Some(api) && matches!(c.state, State::Uploading | State::Converting)) {
            util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        q.clips.iter_mut().filter(|c| c.api.as_deref() == Some(api) && c.public_id.is_none()).for_each(|c| c.forget_party());
        q.save();
        drop(q);
        if self.cfg.parties.is_empty() {
            self.go_solo();
        }
    }

    /// No party (any more): clips stay here. The program goes on, only without sending anything.
    fn go_solo(&mut self) {
        self.cfg.solo = true;
        self.cfg.setup_done = true;
        self.cfg.save();
        // What waited for a game or the sign-in goes to the library, and what is just being sent as well.
        let mut q = self.queue.lock().unwrap();
        let sending = |c: &Clip| matches!(c.state, State::Uploading | State::Converting);
        if self.worker_busy && q.clips.iter().any(sending) {
            util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        for c in q.clips.iter_mut().filter(|c| sending(c) || matches!(c.state, State::WaitingGame | State::Ready)) {
            c.convert_pct = None;
            c.up_bps = 0;
            c.state = State::Manual;
            c.decision = Some(queue::Decision::Solo);
            c.upload_now = false;
        }
        q.save();
        drop(q);
        // No party, no party clip: its key stays free for games.
        self.apply_recording(config::Recording { party_key: None, ..self.cfg.recording.clone() });
    }

    /// Commands from the UI window. The UI only reads queue.json and config.json;
    /// every change goes through here so the daemon stays the single writer.
    fn on_ui_command(&mut self, v: &serde_json::Value) {
        let id = v["id"].as_str().unwrap_or("");
        let cmd = v["cmd"].as_str().unwrap_or("");
        util::log(&format!("ui command {cmd} {id}"));
        match cmd {
            "upload" => {
                self.hold = false;
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    if c.state == State::WaitingGame || (c.state == State::Ready && c.decision.is_none()) {
                        // Waiting for the game to end: the user wants it now. Auto-tags still run first.
                        c.upload_now = true;
                        c.state = State::Ready;
                    } else if matches!(c.state, State::Manual | State::Failed | State::Ready) {
                        c.send_now();
                    }
                }
                q.save();
            }
            "reorder" => {
                // Upload order from dragging in the window: the listed clips in this order.
                if let Some(ids) = v["ids"].as_array() {
                    let mut q = self.queue.lock().unwrap();
                    for (i, id) in ids.iter().filter_map(|i| i.as_str()).enumerate() {
                        if let Some(c) = q.get_mut(id) {
                            c.order = i as u64 + 1;
                        }
                    }
                    q.save();
                }
            }
            "cancel" => {
                // "Zrušit" on a clip being converted, uploaded or queued: it stays in the
                // library (kept parts of a started upload stay for later) and the worker moves on.
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    if matches!(c.state, State::Converting | State::Uploading | State::Ready) {
                        let running = matches!(c.state, State::Converting | State::Uploading);
                        c.state = State::Manual;
                        c.decision = Some(queue::Decision::Stopped);
                        c.upload_now = false;
                        // A later "Nahrát" puts it at the end, not at its old dragged place.
                        c.order = 0;
                        c.convert_pct = None;
                        c.up_bps = 0;
                        c.error = None;
                        if running && self.worker_busy {
                            util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                }
                q.save();
            }
            "local_tag" => {
                // A tag of somebody without a party: only in this app. New ones get their (negative) id from the window.
                if let Ok(tag) = serde_json::from_value::<config::LocalTag>(v["tag"].clone()) {
                    if tag.id < 0 && !tag.label.trim().is_empty() {
                        self.cfg.local_tags.retain(|t| t.id != tag.id);
                        self.cfg.local_tags.push(tag);
                        self.cfg.save();
                    }
                }
            }
            "tag_deleted" => {
                // A tag deleted in the window: clips waiting for upload must not send its ID (the server would reject the upload).
                if let Some(tag) = v["id"].as_i64() {
                    if tag < 0 {
                        self.cfg.local_tags.retain(|t| t.id != tag);
                        self.cfg.save();
                    }
                    let mut q = self.queue.lock().unwrap();
                    // Numbers above zero mean something else in each party.
                    for c in q.clips.iter_mut().filter(|c| tag < 0 || c.api.as_deref() == v["api"].as_str()) {
                        c.tag_ids.retain(|t| *t != tag);
                        if let Some(u) = c.user_tags.as_mut() {
                            u.retain(|t| *t != tag);
                        }
                    }
                    q.save();
                }
            }
            "remote_gone" => {
                // Deleted on Clipshare, here or on the web: the clip stays in the library while its file is here, without
                // the server copy, so it can be uploaded again.
                let ids: Vec<&str> = v["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str()).collect();
                let mut q = self.queue.lock().unwrap();
                q.clips.retain(|c| !(c.state == State::Done && !c.path.exists() && c.public_id.as_deref().is_some_and(|p| ids.contains(&p))));
                for c in q.clips.iter_mut().filter(|c| c.public_id.as_deref().is_some_and(|p| ids.contains(&p))) {
                    util::log(&format!("{} was deleted on the server", c.path.display()));
                    c.public_id = None;
                    c.upload = None;
                    c.done_unix = 0.0;
                    if c.state == State::Done {
                        c.state = State::Manual;
                        c.decision = Some(queue::Decision::Solo);
                    }
                }
                q.save();
            }
            "ignore" => {
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    if !matches!(c.state, State::Uploading | State::Converting) {
                        c.state = State::Ignored;
                        if c.hash.is_none() {
                            c.hash = util::quick_hash(&c.path);
                        }
                    }
                }
                q.save();
            }
            "unignore" => {
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    c.bring_back();
                }
                q.save();
            }
            "add_files" => {
                // "Nahrát klip" / drag and drop in the window: the same checks as
                // folder clips (finished file), then the manual queue, never auto-upload.
                // `then`: "upload" = the user pressed "Nahrát" on a file in the library, so it goes as soon as it is
                // checked; "keep" = saved in the player, with its title and tags, and it stays on this PC.
                let then = v["then"].as_str().unwrap_or("");
                if then == "upload" {
                    self.hold = false;
                }
                let paths: Vec<PathBuf> = v["paths"].as_array().map(|a| a.iter().filter_map(|p| p.as_str()).map(PathBuf::from).collect()).unwrap_or_default();
                let mut q = self.queue.lock().unwrap();
                for p in paths {
                    let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase());
                    if !p.is_file() || !matches!(ext.as_deref(), Some("mp4") | Some("webm")) {
                        continue;
                    }
                    if let Some(c) = q.clips.iter_mut().find(|c| c.path == p) {
                        // Already known (also ignored ones): bring it to the manual queue.
                        if c.state == State::Ignored {
                            c.state = if c.public_id.is_some() && c.upload.is_none() { State::Done } else { State::Manual };
                        }
                        if !then.is_empty() {
                            c.edit(v);
                        }
                        if then == "upload" && c.state == State::Manual {
                            c.send_now();
                        }
                        continue;
                    }
                    let mut clip = Clip::new(p.clone());
                    clip.manual = true;
                    clip.edit(v);
                    clip.upload_now = then == "upload";
                    clip.decision = (then == "keep").then_some(queue::Decision::Solo);
                    q.clips.push(clip);
                    let _ = self.finalizer.send(finalize::Job { path: p, done: false });
                }
                q.save();
            }
            "edit" => {
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    let thumb = c.thumb.clone();
                    c.edit(v);
                    // Already on the server: replace its thumbnail now.
                    if c.thumb != thumb {
                        let api = c.api.clone().unwrap_or_else(|| self.cfg.api_base.clone());
                        if let (Some(pid), Some(token)) = (c.public_id.clone(), self.tokens.get(&api).cloned()) {
                            pipeline::spawn_thumbnail(api, token, c.clone(), pid);
                        }
                    }
                }
                q.save();
            }
            "pause" => {
                // "until": unix seconds when auto-upload turns back on; missing = until the user turns it on.
                let until = v["until"].as_u64().filter(|u| *u as f64 > util::now_unix());
                self.pause(until.unwrap_or(config::PAUSED_FOREVER));
            }
            "resume" => self.on_command(CMD_RESUME),
            "login" => {
                // The window checked /health of a new address.
                let api = v["api"].as_str().unwrap_or(&self.cfg.api_base).trim().trim_end_matches('/').to_string();
                // Without encryption only to this PC, and not to `localhost.somewhere.com`.
                let here = ["http://127.0.0.1", "http://localhost"].iter().any(|l| api.strip_prefix(l).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])));
                if api.starts_with("https://") || here {
                    self.login(api);
                }
            }
            // The window got 401 from the backend.
            "expired" => self.signed_out(v["api"].as_str().unwrap_or(&self.cfg.api_base.clone()), false),
            "unpair" => match v["api"].as_str() {
                Some(api) => self.leave(api),
                None => self.on_command(CMD_UNPAIR),
            },
            "party_name" => {
                if let Some(p) = self.cfg.parties.iter_mut().find(|p| Some(p.api.as_str()) == v["api"].as_str()) {
                    p.name = v["name"].as_str().map(|n| n.trim().chars().take(40).collect::<String>()).filter(|n| !n.is_empty());
                    self.cfg.save();
                }
            }
            "set" => {
                // The main party, one of those the user is in.
                if let Some(p) = self.cfg.parties.iter().find(|p| Some(p.api.as_str()) == v["api_base"].as_str()) {
                    self.cfg.api_base = p.api.clone();
                }
                if let Some(b) = v["setup_done"].as_bool() {
                    self.cfg.setup_done = b;
                }
                if v["solo"].as_bool() == Some(true) {
                    self.go_solo();
                }
                if let Some(b) = v["default_public"].as_bool() {
                    self.cfg.default_public = b;
                }
                if let Some(b) = v["notify_summary"].as_bool() {
                    self.cfg.notify_summary = b;
                }
                if let Some(b) = v["convert"].as_bool() {
                    self.cfg.convert = b;
                }
                if let Some(e) = v.get("encoder") {
                    // "auto" or null = the best detected encoder
                    self.cfg.encoder = e.as_str().filter(|e| transcode::ENCODERS.contains(e)).map(String::from);
                }
                if let Some(list) = v["custom_games"].as_array() {
                    let mut games: Vec<String> = list.iter().filter_map(|g| g.as_str()).map(|g| g.trim().to_string()).filter(|g| g.to_lowercase().ends_with(".exe")).collect();
                    games.dedup();
                    self.cfg.custom_games = games;
                }
                if let Ok(hidden) = serde_json::from_value::<Vec<config::HiddenGame>>(v["hidden_games"].clone()) {
                    self.cfg.hidden_games = hidden.into_iter().filter(|h| !h.name.trim().is_empty() || !h.exe.trim().is_empty()).collect();
                    // Clips waiting for the end of something that is no game any more do not wait.
                    let waiting: Vec<(u32, String)> = {
                        let q = self.queue.lock().unwrap();
                        q.clips.iter().filter(|c| c.state == State::WaitingGame).filter_map(|c| Some((c.game_pid?, c.game_exe.clone()?))).collect()
                    };
                    for (pid, exe) in waiting {
                        if self.game_running(pid) && game::is_hidden(&self.cfg, &exe) {
                            self.on_game_ended(pid);
                        }
                    }
                }
                self.cfg.save();
            }
            "reprobe" => {
                // "Znovu zjistit" in the window: probe the encoders again in the background.
                let _ = std::thread::Builder::new().name("probe".into()).spawn(|| {
                    transcode::forget();
                    transcode::detected();
                });
            }
            "rec_pause" => {
                let until = if v["forever"].as_bool() == Some(true) { config::PAUSED_FOREVER } else { v["until"].as_u64().unwrap_or(0) };
                self.pause_recording(until);
            }
            "set_source" if v["kind"].as_str() == Some("Clipshare") => {
                // Its clips may go anywhere, another disk for example.
                let mut source = config::recorder_source();
                if let Some(f) = v["folder"].as_str().map(PathBuf::from).filter(|f| f.is_dir()) {
                    source.folder = f;
                }
                // The recorder would make it, but only after the watcher has not found it.
                let _ = std::fs::create_dir_all(&source.folder);
                self.cfg.change_source(source);
                self.cfg.save();
                self.start_watcher();
                self.restart_recorder();
            }
            "recording" => {
                // Settings of the own recorder from the window; the pause stays as it is.
                match self.cfg.recording.changed(v["recording"].clone()) {
                    Ok(r) => self.apply_recording(r),
                    Err(e) => util::log(&format!("recording settings refused: {e}")),
                }
            }
            "practice" => {
                let on = v["on"].as_bool() == Some(true);
                self.practice_until = on.then(|| std::time::Instant::now() + std::time::Duration::from_secs(300));
            }
            "delete" => {
                // Only the file here, and only to the Recycle Bin. A clip on Clipshare stays there (and in the list).
                let found = self.queue.lock().unwrap().clips.iter().find(|c| c.id == id).map(|c| (c.path.clone(), c.state));
                if let Some((path, state)) = found {
                    if !matches!(state, State::Uploading | State::Converting) {
                        if !path.exists() || util::to_recycle_bin(&path) {
                            let alone = !self.signed();
                            let mut q = self.queue.lock().unwrap();
                            q.clips.retain(|c| c.id != id || (c.public_id.is_some() && !alone));
                            q.save();
                            util::log(&format!("{} moved to the Recycle Bin", path.display()));
                        } else {
                            util::log(&format!("{} cannot be deleted", path.display()));
                        }
                    }
                }
            }
            "key_capture" => self.capture_key(v["on"].as_bool() == Some(true)),
            "set_source" => {
                if let Some(source) = picked_source(v) {
                    self.cfg.change_source(source);
                    self.cfg.save();
                    self.start_watcher();
                    self.sync_recorder();
                }
            }
            "library_add" => {
                // Older clips of another program: the library shows them, nothing else happens with them.
                if let Some(s) = picked_source(v) {
                    if !self.cfg.source.iter().chain(&self.cfg.library).any(|l| l.folder == s.folder) {
                        self.cfg.library.push(s);
                        self.cfg.save();
                    }
                }
            }
            "library_remove" => {
                self.cfg.library.retain(|l| Some(l.folder.to_string_lossy().as_ref()) != v["folder"].as_str());
                self.cfg.save();
            }
            "delete_file" => {
                // A clip that is only a file in the library. Only from folders the library shows, and only clips.
                let path = PathBuf::from(v["path"].as_str().unwrap_or(""));
                let ours = self.cfg.source.iter().chain(&self.cfg.library).any(|s| path.starts_with(&s.folder)) && !path.components().any(|c| c == std::path::Component::ParentDir);
                if ours && path.is_file() && detect::is_clip(&path) && !self.queue.lock().unwrap().has_path(&path) {
                    let gone = util::to_recycle_bin(&path);
                    util::log(&format!("{} {}", path.display(), if gone { "moved to the Recycle Bin" } else { "cannot be deleted" }));
                }
            }
            "language" => util::language_changed(), // the tray is drawn again below
            "reset" => {
                // "Resetovat aplikaci": like a fresh install. Signed out, settings forgotten, converted copies deleted.
                // Clip files are never touched, and what the user gave the clips (name, tags, best part) stays.
                // `tags` from the window: { party: its tags }. Those on clips become own ones.
                let tags: std::collections::HashMap<String, Vec<config::LocalTag>> = v["tags"].as_object().into_iter().flatten()
                    .map(|(api, l)| (api.clone(), l.as_array().into_iter().flatten().filter_map(|t| serde_json::from_value(t.clone()).ok()).collect()))
                    .collect();
                util::log("reset to first run");
                util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
                self.cfg.parties.iter().for_each(|p| creds::delete(&p.api));
                self.tokens.clear();
                self.watcher = None;
                unsafe {
                    KillTimer(self.hwnd, TIMER_PAUSE);
                    KillTimer(self.hwnd, TIMER_RETRY);
                    KillTimer(self.hwnd, TIMER_WATCH);
                }
                self.retry_secs = 60;
                let main = std::mem::take(&mut self.cfg.api_base);
                self.cfg = Config { local_tags: std::mem::take(&mut self.cfg.local_tags), ..Config::default() };
                unsafe { KillTimer(self.hwnd, TIMER_REC_PAUSE) };
                self.restart_recorder();
                {
                    let mut q = self.queue.lock().unwrap();
                    q.clips.retain(|c| c.state != State::Finalizing); // seconds old, nothing is written to it yet
                    for c in q.clips.iter_mut() {
                        let of = tags.get(c.api.as_ref().unwrap_or(&main));
                        c.after_reset(|id| of?.iter().find(|t| t.id == id).map(|t| self.cfg.own_copy(t)));
                    }
                    q.save();
                }
                self.cfg.save();
                transcode::cleanup(&[]);
            }
            _ => {}
        }
        self.refresh();
        self.maybe_start_worker();
        self.schedule_trim();
    }

    /// The server rejected the session key (expired after 3 days unused, or signed out elsewhere).
    /// `notify`: tray notification; not needed when the window found out (it shows the sign-in).
    fn signed_out(&mut self, api: &str, notify: bool) {
        if self.tokens.remove(api).is_none() {
            return;
        }
        util::log(&format!("sign-in to {api} is over"));
        creds::delete(api);
        self.refresh();
        if notify {
            self.tray.notify(
                util::t("tray.signAgain"),
                util::t("tray.signExpiredChooseSign"),
            );
        }
    }

    fn pause(&mut self, until: u64) {
        // Also stops the running conversion / upload, not just the next one.
        if self.worker_busy {
            util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.hold = true;
        {
            // Clips sent by hand wait for the resume too (they keep their place in the queue).
            let mut q = self.queue.lock().unwrap();
            for c in q.clips.iter_mut().filter(|c| c.decision == Some(queue::Decision::Upload)) {
                c.upload_now = false;
            }
            q.save();
        }
        self.cfg.paused_until = until;
        self.cfg.save();
        self.arm_pause_timer();
        self.refresh();
    }

    /// Timer that turns auto-upload back on. None for an open-ended pause.
    fn arm_pause_timer(&self) {
        unsafe { KillTimer(self.hwnd, TIMER_PAUSE) };
        if !self.cfg.is_paused() || self.cfg.paused_until == config::PAUSED_FOREVER {
            return;
        }
        let left = (self.cfg.paused_until as f64 - util::now_unix()).clamp(1.0, 7.0 * 86_400.0);
        unsafe { SetTimer(self.hwnd, TIMER_PAUSE, (left * 1000.0) as u32, None) };
    }

    fn on_command(&mut self, cmd: usize) {
        match cmd {
            CMD_LOGIN => self.login(self.cfg.api_base.clone()),
            CMD_PAUSE => self.pause(config::PAUSED_FOREVER),
            CMD_RESUME => {
                self.cfg.paused_until = 0;
                self.cfg.save();
                unsafe { KillTimer(self.hwnd, TIMER_PAUSE) };
                self.refresh();
                self.maybe_start_worker();
            }
            CMD_REC_PAUSE_20 => self.pause_recording(util::now_unix() as u64 + 20 * 60),
            CMD_REC_PAUSE_60 => self.pause_recording(util::now_unix() as u64 + 60 * 60),
            CMD_REC_PAUSE_ON => self.pause_recording(config::PAUSED_FOREVER),
            CMD_REC_RESUME => self.pause_recording(0),
            CMD_OPEN_FOLDER => {
                if let Some(s) = &self.cfg.source {
                    shell_open(&s.folder.to_string_lossy());
                }
            }
            CMD_UNPAIR => {
                for p in self.cfg.parties.clone() {
                    self.leave(&p.api);
                }
                self.refresh();
            }
            _ => {}
        }
        self.schedule_trim();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_in_system_language() {
        if util::en() {
            assert_eq!((klipy(1).as_str(), klipy(3).as_str()), ("1 clip", "3 clips"));
            return;
        }
        assert_eq!(klipy(1), "1 klip");
        assert_eq!(klipy(3), "3 klipy");
        assert_eq!(klipy(5), "5 klipů");
    }

    #[test]
    fn clips_go_to_the_folder_of_their_game() {
        let dir = std::env::temp_dir().join(format!("cs-dir-{}", util::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Clipshare 2026.12.16 - 21.25.34.349.mp4");
        std::fs::write(&file, "x").unwrap();
        let new = into_folder(file.clone(), "Valorant");
        let (there, time) = (new.is_file() && !file.exists(), names::clipshare(&new));
        let missing = into_folder(file.clone(), "Valorant");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(there && new.ends_with("Valorant/Valorant 2026.12.16 - 21.25.34.349.mp4"), "{}", new.display());
        assert!(time.is_some(), "the time in the name still works");
        assert_eq!(missing, file, "a failed move keeps the old path");
    }

    /// Uninstall "remove data": the tree goes, also when reached through a junction,
    /// and a junction inside it is removed without touching what it points to.
    #[test]
    fn messages_wait_while_the_app_is_in_use() {
        let text = br#"{"cmd":"upload"}"#;
        let cds = COPYDATASTRUCT { dwData: 2, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
        let copy = &cds as *const _ as LPARAM;
        let none = std::ptr::null_mut();
        unsafe { assert_eq!(postpone(none, WM_COPYDATA, 0, copy), None, "nobody uses it") };
        let kept = APP.with(|a| {
            let _in_use = a.borrow_mut();
            unsafe {
                assert_eq!(postpone(none, WM_COPYDATA, 0, copy), Some(1));
                assert_eq!(postpone(none, msg::WM_CLIP_GONE, 0, 7), Some(0));
                assert_eq!(postpone(none, WM_CLOSE, 0, 0), None);
            }
            LATER.with(|l| std::mem::take(&mut *l.borrow_mut()))
        });
        assert_eq!(kept.iter().map(|k| k.1).collect::<Vec<_>>(), [msg::WM_UI_COMMAND, msg::WM_CLIP_GONE]);
        let command: String = unsafe { msg::take(kept[0].3) };
        assert_eq!(command, r#"{"cmd":"upload"}"#);
    }

    #[test]
    fn remove_tree_through_junctions() {
        let base = std::env::temp_dir().join(format!("cs-rt-{}", util::random_hex(4)));
        let real = base.join("real");
        let keep = base.join("keep");
        std::fs::create_dir_all(real.join("data").join("logs")).unwrap();
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::write(real.join("data").join("queue.json"), "{}").unwrap();
        std::fs::write(real.join("data").join("logs").join("daemon.log"), "x").unwrap();
        std::fs::write(keep.join("clip.mp4"), "x").unwrap();
        let junction = |link: &std::path::Path, target: &std::path::Path| {
            let ok = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            assert!(ok, "mklink /J failed");
        };
        junction(&real.join("data").join("link"), &keep);
        let via = base.join("via");
        junction(&via, &real);

        remove_tree(&via.join("data"));
        assert!(!real.join("data").exists());
        assert!(keep.join("clip.mp4").exists());
        let _ = std::fs::remove_dir(&via);
        let _ = std::fs::remove_dir_all(&base);
    }
}
