//! Watches the clip folder with ReadDirectoryChangesW. The thread blocks in the
//! kernel until something changes, so there is no polling.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use std::thread;

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED,
    FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::CancelIoEx;

use crate::detect::is_clip;
use crate::msg;
use crate::util::{self, w};

static FAILING: AtomicBool = AtomicBool::new(false);

pub struct Watcher {
    handle: Arc<AtomicIsize>,
}

impl Watcher {
    pub fn start(hwnd: usize, folder: PathBuf, ignore: Vec<PathBuf>, only: fn(&Path) -> bool) -> Option<Watcher> {
        let wide = w(&folder.to_string_lossy());
        // SAFETY: the path ends with zero and lives through the call; the other pointers may be null.
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            // Retried every minute while missing: log it once, not every try.
            if !FAILING.swap(true, Ordering::Relaxed) {
                util::log(&format!("cannot watch {}", folder.display()));
            }
            return None;
        }
        FAILING.store(false, Ordering::Relaxed);
        let handle = Arc::new(AtomicIsize::new(h as isize));
        let shared = handle.clone();
        let _ = thread::Builder::new()
            .name("watcher".into())
            .stack_size(128 * 1024)
            .spawn(move || run(hwnd, shared, folder, ignore, only));
        Some(Watcher { handle })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Wakes the blocked ReadDirectoryChangesW; the thread then closes the handle.
        // Taking the handle tells the thread it was stopped on purpose.
        let h = self.handle.swap(0, Ordering::SeqCst);
        if h != 0 {
            // SAFETY: no memory is passed. When the thread has closed the handle meanwhile, the call only fails.
            unsafe {
                CancelIoEx(h as _, std::ptr::null());
            }
        }
    }
}

fn run(hwnd: usize, handle: Arc<AtomicIsize>, folder: PathBuf, ignore: Vec<PathBuf>, only: fn(&Path) -> bool) {
    let h = handle.load(Ordering::SeqCst);
    // u32 buffer keeps the DWORD alignment that FILE_NOTIFY_INFORMATION needs.
    let mut buf = vec![0u32; 16 * 1024];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
    // `Drop` cancels only a wait that already runs, so it is also asked for before each one.
    while handle.load(Ordering::SeqCst) != 0 {
        let mut got: u32 = 0;
        // SAFETY: the handle is open until the end of this thread. `buf` has the size that is passed (its items have
        // four bytes), and `got` is a valid place for the result.
        let ok = unsafe {
            ReadDirectoryChangesW(
                h as _,
                buf.as_mut_ptr() as *mut _,
                (buf.len() * 4) as u32,
                1,
                filter,
                &mut got,
                std::ptr::null_mut(),
                None,
            )
        };
        if ok == 0 {
            break; // cancelled or folder removed
        }
        if got == 0 {
            continue; // buffer overflow; changes were dropped
        }
        let base = buf.as_ptr() as *const u8;
        let mut offset = 0usize;
        // The two halves of a rename come right after each other.
        let mut renamed: Option<PathBuf> = None;
        loop {
            // SAFETY: Windows filled `buf` with a chain of these records. `offset` comes from the chain, so it is
            // inside of `buf` and aligned to four bytes, as `buf` is.
            let info = unsafe { &*(base.add(offset) as *const FILE_NOTIFY_INFORMATION) };
            let name_len = info.FileNameLength as usize / 2;
            // SAFETY: the name lies right behind its record in `buf` and has `FileNameLength` bytes.
            let name = unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), name_len) };
            let action = info.Action;
            if action == FILE_ACTION_RENAMED_NEW_NAME {
                if let Some(old) = renamed.take() {
                    let new = folder.join(String::from_utf16_lossy(name));
                    if is_clip(&old) && !is_clip(&new) {
                        msg::post(hwnd, msg::WM_CLIP_GONE, old);
                    } else {
                        // Before "seen": then the daemon knows the clip under its new name.
                        msg::post(hwnd, msg::WM_CLIP_MOVED, (old, new));
                    }
                }
            }
            if action == FILE_ACTION_ADDED || action == FILE_ACTION_MODIFIED || action == FILE_ACTION_RENAMED_NEW_NAME {
                let path = folder.join(String::from_utf16_lossy(name));
                if is_clip(&path) && only(&path) && !ignore.iter().any(|i| path.starts_with(i)) {
                    if seen.len() > 1024 {
                        seen.clear();
                    }
                    if seen.insert(path.clone()) {
                        msg::post(hwnd, msg::WM_CLIP_SEEN, path);
                    }
                }
            }
            // Deleted or moved away in Explorer: the daemon forgets it, unless the file is back by then.
            if action == FILE_ACTION_REMOVED || action == FILE_ACTION_RENAMED_OLD_NAME {
                let path = folder.join(String::from_utf16_lossy(name));
                seen.remove(&path);
                if action == FILE_ACTION_RENAMED_OLD_NAME {
                    renamed = Some(path);
                } else if is_clip(&path) {
                    msg::post(hwnd, msg::WM_CLIP_GONE, path);
                }
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            offset += info.NextEntryOffset as usize;
        }
        // Without its other half (the buffer was full): as if it was deleted.
        if let Some(old) = renamed.filter(|p| is_clip(p)) {
            msg::post(hwnd, msg::WM_CLIP_GONE, old);
        }
    }
    // Handle still here: not stopped by Drop, the folder went away (deleted, drive unplugged).
    let lost = handle.swap(0, Ordering::SeqCst) != 0;
    // SAFETY: the handle is ours, open, and nobody uses it after this.
    unsafe {
        CloseHandle(h as _);
    }
    util::log(&format!("watcher stopped for {}", folder.display()));
    if lost {
        msg::post_plain(hwnd, msg::WM_WATCH_LOST, 0);
    }
}
