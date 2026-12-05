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
    }
    games::spawn_refresh();
    let token = creds::load(&cfg.api_base);
    let mut q = Queue::load();
    q.prune();

    let finalizer = finalize::spawn(hwnd as usize);
    let watcher = cfg
        .source
        .as_ref()
        .and_then(|s| watcher::Watcher::start(hwnd as usize, s.folder.clone(), detect::ignored_dirs(s)));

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
        if a.cfg.is_paused() {
            let left = (a.cfg.paused_until as f64 - util::now_unix()).max(1.0);
            unsafe { SetTimer(a.hwnd, TIMER_PAUSE, (left * 1000.0) as u32, None) };
        }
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
                    a.cfg.paused_until = 0;
                    a.cfg.save();
                    a.refresh();
                    a.maybe_start_worker();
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
        add(MF_STRING, CMD_OPEN_UI, "Otevřít frontu");
        if paired {
            if paused {
                add(MF_STRING, CMD_RESUME, "Obnovit autoupload");
            } else {
                add(MF_STRING, CMD_PAUSE, "Pozastavit autoupload na 1 hodinu");
            }
        } else {
            add(MF_STRING, CMD_LOGIN, "Přihlásit přes Discord…");
        }
        add(MF_STRING, CMD_OPEN_FOLDER, "Otevřít složku s klipy");
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        if paired {
            add(MF_STRING, CMD_UNPAIR, "Odhlásit");
        }
        add(MF_STRING, CMD_QUIT, "Ukončit");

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

/// Czech plural for "klip".
fn klipy(n: usize) -> String {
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
        let uploading = q.count(State::Uploading);
        let waiting = q.count(State::WaitingGame) + q.count(State::Finalizing);
        let ready = q.count(State::Ready);
        let failed = q.count(State::Failed);
        drop(q);
        let (state, tip) = if self.token.is_none() {
            (TrayState::Gray, "Clipshare: nepřihlášeno".to_string())
        } else if self.cfg.source.is_none() {
            (TrayState::Red, "Clipshare: nenašli jsme složku s klipy".to_string())
        } else if failed > 0 {
            (TrayState::Red, format!("Clipshare: {} se nepodařilo nahrát", klipy(failed)))
        } else if self.cfg.is_paused() {
            (TrayState::Gray, "Clipshare: autoupload je pozastavený".to_string())
        } else if uploading > 0 || (self.worker_busy && ready > 0) {
            (TrayState::Blue, format!("Clipshare: nahrávám ({} ve frontě)", uploading + ready))
        } else if waiting > 0 {
            (TrayState::Yellow, "Clipshare: čekám na konec hry".to_string())
        } else {
            (TrayState::Yellow, "Clipshare: vše připraveno".to_string())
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
                State::Uploading => c.state = State::Ready,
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
                if let Some(c) = q.clips.iter_mut().find(|c| c.path == path) {
                    c.duration = duration;
                    c.size = size;
                    c.end_unix = end_unix;
                    c.state = match c.game_pid {
                        Some(pid) if running.contains(&pid) => State::WaitingGame,
                        _ => State::Ready,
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
                    let title = if summary.len() == 1 {
                        format!("Nahrané {} ze hry {}", klipy(total), summary[0].0)
                    } else {
                        format!("Nahrané {}", klipy(total))
                    };
                    self.tray.notify(&title, "Klikni a doplň jim název a tagy.");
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
                self.refresh();
                self.schedule_trim();
            }
            Worker::Unauthorized => {
                self.worker_busy = false;
                util::log("token rejected, logging out");
                creds::delete(&self.cfg.api_base);
                self.token = None;
                self.refresh();
                self.tray.notify("Clipshare: přihlas se znovu", "Přihlášení vypršelo. Klikni v menu ikony na „Přihlásit přes Discord“.");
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
                self.tray.notify("Clipshare: přihlášeno", "Klipy se budou nahrávat samy po skončení hry.");
                self.maybe_start_worker();
            }
            Pair::Failed { reason } => {
                util::log(&format!("login failed: {reason}"));
                self.tray.notify("Přihlášení se nepovedlo", &reason);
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
                    }
                }
                q.save();
            }
            "ignore" => {
                let mut q = self.queue.lock().unwrap();
                q.clips.retain(|c| !(c.id == id && c.state != State::Uploading));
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
                }
                q.save();
            }
            "pause" => self.on_command(CMD_PAUSE),
            "resume" => self.on_command(CMD_RESUME),
            "login" => self.login(),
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
                    let source = config::Source { kind, folder: PathBuf::from(folder) };
                    self.watcher = None; // stops the old watcher thread
                    self.watcher =
                        watcher::Watcher::start(self.hwnd as usize, source.folder.clone(), detect::ignored_dirs(&source));
                    self.cfg.source = Some(source);
                    self.cfg.save();
                }
            }
            _ => {}
        }
        self.refresh();
        self.maybe_start_worker();
        self.schedule_trim();
    }

    fn on_command(&mut self, cmd: usize) {
        match cmd {
            CMD_LOGIN => self.login(),
            CMD_PAUSE => {
                self.cfg.paused_until = util::now_unix() as u64 + 3600;
                self.cfg.save();
                unsafe { SetTimer(self.hwnd, TIMER_PAUSE, 3_600_000, None) };
                self.refresh();
            }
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
    fn czech_plural() {
        assert_eq!(klipy(1), "1 klip");
        assert_eq!(klipy(3), "3 klipy");
        assert_eq!(klipy(5), "5 klipů");
    }
}
