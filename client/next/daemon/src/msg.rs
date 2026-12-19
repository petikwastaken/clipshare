//! Window messages that worker threads post to the main (tray) thread.
//! Payloads travel as a leaked Box in LPARAM and are reclaimed by the receiver.

use std::path::PathBuf;

use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_TRAY: u32 = WM_APP + 1;
pub const WM_CLIP_SEEN: u32 = WM_APP + 2;
pub const WM_CLIP_FINAL: u32 = WM_APP + 3;
pub const WM_GAME_ENDED: u32 = WM_APP + 4;
pub const WM_WORKER: u32 = WM_APP + 5;
pub const WM_PAIR: u32 = WM_APP + 6;
pub const WM_FOREGROUND: u32 = WM_APP + 7;
/// Posted by a second `clipshare.exe` (Start menu): open the window.
pub const WM_SHOW_UI: u32 = WM_APP + 8;
/// The watched clip folder went away; the daemon tries again every minute.
pub const WM_WATCH_LOST: u32 = WM_APP + 9;
/// A line from the own recorder: `(run, recorder::Event)`.
pub const WM_RECORDER: u32 = WM_APP + 10;

pub enum Final {
    Ready { path: PathBuf, duration: f64, size: u64, end_unix: f64 },
    Gone { path: PathBuf },
}

pub enum Worker {
    /// A clip started uploading (the tray recomputes its state from the queue).
    Progress,
    /// Upload batch finished: (game name, uploaded count).
    /// `stopped`: ended by a pause or "Zastavit", more uploads may follow.
    Finished { summary: Vec<(String, usize)>, stopped: bool },
    Retry { secs: u32 },
    Unauthorized,
}

pub enum Pair {
    /// Open this login URL in the browser.
    Open { url: String },
    Token { token: String, discord_uid: Option<String>, name: Option<String> },
    Failed { reason: String },
}

/// Post a message with a boxed payload. `hwnd` is the window handle as usize so it can cross threads.
pub fn post<T>(hwnd: usize, msg: u32, payload: T) {
    let ptr = Box::into_raw(Box::new(payload));
    let ok = unsafe { PostMessageW(hwnd as _, msg, 0, ptr as isize) };
    if ok == 0 {
        // Window is gone; take the payload back so it is dropped.
        drop(unsafe { Box::from_raw(ptr) });
    }
}

/// Reclaim a payload posted with [`post`].
///
/// # Safety
/// `lp` must come from `post::<T>` with the same `T`.
pub unsafe fn take<T>(lp: isize) -> T {
    *Box::from_raw(lp as *mut T)
}

pub fn post_plain(hwnd: usize, msg: u32, wparam: usize) {
    unsafe {
        PostMessageW(hwnd as _, msg, wparam, 0);
    }
}
