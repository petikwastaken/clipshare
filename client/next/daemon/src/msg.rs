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
/// The watched clip folder went away; the daemon tries again every minute.
pub const WM_WATCH_LOST: u32 = WM_APP + 9;
/// A line from the own recorder: `(run, recorder::Event)`.
pub const WM_RECORDER: u32 = WM_APP + 10;
/// A clip file was deleted or moved out of the watched folder: `PathBuf`.
pub const WM_CLIP_GONE: u32 = WM_APP + 11;
/// A file or a folder with clips was renamed: `(old PathBuf, new PathBuf)`.
pub const WM_CLIP_MOVED: u32 = WM_APP + 12;
/// A command of the window (its JSON as `String`) that came while the daemon was busy.
pub const WM_UI_COMMAND: u32 = WM_APP + 13;

pub enum Final {
    Ready { path: PathBuf, duration: f64, size: u64, end_unix: f64 },
    Gone { path: PathBuf },
    /// Nobody writes to it any more, and still it is no video that can be read.
    Broken { path: PathBuf },
}

pub enum Worker {
    /// A clip started uploading (the tray recomputes its state from the queue).
    Progress,
    /// Upload batch finished: (game name, uploaded count).
    /// `stopped`: ended by a pause or "Zastavit", more uploads may follow.
    Finished { summary: Vec<(String, usize)>, stopped: bool },
    /// The batch ended too, but something has to be tried again.
    Retry { secs: u32, summary: Vec<(String, usize)> },
    /// The sign-in to this party is over; the batch goes on with the others.
    Unauthorized { api: String },
}

pub enum Pair {
    /// Open this login URL in the browser.
    Open { url: String },
    /// `party`: what the server calls itself, when it says so.
    Token { api: String, token: String, discord_uid: Option<String>, name: Option<String>, party: Option<String> },
    Failed { api: String, reason: String },
}

/// Post a message with a boxed payload. `hwnd` is the window handle as usize so it can cross threads.
pub fn post<T>(hwnd: usize, msg: u32, payload: T) {
    let ptr = Box::into_raw(Box::new(payload));
    // SAFETY: `ptr` is a leaked `Box`; whoever gets the message takes it back with `take`.
    let ok = unsafe { PostMessageW(hwnd as _, msg, 0, ptr as isize) };
    if ok == 0 {
        // Window is gone; take the payload back so it is dropped.
        // SAFETY: the message was not sent, so the pointer from `Box::into_raw` still belongs only to us.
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
    // SAFETY: no pointers are passed, and when the window is gone, the call only fails.
    unsafe {
        PostMessageW(hwnd as _, msg, wparam, 0);
    }
}
