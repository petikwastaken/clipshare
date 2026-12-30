//! Decides when a clip file is finished: not locked by the recorder, size no
//! longer changing, and the MP4 `moov` atom present. The thread sleeps on a
//! channel when nothing is pending, so it costs no CPU while idle.

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::msg::{self, Final};
use crate::{mp4, util};

const ERROR_SHARING_VIOLATION: i32 = 32;
const CHECK_EVERY: Duration = Duration::from_secs(2);
const GIVE_UP_AFTER: Duration = Duration::from_secs(2 * 60 * 60);
/// Free and not written to for this long: nobody is going to finish it any more.
const LEFT_ALONE: Duration = Duration::from_secs(10 * 60);

/// A file to check. `done`: the own recorder said it is complete, so it does not wait at all.
pub struct Job {
    pub path: PathBuf,
    pub done: bool,
}

struct Pending {
    path: PathBuf,
    last_len: u64,
    stable_checks: u32,
    since: Instant,
}

pub fn spawn(hwnd: usize) -> Sender<Job> {
    let (tx, rx) = channel::<Job>();
    let _ = thread::Builder::new()
        .name("finalize".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            let mut pending: Vec<Pending> = Vec::new();
            loop {
                let next = if pending.is_empty() {
                    match rx.recv() {
                        Ok(p) => Some(p),
                        Err(_) => return,
                    }
                } else {
                    match rx.recv_timeout(CHECK_EVERY) {
                        Ok(p) => Some(p),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                };
                if let Some(Job { path, done }) = next {
                    if !pending.iter().any(|p| p.path == path) {
                        let mut p = Pending { path, last_len: 0, stable_checks: 0, since: Instant::now() };
                        // An old file from the library is finished for sure: no waiting.
                        if let Some(len) = settled(&p.path, done) {
                            p.last_len = len;
                            if check(hwnd, &mut p) {
                                continue;
                            }
                        }
                        pending.push(p);
                    }
                    // Give the recorder a moment before the first check.
                    continue;
                }
                pending.retain_mut(|p| !check(hwnd, p));
            }
        });
    tx
}

/// Size of a file nobody wrote to for a minute, or of a `done` one.
fn settled(path: &Path, done: bool) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    let old = || Some(meta.modified().ok()?.elapsed().ok()? > Duration::from_secs(60));
    (done || old()?).then_some(meta.len())
}

/// Returns true when the entry is resolved (finished, gone or given up).
fn check(hwnd: usize, p: &mut Pending) -> bool {
    let meta = match std::fs::metadata(&p.path) {
        Ok(m) => m,
        Err(_) => {
            msg::post(hwnd, msg::WM_CLIP_FINAL, Final::Gone { path: p.path.clone() });
            return true;
        }
    };
    let len = meta.len();
    if len > 0 && len == p.last_len {
        p.stable_checks += 1;
    } else {
        p.stable_checks = 0;
        p.last_len = len;
    }
    if p.stable_checks >= 1 && !is_locked(&p.path) {
        // MP4: the `moov` atom says it is complete. WebM (added by hand) has none: ffmpeg reads its length.
        let is_mp4 = p.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
        let read = if is_mp4 {
            mp4::duration_if_complete(&p.path)
        } else {
            Ok(crate::transcode::probe(&p.path).and_then(|i| i.duration))
        };
        match read {
            Ok(Some(duration)) if duration > 0.0 => {
                // The time in the name (saved = end of the clip) survives copying; the modified time is the fallback.
                let modified = meta.modified().ok().map(util::system_time_unix);
                let end_unix = crate::names::clip_time(&p.path, modified).or(modified).unwrap_or_else(util::now_unix);
                msg::post(
                    hwnd,
                    msg::WM_CLIP_FINAL,
                    Final::Ready { path: p.path.clone(), duration, size: len, end_unix },
                );
                return true;
            }
            Ok(_) => {}
            Err(e) => util::log(&format!("mp4 read failed {}: {e}", p.path.display())),
        }
        if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|e| e > LEFT_ALONE) {
            util::log(&format!("{} is not a complete video", p.path.display()));
            msg::post(hwnd, msg::WM_CLIP_FINAL, Final::Broken { path: p.path.clone() });
            return true;
        }
    }
    if p.since.elapsed() > GIVE_UP_AFTER {
        util::log(&format!("gave up waiting for {}", p.path.display()));
        msg::post(hwnd, msg::WM_CLIP_FINAL, Final::Gone { path: p.path.clone() });
        return true;
    }
    false
}

/// The recorder still holds the file if we cannot open it exclusively
/// (ERROR_SHARING_VIOLATION). Any other open error also means "not ready yet".
fn is_locked(path: &Path) -> bool {
    match OpenOptions::new().read(true).share_mode(0).open(path) {
        Ok(_) => false,
        Err(e) => {
            if e.raw_os_error() != Some(ERROR_SHARING_VIOLATION) {
                util::log(&format!("open {} failed: {e}", path.display()));
            }
            true
        }
    }
}
