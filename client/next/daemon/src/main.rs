//! Clipshare background client.
//!
//! One main thread runs a hidden window and the tray icon. It sleeps in
//! GetMessageW until something happens: a file event from the watcher, a game
//! process exit, a menu click. Network work runs on short-lived threads only
//! after the game ended (client rules 1, 3 and 5).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adopt;
mod api;
mod commands;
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
mod recording;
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
    // SAFETY: the texts end with zero, and `size` is the size of `now` in bytes. Everything lives through the calls.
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
            // SAFETY: the message is sent on exactly as `postpone` kept it. A payload in `lp` moves with it, so it is
            // still taken only once.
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
    // SAFETY: the name ends with zero and lives through the call. The mutex is never closed on purpose: Windows frees
    // it with the process.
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
    // SAFETY: the text ends with zero and lives until the end of the statement.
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

    // SAFETY: zeros are a valid MSG, and `m` is a valid place for each message.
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
    // SAFETY: zeros are a valid WNDCLASSW. The texts end with zero and live through the calls, and `wndproc` is a
    // function, so it never goes away.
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

fn trim_memory() {
    // SAFETY: the pseudo handle of the current process is always valid.
    unsafe {
        K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Menu built without holding the app borrow: TrackPopupMenu runs its own message loop.
fn show_menu(hwnd: HWND) {
    let Some((status, paired, member, paused, rec)) = with_app(|a| (a.status.clone(), a.signed(), !a.cfg.parties.is_empty(), a.cfg.is_paused(), a.rec.clone())) else {
        return;
    };
    // SAFETY: the texts end with zero and live through the calls, which copy them. The menu is destroyed once (with its
    // submenu), after it was closed.
    unsafe {
        let menu = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            let t = w(text);
            AppendMenuW(menu, flags, id, t.as_ptr());
        };
        add(MF_STRING | MF_GRAYED, 0, &status);
        // The own recorder: it is always clear that the screen is being recorded, and how to stop it.
        match &rec {
            // The first line says a failure already.
            Rec::Off | Rec::Failed { .. } => {}
            Rec::Paused { .. } => {
                add(MF_STRING | MF_GRAYED, 0, util::t("tray.recordingPaused"));
                add(MF_STRING, CMD_REC_RESUME, util::t("tray.resumeRecording"));
            }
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
    // SAFETY: the texts end with zero and live through the call; the others may be null.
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
    // SAFETY: the class name lives until the end of the statement. The window and the process handle are checked, and
    // the handle is closed once.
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

/// Open the window (clipshare-next-ui.exe next to this exe). It is a separate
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
        let mut letters = tip.trim_start_matches("Clipshare: ").chars();
        self.status = letters.next().map_or(String::new(), |first| first.to_uppercase().collect::<String>() + letters.as_str());
        self.tray.set(state, &tip, recording);
    }

    /// (Re)start watching the clip folder; when it is missing, try again in a minute.
    fn start_watcher(&mut self) {
        self.watcher = None; // stops the old watcher thread
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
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
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
        unsafe { SetTimer(self.hwnd, TIMER_WATCH, WATCH_RETRY_MS, None) };
    }

    fn schedule_trim(&self) {
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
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
                    // SAFETY: `on_foreground_event` has the signature Windows wants and is a function, so it never goes
                    // away.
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
            // SAFETY: the hook is checked, was made on this thread and is removed once.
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
                open && c.api.as_ref().is_none_or(|a| self.tokens.contains_key(a))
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
                // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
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
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
        unsafe { KillTimer(self.hwnd, TIMER_PAUSE) };
        if !self.cfg.is_paused() || self.cfg.paused_until == config::PAUSED_FOREVER {
            return;
        }
        let left = (self.cfg.paused_until as f64 - util::now_unix()).clamp(1.0, 7.0 * 86_400.0);
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
        unsafe { SetTimer(self.hwnd, TIMER_PAUSE, (left * 1000.0) as u32, None) };
    }

    fn on_command(&mut self, cmd: usize) {
        match cmd {
            CMD_LOGIN => self.login(self.cfg.api_base.clone()),
            CMD_PAUSE => self.pause(config::PAUSED_FOREVER),
            CMD_RESUME => {
                self.cfg.paused_until = 0;
                self.cfg.save();
                // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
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
    fn messages_wait_while_the_app_is_in_use() {
        let text = br#"{"cmd":"upload"}"#;
        let cds = COPYDATASTRUCT { dwData: 2, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
        let copy = &cds as *const _ as LPARAM;
        let none = std::ptr::null_mut();
        // SAFETY: `copy` points to `cds`, whose data lives until the end of the test.
        unsafe { assert_eq!(postpone(none, WM_COPYDATA, 0, copy), None, "nobody uses it") };
        let kept = APP.with(|a| {
            let _in_use = a.borrow_mut();
            // SAFETY: as above; the other messages have no pointer that would be read.
            unsafe {
                assert_eq!(postpone(none, WM_COPYDATA, 0, copy), Some(1));
                assert_eq!(postpone(none, msg::WM_CLIP_GONE, 0, 7), Some(0));
                assert_eq!(postpone(none, WM_CLOSE, 0, 0), None);
            }
            LATER.with(|l| std::mem::take(&mut *l.borrow_mut()))
        });
        assert_eq!(kept.iter().map(|k| k.1).collect::<Vec<_>>(), [msg::WM_UI_COMMAND, msg::WM_CLIP_GONE]);
        // SAFETY: `postpone` posted a `String` with this message, and it is taken once.
        let command: String = unsafe { msg::take(kept[0].3) };
        assert_eq!(command, r#"{"cmd":"upload"}"#);
    }

    /// Uninstall "remove data": the tree goes, also when reached through a junction,
    /// and a junction inside it is removed without touching what it points to.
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
