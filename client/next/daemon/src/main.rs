//! Clipshare background client.
//!
//! One main thread runs a hidden window and the tray icon. It sleeps in
//! GetMessageW until something happens: a file event from the watcher, a game
//! process exit, a menu click. Network work runs on short-lived threads only
//! after the game ended (client/CLAUDE.md rules 1, 3 and 5).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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
mod transcode;
mod tray;
mod util;
mod watcher;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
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
    WM_CLOSE, WM_CONTEXTMENU, WM_COPYDATA, WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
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
const CMD_REC_PAUSE_30: usize = 18;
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
    Recording { key: String, moved: bool, codec: String },
    Paused { until: u64 },
    /// `code` from the recorder (`key_taken`, `no_encoder`...) or `missing` (no clipshare-capture.exe).
    Failed { code: String },
}

struct App {
    hwnd: HWND,
    tray: Tray,
    cfg: Config,
    token: Option<String>,
    queue: Arc<Mutex<Queue>>,
    finalizer: Sender<PathBuf>,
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
    rec_started: std::time::Instant,
    /// The own sound could not be loaded, the default one plays (shown in the window).
    rec_sound_failed: bool,
    /// The user is picking the clip key in the window (`TIMER_KEY`).
    key_capture: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` with the app. Re-entrant calls (a message pumped inside another
/// handler) are skipped instead of panicking.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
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
        _ => {}
    }
    unsafe {
        let mutex_name = w("Local\\ClipshareNextDaemon");
        CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Started again (Start menu, autostart twice): show the window of the running one.
            let hwnd = FindWindowW(w(CLASS).as_ptr(), std::ptr::null());
            if !hwnd.is_null() {
                PostMessageW(hwnd, msg::WM_SHOW_UI, 0, 0);
            }
            return;
        }
    }

    let hwnd = create_window();
    if hwnd.is_null() {
        util::log("cannot create window");
        return;
    }
    util::log("started");

    let mut cfg = Config::load();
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
    if game::other_running(&cfg.custom_games, 0).is_none() {
        games::spawn_refresh();
    }
    let token = creds::load(&cfg.api_base);
    let mut q = Queue::load();
    q.prune();

    let finalizer = finalize::spawn(hwnd as usize);
    let watcher = watched(&cfg)
        .and_then(|s| watcher::Watcher::start(hwnd as usize, s.folder.clone(), detect::ignored_dirs(s), detect::name_filter(s)));

    let tray = Tray::new(hwnd);
    let taskbar_created = unsafe { RegisterWindowMessageW(w("TaskbarCreated").as_ptr()) };

    let app = App {
        hwnd,
        tray,
        cfg,
        token,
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
        rec_started: std::time::Instant::now(),
        rec_sound_failed: false,
        key_capture: false,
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
                TIMER_REC => a.sync_recorder(),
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
            let cds = &*(lp as *const COPYDATASTRUCT);
            if !cds.lpData.is_null() {
                let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                let text = String::from_utf8_lossy(bytes).to_string();
                match cds.dwData {
                    // JSON command from the UI window (clipshare-ui.exe).
                    2 => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                            with_app(|a| a.on_ui_command(&v));
                        }
                    }
                    _ => {}
                }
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
    // Runs on the main thread; hand it to the window so the app borrow is clean.
    let hwnd = with_app(|a| a.hwnd as usize).unwrap_or(0);
    if hwnd != 0 {
        msg::post_plain(hwnd, msg::WM_FOREGROUND, 0);
    }
}

/// The clip folder to watch: none when the own recorder is the source (its clips come straight from it).
fn watched(cfg: &Config) -> Option<&config::Source> {
    cfg.source.as_ref().filter(|s| s.kind != config::SourceKind::Clipshare)
}

fn trim_memory() {
    unsafe {
        K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Menu built without holding the app borrow: TrackPopupMenu runs its own message loop.
fn show_menu(hwnd: HWND) {
    let Some((status, paired, paused, rec)) = with_app(|a| (a.status.clone(), a.token.is_some(), a.cfg.is_paused(), a.rec.clone())) else {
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
                for (id, key) in [(CMD_REC_PAUSE_30, "tray.pauseFor30"), (CMD_REC_PAUSE_60, "tray.pauseFor60"), (CMD_REC_PAUSE_ON, "tray.pauseUntilOn")] {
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
    unsafe {
        let hwnd = FindWindowW(w(CLASS).as_ptr(), std::ptr::null());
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
    /// Recompute the tray color and tooltip from the queue.
    fn refresh(&mut self) {
        let q = self.queue.lock().unwrap();
        let converting = q.count(State::Converting);
        let uploading = q.count(State::Uploading) + converting;
        let waiting = q.count(State::WaitingGame);
        let ready = q.count(State::Ready);
        let failed = q.count(State::Failed);
        drop(q);
        let (state, tip) = if matches!(self.rec, Rec::Failed { .. }) {
            (TrayState::Red, util::t("tray.recorderFailed").to_string())
        } else if self.token.is_none() {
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
        let recording = matches!(self.rec, Rec::Recording { .. } | Rec::Starting);
        self.tray.set(state, &tip, recording);
    }

    /// (Re)start watching the clip folder; when it is missing, try again in a minute.
    fn start_watcher(&mut self) {
        self.watcher = None; // stops the old watcher thread
        unsafe { KillTimer(self.hwnd, TIMER_WATCH) };
        let Some(s) = watched(&self.cfg) else { return };
        self.watcher = watcher::Watcher::start(self.hwnd as usize, s.folder.clone(), detect::ignored_dirs(s), detect::name_filter(s));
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
        for c in q.clips.iter_mut() {
            match c.state {
                State::Finalizing => {
                    let _ = self.finalizer.send(c.path.clone());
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
        unsafe { KillTimer(self.hwnd, TIMER_REC) };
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
        self.stop_recorder();
        self.sync_recorder();
    }

    /// Changed settings: what can change while recording does, so a look around the settings does not throw the
    /// buffer away. Only another length, smoothness or microphone starts the recorder again.
    fn apply_recording(&mut self, new: config::Recording) {
        let old = std::mem::replace(&mut self.cfg.recording, new);
        self.cfg.save();
        let live = recorder::live_changes(&old, &self.cfg.recording).filter(|_| matches!(self.rec, Rec::Recording { .. }));
        let (Some(lines), Some(r)) = (&live, &mut self.recorder) else {
            return self.restart_recorder();
        };
        for line in lines {
            util::log(&format!("recorder <- {line}"));
            r.send(line);
            if line.starts_with("sound ") {
                self.rec_sound_failed = false;
            }
            if line.starts_with("key") {
                self.key_capture = false;
            }
        }
        self.write_rec_status();
    }

    /// The window picks the clip key: the recorder gives its key up (otherwise the window would never see it pressed
    /// and a clip would be saved), then takes it back.
    fn capture_key(&mut self, on: bool) {
        unsafe { KillTimer(self.hwnd, TIMER_KEY) };
        if let (Some(r), true) = (&mut self.recorder, on || self.key_capture) {
            r.send(&if on { "release".to_string() } else { recorder::key_line(&self.cfg.recording) });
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
            recorder::Event::Ready { key, moved, codec } => {
                util::log(&format!("recording, key {key}, {codec}"));
                self.rec = Rec::Recording { key, moved, codec };
            }
            recorder::Event::Key { key, moved } => {
                util::log(&format!("clip key {key}"));
                if let Rec::Recording { key: k, moved: m, .. } = &mut self.rec {
                    (*k, *m) = (key, moved);
                }
            }
            recorder::Event::KeyFailed { code } => {
                util::log(&format!("clip key not changed: {code}"));
                if let Rec::Recording { key, .. } = &self.rec {
                    self.cfg.recording.key = Some(key.clone());
                    self.cfg.save();
                }
            }
            recorder::Event::Saved { path, end_ms, .. } => self.on_recorded_clip(path, end_ms),
            recorder::Event::Skipped { reason } => util::log(&format!("clip not saved: {reason}")),
            recorder::Event::SoundFailed => self.rec_sound_failed = true,
            recorder::Event::Error { code } => {
                util::log(&format!("recorder error: {code}"));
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

    /// A clip from the own recorder goes straight to the queue. Only a game on a list counts (no foreground guess).
    fn on_recorded_clip(&mut self, path: PathBuf, end_ms: i64) {
        if self.queue.lock().unwrap().has_path(&path) {
            return;
        }
        let mut clip = Clip::new(path.clone());
        clip.end_unix = end_ms as f64 / 1000.0;
        clip.cut = true;
        match game::detect_known(&self.cfg.custom_games) {
            Some(g) => {
                util::log(&format!("recorded clip {} during {} (pid {})", path.display(), g.exe, g.pid));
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
        let _ = self.finalizer.send(path);
        self.refresh();
    }

    /// `recorder.json` for the window: what the recorder does now (the window reads it, nothing else does).
    fn write_rec_status(&self) {
        let mut v = serde_json::to_value(&self.rec).unwrap_or_default();
        v["sound_failed"] = self.rec_sound_failed.into();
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
        if let Some(g) = game::detect(&self.cfg.custom_games) {
            util::log(&format!("clip {} during {} (pid {})", path.display(), g.exe, g.pid));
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
        let _ = self.finalizer.send(path);
        self.refresh();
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
            Final::Ready { path, duration, size, end_unix } => {
                let running: Vec<u32> = q.clips.iter().filter_map(|c| c.game_pid).filter(|p| self.game_running(*p)).collect();
                let hash = util::quick_hash(&path);
                let ignored = hash.as_deref().is_some_and(|h| q.ignored_hash(h));
                if let Some(c) = q.clips.iter_mut().find(|c| c.path == path) {
                    c.duration = duration;
                    c.size = size;
                    c.end_unix = end_unix;
                    // Recorder clip: the party gets the last N seconds, preselected in the editor too.
                    if c.cut && c.trim.is_none() {
                        c.trim = self.cfg.recording.send_len.map(|n| n as f64).filter(|n| duration > n + 0.5).map(|n| (duration - n, duration));
                    }
                    c.hash = hash;
                    c.state = if ignored {
                        State::Ignored
                    } else if c.manual {
                        c.decision = Some(queue::Decision::Picked);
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
            .or_else(|| game::other_running(&self.cfg.custom_games, pid));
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
        let Some(token) = self.token.clone() else { return };
        {
            // Paused: only clips the user sent by hand ("Nahrát", "Nahrát hned") go.
            let paused = self.cfg.is_paused();
            let q = self.queue.lock().unwrap();
            if (paused && self.hold) || !q.clips.iter().any(|c| c.state == State::Ready && (!paused || c.upload_now)) {
                return;
            }
        }
        self.worker_busy = true;
        pipeline::spawn_uploads(self.hwnd as usize, self.queue.clone(), self.cfg.clone(), token);
        self.refresh();
    }

    fn on_worker(&mut self, ev: Worker) {
        match ev {
            Worker::Progress => self.refresh(),
            Worker::Finished { summary, stopped } => {
                self.worker_busy = false;
                self.retry_secs = 60;
                self.refresh();
                // One summary per game: a run cut by a pause or "Zastavit" adds to the next one.
                for (g, n) in summary {
                    match self.pending_summary.iter_mut().find(|(pg, _)| *pg == g) {
                        Some(p) => p.1 += n,
                        None => self.pending_summary.push((g, n)),
                    }
                }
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
            Worker::Retry { secs } => {
                self.worker_busy = false;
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
            Worker::Unauthorized => {
                self.worker_busy = false;
                self.signed_out(true);
            }
        }
    }

    fn on_pair(&mut self, ev: Pair) {
        match ev {
            Pair::Open { url } => shell_open(&url),
            Pair::Token { token, discord_uid, name } => {
                creds::store(&self.cfg.api_base, &token);
                self.token = Some(token);
                self.cfg.discord_uid = discord_uid;
                self.cfg.account_name = name;
                self.cfg.setup_done = true;
                self.cfg.save();
                util::log("logged in");
                self.refresh();
                self.tray.notify(
                    util::t("tray.signed"),
                    util::t("tray.clipsWillUploadTheir"),
                );
                self.maybe_start_worker();
            }
            Pair::Failed { reason } => {
                util::log(&format!("login failed: {reason}"));
                self.tray.notify(util::t("tray.signFailed"), &reason);
            }
        }
    }

    fn login(&self) {
        if self.token.is_none() {
            pipeline::spawn_login(self.hwnd as usize, self.cfg.api_base.clone());
        }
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
                        // Manual upload skips the automatic rules, and goes even while auto-upload is paused.
                        c.decision = Some(queue::Decision::Upload);
                        c.upload_now = true;
                        c.state = State::Ready;
                        c.attempts = 0;
                        c.error = None;
                        c.retry_unix = 0.0;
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
                // "Zrušit" on a clip being converted, uploaded or queued: it goes to the manual
                // queue (kept parts of a started upload stay for later) and the worker moves on.
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    if matches!(c.state, State::Converting | State::Uploading | State::Ready) {
                        let running = matches!(c.state, State::Converting | State::Uploading);
                        c.state = State::Manual;
                        c.decision = Some(queue::Decision::Picked);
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
            "tag_deleted" => {
                // A tag deleted in the window: clips waiting for upload must not send its ID (the server would reject the upload).
                if let Some(tag) = v["id"].as_i64() {
                    let mut q = self.queue.lock().unwrap();
                    for c in q.clips.iter_mut() {
                        c.tag_ids.retain(|t| *t != tag);
                        if let Some(u) = c.user_tags.as_mut() {
                            u.retain(|t| *t != tag);
                        }
                    }
                    q.save();
                }
            }
            "remote_gone" => {
                // The window found these clips deleted on Clipshare: uploaded ones leave the queue,
                // others (removed, waiting) forget the server copy, so they can be uploaded again.
                let ids: Vec<&str> = v["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str()).collect();
                let mut q = self.queue.lock().unwrap();
                q.clips.retain(|c| !(c.state == State::Done && c.public_id.as_deref().is_some_and(|p| ids.contains(&p))));
                for c in q.clips.iter_mut().filter(|c| c.public_id.as_deref().is_some_and(|p| ids.contains(&p))) {
                    util::log(&format!("{} was deleted on the server", c.path.display()));
                    c.public_id = None;
                    c.upload = None;
                    c.done_unix = 0.0;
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
                    if c.state == State::Ignored {
                        // Back where it can be dealt with: uploaded ones to the uploaded list, the rest to the manual queue.
                        c.state = if c.public_id.is_some() && c.upload.is_none() { State::Done } else { State::Manual };
                    }
                }
                q.save();
            }
            "add_files" => {
                // "Nahrát klip" / drag and drop in the window: the same checks as
                // folder clips (finished file), then the manual queue, never auto-upload.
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
                        continue;
                    }
                    let mut clip = Clip::new(p.clone());
                    clip.manual = true;
                    q.clips.push(clip);
                    let _ = self.finalizer.send(p);
                }
                q.save();
            }
            "edit" => {
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    if let Some(t) = v.get("title") {
                        c.title = t.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                    }
                    if let Some(d) = v.get("description") {
                        c.description = d.as_str().map(|s| s.to_string()).filter(|s| !s.is_empty());
                    }
                    if let Some(tags) = v["tag_ids"].as_array() {
                        c.user_tags = Some(tags.iter().filter_map(|t| t.as_i64()).collect());
                    }
                    if let Some(p) = v["can_be_public"].as_bool() {
                        c.can_be_public = Some(p);
                    }
                    if let (Some(s), Some(e)) = (v["start"].as_f64(), v["end"].as_f64()) {
                        if e > s {
                            c.trim = Some((s, e));
                        }
                    }
                    // "Čas natočení": unix seconds, null = the file's own time.
                    if let Some(t) = v.get("clipped_at") {
                        c.clipped_override = t.as_f64().filter(|t| *t > 0.0);
                    }
                    // Thumbnail: {"frame": s}, {"gif": s}, {"image": path} or null (animated GIF, default place).
                    if let Some(t) = v.get("thumb") {
                        let new = if let Some(s) = t["frame"].as_f64() {
                            Some(queue::Thumb::Frame(s.max(0.0)))
                        } else if let Some(s) = t["gif"].as_f64() {
                            Some(queue::Thumb::Gif(s.max(0.0)))
                        } else {
                            t["image"].as_str().map(|p| queue::Thumb::Image(PathBuf::from(p)))
                        };
                        if new != c.thumb {
                            c.thumb = new;
                            // Already on the server: replace its thumbnail now.
                            if let (Some(pid), Some(token)) = (c.public_id.clone(), self.token.clone()) {
                                pipeline::spawn_thumbnail(self.cfg.api_base.clone(), token, c.clone(), pid);
                            }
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
            "login" => self.login(),
            // The window got 401 from the backend.
            "expired" => self.signed_out(false),
            "unpair" => self.on_command(CMD_UNPAIR),
            "set" => {
                // Server address from the first-start screen or settings (the UI checked /health).
                if let Some(api) = v["api_base"].as_str() {
                    let api = api.trim().trim_end_matches('/').to_string();
                    if (api.starts_with("https://") || api.starts_with("http://127.0.0.1") || api.starts_with("http://localhost"))
                        && api != self.cfg.api_base
                    {
                        self.cfg.api_base = api;
                        self.cfg.discord_uid = None;
                        self.cfg.account_name = None;
                        self.token = creds::load(&self.cfg.api_base);
                    }
                }
                if let Some(b) = v["setup_done"].as_bool() {
                    self.cfg.setup_done = b;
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
                self.cfg.source = Some(config::recorder_source());
                self.cfg.save();
                self.start_watcher();
                self.restart_recorder();
            }
            "recording" => {
                // Settings of the own recorder from the window; the pause stays as it is.
                if let Ok(mut r) = serde_json::from_value::<config::Recording>(v["recording"].clone()) {
                    r.paused_until = self.cfg.recording.paused_until;
                    r.len = r.len.clamp(5, 900);
                    r.send_len = r.send_len.filter(|n| *n < r.len);
                    self.apply_recording(r);
                }
            }
            "key_capture" => self.capture_key(v["on"].as_bool() == Some(true)),
            "set_source" => {
                let kind = match v["kind"].as_str() {
                    Some("Nvidia") => config::SourceKind::Nvidia,
                    Some("Medal") => config::SourceKind::Medal,
                    Some("SteelSeries") => config::SourceKind::SteelSeries,
                    Some("Amd") => config::SourceKind::Amd,
                    _ => config::SourceKind::Custom,
                };
                if let Some(folder) = v["folder"].as_str().filter(|f| std::path::Path::new(f).is_dir()) {
                    // A folder picked by hand still gets recognized by its clip names.
                    let kind = if kind == config::SourceKind::Custom { detect::classify(std::path::Path::new(folder)) } else { kind };
                    let source = config::Source { kind, folder: PathBuf::from(folder) };
                    self.cfg.source = Some(source);
                    self.cfg.save();
                    self.start_watcher();
                    self.sync_recorder();
                }
            }
            "reset" => {
                // "Resetovat aplikaci": like a fresh install. Signed out, settings and queue
                // forgotten, converted copies deleted. Clip files themselves are never touched.
                util::log("reset to first run");
                util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
                creds::delete(&self.cfg.api_base);
                self.token = None;
                self.watcher = None;
                unsafe {
                    KillTimer(self.hwnd, TIMER_PAUSE);
                    KillTimer(self.hwnd, TIMER_RETRY);
                    KillTimer(self.hwnd, TIMER_WATCH);
                }
                self.retry_secs = 60;
                self.cfg = Config { api_base: self.cfg.api_base.clone(), ..Config::default() };
                self.cfg.save();
                unsafe { KillTimer(self.hwnd, TIMER_REC_PAUSE) };
                self.restart_recorder();
                {
                    let mut q = self.queue.lock().unwrap();
                    q.clips.clear();
                    q.save();
                }
                transcode::cleanup(&[]);
            }
            _ => {}
        }
        self.refresh();
        self.maybe_start_worker();
        self.schedule_trim();
    }

    /// The server rejected the session key (expired after 24 h unused, or signed out elsewhere).
    /// `notify`: tray notification; not needed when the window found out (it shows the sign-in).
    fn signed_out(&mut self, notify: bool) {
        if self.token.is_none() {
            return;
        }
        util::log("token rejected, logging out");
        creds::delete(&self.cfg.api_base);
        self.token = None;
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
            CMD_LOGIN => self.login(),
            CMD_PAUSE => self.pause(config::PAUSED_FOREVER),
            CMD_RESUME => {
                self.cfg.paused_until = 0;
                self.cfg.save();
                unsafe { KillTimer(self.hwnd, TIMER_PAUSE) };
                self.refresh();
                self.maybe_start_worker();
            }
            CMD_REC_PAUSE_30 => self.pause_recording(util::now_unix() as u64 + 30 * 60),
            CMD_REC_PAUSE_60 => self.pause_recording(util::now_unix() as u64 + 60 * 60),
            CMD_REC_PAUSE_ON => self.pause_recording(config::PAUSED_FOREVER),
            CMD_REC_RESUME => self.pause_recording(0),
            CMD_OPEN_FOLDER => {
                if let Some(s) = &self.cfg.source {
                    shell_open(&s.folder.to_string_lossy());
                }
            }
            CMD_UNPAIR => {
                creds::delete(&self.cfg.api_base);
                self.token = None;
                self.cfg.discord_uid = None;
                self.cfg.account_name = None;
                self.cfg.save();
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
