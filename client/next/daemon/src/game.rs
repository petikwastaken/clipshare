//! Is a game running when a clip appears, and when does it end.
//! Waiting for the end uses RegisterWaitForSingleObject: Windows wakes us when
//! the process exits, without polling and without network.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{CloseHandle, BOOLEAN, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, RegisterWaitForSingleObject, UnregisterWaitEx, INFINITE,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WT_EXECUTEONLYONCE,
};
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible};

use crate::config::Config;
use crate::msg;
use crate::games;
use crate::util::{self, from_w};

#[derive(Clone, Debug)]
pub struct GameProc {
    pub pid: u32,
    pub exe: String,
}

/// Processes that are never "the game": recorders, overlays, the shell, and
/// browsers and players (a clip saved while watching YouTube uploads right away).
const NOT_GAMES: &[&str] = &[
    "explorer.exe", "clipshare.exe", "clipshare-ui.exe", "clipshare-next.exe", "clipshare-next-ui.exe", "clipshare-capture.exe", "medal.exe", "nvidia overlay.exe",
    "nvidia app.exe", "radeonsoftware.exe", "amdrsserv.exe", "steelseriesgg.exe", "steelseriesggclient.exe", "discord.exe",
    "shellexperiencehost.exe", "searchhost.exe", "startmenuexperiencehost.exe", "applicationframehost.exe",
    "chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "vivaldi.exe",
    "vlc.exe", "mpc-hc64.exe", "spotify.exe", "obs64.exe", "steamwebhelper.exe", "steam.exe",
];

pub fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    // SAFETY: zeros are a valid PROCESSENTRY32W, and its size is filled in. The snapshot handle is checked and closed
    // once.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                out.push((e.th32ProcessID, from_w(&e.szExeFile).to_lowercase()));
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

fn foreground() -> Option<(HWND, u32)> {
    // SAFETY: the window is checked, and `pid` is a valid place for the result.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        (pid != 0).then_some((hwnd, pid))
    }
}

pub fn full_path(pid: u32) -> Option<String> {
    // SAFETY: the handle is checked and closed once. `len` is the size of `buf`, and after the call the number of
    // characters written.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]).to_lowercase())
    }
}

/// The game a new clip comes from. Nothing here looks at fullscreen:
/// 0. a running game the user added by hand (`custom`, full exe paths),
/// 1. a running process on Discord's game list (`games.rs`, the same list the
///    Discord app detects games with), the foreground one first,
/// 2. otherwise the app in the foreground when the clip file appears (the clip
///    hotkey is pressed in the game), unless it is a browser, player, launcher...
///    So a game Discord does not know still holds the uploads until it ends.
///
/// Which game it is does not matter here: the Discord bot reports that to the
/// backend. The client only needs the process to know when the game ends.
pub fn detect(cfg: &Config) -> Option<GameProc> {
    let procs = processes();
    let fg = foreground().map(|(_, pid)| pid);
    let (mut found, not_games) = known_games(&procs, cfg, true);
    if let Some(i) = found.iter().position(|g| Some(g.pid) == fg) {
        return Some(found.swap_remove(i));
    }
    if !found.is_empty() {
        return Some(found.swap_remove(0));
    }
    let pid = fg?;
    let exe = procs.into_iter().find(|(p, _)| *p == pid).map(|(_, e)| e)?;
    (!NOT_GAMES.contains(&exe.as_str()) && !not_games.contains(&exe)).then_some(GameProc { pid, exe })
}

/// The game at a clip of the own recorder: only games on a list (added by hand or Discord's), the foreground one
/// first. Never the foreground app: the recorder runs all the time, so Notepad in front is no game
/// (docs/recorder.md part 14).
pub fn detect_known(cfg: &Config) -> Option<GameProc> {
    let fg = foreground().map(|(_, pid)| pid);
    let mut found = known_games(&processes(), cfg, true).0;
    let i = found.iter().position(|g| Some(g.pid) == fg).unwrap_or(0);
    (!found.is_empty()).then(|| found.swap_remove(i))
}

/// Which program is the game whose sound gets its own track. `playing` = programs with a sound open; a game that has
/// one needs no window yet.
pub fn heard(cfg: &Config, playing: &[u32]) -> Option<u32> {
    let mut procs = processes();
    procs.retain(|(pid, _)| playing.contains(pid));
    let found = known_games(&procs, cfg, false).0.into_iter().next();
    found.or_else(|| detect_known(cfg)).map(|g| g.pid)
}

/// A game (added by hand or on Discord's list) that is still running, other than `except`.
/// When one game ends while another runs, its clips wait for that one too (no upload while playing).
pub fn other_running(cfg: &Config, except: u32) -> Option<GameProc> {
    known_games(&processes(), cfg, true).0.into_iter().find(|g| g.pid != except)
}

unsafe extern "system" fn add_visible(hwnd: HWND, pids: LPARAM) -> i32 {
    if IsWindowVisible(hwnd) != 0 {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        (*(pids as *mut Vec<u32>)).push(pid);
    }
    1
}

/// Running games, and the exe names the user said are not games. A program from Discord's list counts only with a
/// window (a minimized one too): Roblox can start with Windows and wait in the background all day.
fn known_games(procs: &[(u32, String)], cfg: &Config, window: bool) -> (Vec<GameProc>, Vec<String>) {
    let (list, not_games) = games::load(&cfg.hidden_games);
    let mut windows: Vec<u32> = Vec::new();
    // SAFETY: `EnumWindows` calls `add_visible` only before it returns, and that one casts the pointer back to the same
    // `Vec`.
    unsafe { EnumWindows(Some(add_visible), &mut windows as *mut _ as LPARAM) };
    let custom: Vec<String> = cfg.custom_games.iter().map(|p| p.to_lowercase().replace('\\', "/")).collect();
    let found = procs
        .iter()
        .filter(|(_, exe)| !not_games.contains(exe))
        .filter(|(pid, exe)| {
            // cheap name check first, the full path only for candidates
            (games::matches(&custom, exe, None) && games::matches(&custom, exe, full_path(*pid).as_deref()))
                || (!NOT_GAMES.contains(&exe.as_str())
                    && games::matches(&list, exe, None)
                    && (!window || windows.contains(pid))
                    && games::matches(&list, exe, full_path(*pid).as_deref()))
        })
        .map(|(pid, exe)| GameProc { pid: *pid, exe: exe.clone() })
        .collect();
    (found, not_games)
}

/// Is this program one of the removed games?
pub fn is_hidden(cfg: &Config, exe: &str) -> bool {
    games::load(&cfg.hidden_games).1.iter().any(|e| e == exe)
}

pub fn is_running(g: &GameProc) -> bool {
    processes().iter().any(|(p, e)| *p == g.pid && *e == g.exe)
}

struct Ctx {
    hwnd: usize,
    pid: u32,
}

/// A registered wait for one game process.
pub struct ExitWait {
    process: HANDLE,
    wait: HANDLE,
    ctx: *mut Ctx,
}

unsafe extern "system" fn on_exit(ctx: *mut c_void, _timed_out: BOOLEAN) {
    let c = &*(ctx as *const Ctx);
    msg::post_plain(c.hwnd, msg::WM_GAME_ENDED, c.pid as usize);
}

/// `None` when the process cannot be opened (for example anti-cheat protection);
/// the caller then falls back to foreground-window events.
pub fn wait_for_exit(hwnd: HWND, pid: u32) -> Option<ExitWait> {
    // SAFETY: `ctx` is a leaked `Box`, so it is valid for the callback until `ExitWait` is dropped (or freed here when
    // the wait fails). The process handle is checked and stays open as long as the wait.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            util::log(&format!("cannot open game process {pid}, using foreground fallback"));
            return None;
        }
        let ctx = Box::into_raw(Box::new(Ctx { hwnd: hwnd as usize, pid }));
        let mut wait: HANDLE = std::ptr::null_mut();
        let ok = RegisterWaitForSingleObject(
            &mut wait,
            process,
            Some(on_exit),
            ctx as *const c_void,
            INFINITE,
            WT_EXECUTEONLYONCE,
        );
        if ok == 0 {
            drop(Box::from_raw(ctx));
            CloseHandle(process);
            return None;
        }
        Some(ExitWait { process, wait, ctx })
    }
}

impl Drop for ExitWait {
    fn drop(&mut self) {
        // SAFETY: `UnregisterWaitEx` waits for a running callback, so nobody uses `ctx` any more. The box and the
        // handle are freed only here, once.
        unsafe {
            // Blocks until a running callback has finished, then it is safe to free ctx.
            UnregisterWaitEx(self.wait, INVALID_HANDLE_VALUE);
            CloseHandle(self.process);
            drop(Box::from_raw(self.ctx));
        }
    }
}

#[cfg(test)]
mod tests {
    /// Uses the downloaded Discord list: `cargo test -- --ignored detect_now`.
    #[test]
    #[ignore]
    fn detect_now() {
        crate::games::refresh_if_old();
        println!("{} games, detect now: {:?}", crate::games::load(&[]).0.len(), super::detect(&crate::config::Config::default()));
    }
}
