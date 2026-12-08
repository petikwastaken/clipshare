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
mod transcode;
mod tray;
mod util;
mod watcher;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::Shell::{ShellExecuteW, NIN_BALLOONUSERCLICK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, KillTimer, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    TrackPopupMenu, TranslateMessage, EVENT_SYSTEM_FOREGROUND, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    MSG, SW_SHOWNORMAL, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINEVENT_OUTOFCONTEXT,
    WM_CONTEXTMENU, WM_COPYDATA, WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};

use config::Config;
use msg::{Final, Pair, Worker};
use queue::{Clip, Queue, State};
use tray::{Tray, TrayState};
use util::w;

const CLASS: &str = "ClipshareDaemonWindow";
const TIMER_PAUSE: usize = 1;
const TIMER_RETRY: usize = 2;
const TIMER_TRIM: usize = 3;

const CMD_LOGIN: usize = 10;
const CMD_PAUSE: usize = 12;
const CMD_RESUME: usize = 13;
const CMD_OPEN_FOLDER: usize = 14;
const CMD_UNPAIR: usize = 15;
const CMD_QUIT: usize = 16;
const CMD_OPEN_UI: usize = 17;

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
    retry_secs: u32,
    status: String,
    taskbar_created: u32,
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
    unsafe {
        let mutex_name = w("Local\\ClipshareDaemon");
        CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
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
    if cfg.source.is_none() {
        cfg.source = detect::detect();
        if let Some(s) = &cfg.source {
            util::log(&format!("detected source {:?} at {}", s.kind, s.folder.display()));
        }
        cfg.save();
    } else if let Some(s) = cfg.source.as_mut().filter(|s| s.kind == config::SourceKind::Custom) {
        // Picked by hand earlier: recognize the program from the clip names now.
        let kind = detect::classify(&s.folder);
        if kind != config::SourceKind::Custom {
            s.kind = kind;
            cfg.save();
        }
    }
    games::spawn_refresh();
    let token = creds::load(&cfg.api_base);
    let mut q = Queue::load();
    q.prune();

    let finalizer = finalize::spawn(hwnd as usize);
    let watcher = cfg
        .source
        .as_ref()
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
        retry_secs: 60,
        status: String::new(),
        taskbar_created,
    };
    APP.with(|a| *a.borrow_mut() = Some(app));

    with_app(|a| {
        a.tray.add();
        a.restore_queue();
        a.refresh();
        if !a.cfg.setup_done {
            // First start: the window asks for the server and the Discord login.
            launch_ui(None);
        }
        a.arm_pause_timer();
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

fn trim_memory() {
    unsafe {
        K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Menu built without holding the app borrow: TrackPopupMenu runs its own message loop.
fn show_menu(hwnd: HWND) {
    let Some((status, paired, paused)) = with_app(|a| (a.status.clone(), a.token.is_some(), a.cfg.is_paused())) else {
        return;
    };
    unsafe {
        let menu = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            let t = w(text);
            AppendMenuW(menu, flags, id, t.as_ptr());
        };
        add(MF_STRING | MF_GRAYED, 0, &status);
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        add(MF_STRING, CMD_OPEN_UI, util::tr("Otevřít frontu", "Open queue"));
        if paired {
            if paused {
                add(MF_STRING, CMD_RESUME, util::tr("Zapnout autoupload", "Resume auto-upload"));
            } else {
                add(MF_STRING, CMD_PAUSE, util::tr("Pozastavit autoupload", "Pause auto-upload"));
            }
        } else {
            add(MF_STRING, CMD_LOGIN, util::tr("Přihlásit přes Discord…", "Sign in with Discord…"));
        }
        add(MF_STRING, CMD_OPEN_FOLDER, util::tr("Otevřít složku s klipy", "Open clip folder"));
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        if paired {
            add(MF_STRING, CMD_UNPAIR, util::tr("Odhlásit", "Sign out"));
        }
        add(MF_STRING, CMD_QUIT, util::tr("Ukončit", "Quit"));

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

/// Open the window (clipshare-ui.exe next to this exe). It is a separate
/// process that exits when closed, so it costs nothing while hidden.
fn launch_ui(view: Option<&str>) {
    let ui = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("clipshare-ui.exe")));
    match ui {
        Some(path) if path.exists() => {
            let args = view.map(|v| format!("--view={v}"));
            shell_open_args(&path.to_string_lossy(), args.as_deref());
        }
        _ => util::log("clipshare-ui.exe not found"),
    }
}

/// "3 klipy" / "3 clips" in the system language.
fn klipy(n: usize) -> String {
    if util::en() {
        return if n == 1 { "1 clip".into() } else { format!("{n} clips") };
    }
    match n {
        1 => "1 klip".into(),
        2..=4 => format!("{n} klipy"),
        _ => format!("{n} klipů"),
    }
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
        let (state, tip) = if self.token.is_none() {
            (TrayState::Gray, util::tr("Clipshare: nepřihlášeno", "Clipshare: signed out").to_string())
        } else if self.cfg.source.is_none() {
            (TrayState::Red, util::tr("Clipshare: nenašli jsme složku s klipy", "Clipshare: clip folder not found").to_string())
        } else if failed > 0 {
            (TrayState::Red, format!("Clipshare: {} {}", klipy(failed), util::tr("se nepodařilo nahrát", "failed to upload")))
        } else if self.cfg.is_paused() {
            (TrayState::Gray, util::tr("Clipshare: autoupload je pozastavený", "Clipshare: auto-upload is paused").to_string())
        } else if converting > 0 {
            (TrayState::Blue, format!("{} ({} {})", util::tr("Clipshare: optimalizuji klip", "Clipshare: optimizing a clip"), uploading + ready, util::tr("ve frontě", "queued")))
        } else if uploading > 0 || (self.worker_busy && ready > 0) {
            (TrayState::Blue, format!("{} ({} {})", util::tr("Clipshare: nahrávám", "Clipshare: uploading"), uploading + ready, util::tr("ve frontě", "queued")))
        } else if waiting > 0 {
            (TrayState::Yellow, util::tr("Clipshare: čekám na konec hry", "Clipshare: waiting for the game to end").to_string())
        } else {
            (TrayState::Yellow, util::tr("Clipshare: vše připraveno", "Clipshare: all set").to_string())
        };
        self.status = tip.trim_start_matches("Clipshare: ").to_string();
        if let Some(c) = self.status.get(..1) {
            self.status = c.to_uppercase() + &self.status[1..];
        }
        self.tray.set(state, &tip);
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
        {
            let mut q = self.queue.lock().unwrap();
            for c in q.clips.iter_mut() {
                if c.game_pid == Some(pid) && c.state == State::WaitingGame {
                    c.state = State::Ready;
                }
            }
            q.save();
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
        if self.worker_busy || self.cfg.is_paused() {
            return;
        }
        let Some(token) = self.token.clone() else { return };
        if self.queue.lock().unwrap().count(State::Ready) == 0 {
            return;
        }
        self.worker_busy = true;
        pipeline::spawn_uploads(self.hwnd as usize, self.queue.clone(), self.cfg.clone(), token);
        self.refresh();
    }

    fn on_worker(&mut self, ev: Worker) {
        match ev {
            Worker::Progress => self.refresh(),
            Worker::Finished { summary } => {
                self.worker_busy = false;
                self.retry_secs = 60;
                self.refresh();
                if self.cfg.notify_summary && !summary.is_empty() {
                    let total: usize = summary.iter().map(|(_, n)| n).sum();
                    // One game with a known name: "Nahrané 3 klipy ze hry Valorant".
                    let game = (summary.len() == 1 && !summary[0].0.is_empty()).then(|| summary[0].0.as_str());
                    let title = match (game, util::en()) {
                        (Some(g), false) => format!("Nahrané {} ze hry {g}", klipy(total)),
                        (Some(g), true) => format!("Uploaded {} from {g}", klipy(total)),
                        (None, false) => format!("Nahrané {}", klipy(total)),
                        (None, true) => format!("Uploaded {}", klipy(total)),
                    };
                    self.tray.notify(&title, util::tr("Klikni a doplň jim název a tagy.", "Click to add titles and tags."));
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
                    util::tr("Clipshare: přihlášeno", "Clipshare: signed in"),
                    util::tr("Klipy se budou nahrávat samy po skončení hry.", "Clips will upload on their own after each game."),
                );
                self.maybe_start_worker();
            }
            Pair::Failed { reason } => {
                util::log(&format!("login failed: {reason}"));
                self.tray.notify(util::tr("Přihlášení se nepovedlo", "Sign-in failed"), &reason);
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
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    if matches!(c.state, State::Manual | State::Failed | State::Ready) {
                        // Manual upload skips the automatic rules.
                        c.decision = Some(queue::Decision::Upload);
                        c.state = State::Ready;
                        c.attempts = 0;
                        c.error = None;
                        c.retry_unix = 0.0;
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
            "set_source" => {
                let kind = match v["kind"].as_str() {
                    Some("Nvidia") => config::SourceKind::Nvidia,
                    Some("Medal") => config::SourceKind::Medal,
                    Some("SteelSeries") => config::SourceKind::SteelSeries,
                    _ => config::SourceKind::Custom,
                };
                if let Some(folder) = v["folder"].as_str().filter(|f| std::path::Path::new(f).is_dir()) {
                    // A folder picked by hand still gets recognized by its clip names.
                    let kind = if kind == config::SourceKind::Custom { detect::classify(std::path::Path::new(folder)) } else { kind };
                    let source = config::Source { kind, folder: PathBuf::from(folder) };
                    self.watcher = None; // stops the old watcher thread
                    self.watcher =
                        watcher::Watcher::start(self.hwnd as usize, source.folder.clone(), detect::ignored_dirs(&source), detect::name_filter(&source));
                    self.cfg.source = Some(source);
                    self.cfg.save();
                }
            }
            "reset" => {
                // "Resetovat aplikaci": like a fresh install. Signed out, settings and queue
                // forgotten, converted copies deleted. Clip files themselves are never touched.
                util::log("reset to first run");
                creds::delete(&self.cfg.api_base);
                self.token = None;
                self.watcher = None;
                unsafe {
                    KillTimer(self.hwnd, TIMER_PAUSE);
                    KillTimer(self.hwnd, TIMER_RETRY);
                }
                self.retry_secs = 60;
                self.cfg = Config { api_base: self.cfg.api_base.clone(), ..Config::default() };
                self.cfg.save();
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
                util::tr("Clipshare: přihlas se znovu", "Clipshare: sign in again"),
                util::tr("Přihlášení vypršelo. Klikni v menu ikony na „Přihlásit přes Discord“.", "Your sign-in expired. Choose \"Sign in with Discord\" in the icon menu."),
            );
        }
    }

    fn pause(&mut self, until: u64) {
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
}
