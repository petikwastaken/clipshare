//! Keeps the window from staying empty. WebView2 runs in its own processes: when Windows has just started they can take
//! long or never show the page, and later they can crash. The page is then loaded again, and when that does not help,
//! the whole window starts again (what people did by hand). What happened is in `logs\window.log`.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;
use tauri::Manager;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED, COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
};
use webview2_com::ProcessFailedEventHandler;

/// This window was started instead of one that stayed empty. It does not do the same again.
const AGAIN: &str = "--again";
/// How long the page may take before it is loaded again, and then before the window starts again.
const WAIT: [u64; 2] = [20, 40];
const MAX_RELOADS: u32 = 3;

static LOADED: AtomicBool = AtomicBool::new(false);
static RELOADS: AtomicU32 = AtomicU32::new(0);

/// The page runs: it has asked for its texts.
pub fn loaded() {
    if !LOADED.swap(true, Relaxed) && RELOADS.load(Relaxed) > 0 {
        log("the page is back");
    }
}

pub fn is_again() -> bool {
    std::env::args().any(|a| a == AGAIN)
}

pub fn log(text: &str) {
    let dir = crate::data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("window.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 200_000) {
        let _ = std::fs::rename(&path, dir.join("window.old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(format!("{} {} {text}\n", now(), env!("CARGO_PKG_VERSION")).as_bytes());
    }
}

/// UTC as in `daemon.log`.
fn now() -> String {
    // SAFETY: zeros are a valid SYSTEMTIME, and `t` is a valid place for the result.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetSystemTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

pub fn watch(app: &tauri::App) {
    let Some(window) = app.get_webview_window("main") else { return };
    let handle = app.handle().clone();
    // SAFETY: Tauri runs this on the thread of the window, the only one that may use WebView2. The handlers are kept
    // alive by their own reference counts.
    let _ = window.with_webview(move |view| unsafe {
        let Ok(core) = view.controller().CoreWebView2() else { return };
        let mut token = 0;
        let failed = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            if let Some(a) = args {
                a.ProcessFailedKind(&mut kind)?;
            }
            log(&format!("WebView2 process failed, kind {}", kind.0));
            match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => start_again(&handle),
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => reload(&handle),
                _ => {} // WebView2 starts the others again by itself.
            }
            Ok(())
        }));
        let _ = core.add_ProcessFailed(&failed, &mut token);
    });
    wait_for_page(app.handle().clone());
}

fn wait_for_page(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(WAIT[0]));
        if LOADED.load(Relaxed) {
            return;
        }
        log(&format!("no page after {} s, loading it again", WAIT[0]));
        reload(&app);
        std::thread::sleep(Duration::from_secs(WAIT[1]));
        if !LOADED.load(Relaxed) {
            log("still no page");
            start_again(&app);
        }
    });
}

fn reload(app: &tauri::AppHandle) {
    if RELOADS.fetch_add(1, Relaxed) >= MAX_RELOADS {
        return log("it keeps failing, giving up");
    }
    LOADED.store(false, Relaxed);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.reload();
    }
}

fn start_again(app: &tauri::AppHandle) {
    if is_again() {
        return log("already started again once, giving up");
    }
    let Ok(exe) = std::env::current_exe() else { return };
    log("starting the window again");
    if std::process::Command::new(exe).args(std::env::args().skip(1)).arg(AGAIN).spawn().is_ok() {
        app.exit(0);
    }
}
