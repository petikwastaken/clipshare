//! Clipshare window. Started by the daemon from the tray and exits when closed.
//!
//! It reads the daemon's queue.json and config.json and sends every change to
//! the daemon as a JSON command (WM_COPYDATA), so the daemon stays the only
//! writer. Calls to the backend for already uploaded clips (edit, tags, share)
//! are made here in Rust, because the backend's CORS does not allow the
//! webview's origin.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alive;
mod copy;
mod info;
mod update;
#[path = "../../daemon/src/tracks.rs"]
mod tracks;

use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{Emitter, Manager};
use windows_sys::Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT};
use windows_sys::Win32::UI::Shell::{SHDefExtractIconW, ShellExecuteW};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, FindWindowW, GetForegroundWindow, GetIconInfo, ICONINFO, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SendMessageTimeoutW,
    SetForegroundWindow, ShowWindow, SMTO_NORMAL, SW_RESTORE, SW_SHOWNORMAL, WM_COPYDATA,
};

const DAEMON_CLASS: &str = "ClipshareNextDaemonWindow";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Clipshare Next";
/// Where Windows keeps what the user turned off in Settings > Apps > Startup (or in the Task Manager).
const RUN_OFF_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

/// 0 = look again, 1 = Czech, 2 = English.
static EN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// English unless Windows is in Czech or Slovak (same rule as the daemon's `util::en`).
fn en() -> bool {
    match EN.load(Relaxed) {
        0 => {
            let en = chosen_lang().map_or_else(
                // SAFETY: no conditions, the language comes back by value.
                || !matches!(unsafe { GetUserDefaultUILanguage() } & 0x3ff, 0x05 | 0x1b), // LANG_CZECH, LANG_SLOVAK
                |l| l == "en",
            );
            EN.store(1 + en as u8, Relaxed);
            en
        }
        known => known == 2,
    }
}

const LANG_KEY: &str = "Software\\Clipshare Next";

/// The language in the settings: `cs`, `en`, or `system` for the one of Windows. The daemon reads it from here too.
#[tauri::command]
fn set_language(language: String) -> Result<(), String> {
    if !["cs", "en", "system"].contains(&language.as_str()) {
        return Err("language".into());
    }
    let data = w(&language);
    // SAFETY: the texts end with zero and live until the end of the statement, and the length is that of `data` in
    // bytes.
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, w(LANG_KEY).as_ptr(), w("Language").as_ptr(), REG_SZ, data.as_ptr() as *const _, (data.len() * 2) as u32) };
    EN.store(0, Relaxed);
    if r == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(r as i32).to_string()) }
}

/// The language picked in the installer or in the settings. `None` = as Windows.
fn chosen_lang() -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let (key, name) = (w(LANG_KEY), w("Language"));
    let mut buf = [0u16; 8];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: the texts end with zero, and `size` is the size of the buffer in bytes. Everything lives through the
    // call.
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut size) } == 0;
    // (Too long a value: `size` says how big a buffer it needs.)
    let text = String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1).min(buf.len())]);
    Some(text).filter(|t| ok && (t == "cs" || t == "en"))
}

const LANG_CS: &str = include_str!("../../lang/cs.json");
const LANG_EN: &str = include_str!("../../lang/en.json");

/// All texts of both languages for the page (`tx` in index.html): one place for every text.
#[tauri::command]
fn lang() -> Value {
    alive::loaded();
    serde_json::json!({
        "cs": serde_json::from_str::<Value>(LANG_CS).unwrap_or_default(),
        "en": serde_json::from_str::<Value>(LANG_EN).unwrap_or_default(),
    })
}

/// Text by key from `client/next/lang/cs.json` / `en.json` (one file per language for the whole client), in the language of
/// the window.
fn t(key: &'static str) -> &'static str {
    static PACKS: [std::sync::OnceLock<std::collections::HashMap<String, String>>; 2] = [const { std::sync::OnceLock::new() }; 2];
    let en = en();
    let pack = PACKS[en as usize].get_or_init(|| {
        let all: std::collections::HashMap<String, Value> = serde_json::from_str(if en { LANG_EN } else { LANG_CS }).unwrap_or_default();
        all.into_iter().filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string()))).collect()
    });
    pack.get(key).map(|s| s.as_str()).unwrap_or(key)
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// `%LOCALAPPDATA%\Clipshare Next`: the queue, logs and lists of the daemon (`util::data_dir` there).
fn data_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").join("Clipshare Next")
}

/// The user's Videos folder, also when it was moved to another drive (the same as the daemon's `util::videos_dir`).
fn videos_dir() -> PathBuf {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath};
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: after a success `out` is a text ended by zero. It is copied and then freed once; freeing null does
    // nothing.
    let found = unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_Videos, 0, std::ptr::null_mut(), &mut out) >= 0 && !out.is_null();
        let len = if ok { (0..).take_while(|i| *out.add(*i) != 0).count() } else { 0 };
        let path = ok.then(|| PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(out, len))));
        CoTaskMemFree(out as *const _);
        path
    };
    found.unwrap_or_else(|| env_dir("USERPROFILE").join("Videos"))
}

fn read_json(path: PathBuf) -> Option<Value> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

fn config() -> Value {
    read_json(env_dir("APPDATA").join("Clipshare Next").join("config.json")).unwrap_or_else(|| json!({}))
}

/// The server a command is for: one of the parties, without it the main one.
fn base_of(api: &Option<String>) -> String {
    api.as_ref().filter(|a| !a.is_empty()).map_or_else(api_base, |a| a.trim_end_matches('/').to_string())
}

/// The user's Discord id in that party.
fn my_uid(api: &Option<String>) -> Result<String, String> {
    let (cfg, base) = (config(), base_of(api));
    let party = cfg["parties"].as_array().into_iter().flatten().find(|p| p["api"].as_str() == Some(&base));
    party.and_then(|p| p["discord_uid"].as_str()).map(String::from).ok_or_else(|| t("app.areNotSigned").to_string())
}

/// The main party, empty without one.
fn api_base() -> String {
    config()["api_base"].as_str().unwrap_or_default().trim_end_matches('/').to_string()
}

fn token(api: &str) -> Option<String> {
    let t = w(&format!("Clipshare Next:{api}"));
    // SAFETY: `CredReadW` succeeded, so `cred` is a valid credential and its blob has `CredentialBlobSize` bytes. It is
    // copied and then freed once.
    unsafe {
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        if CredReadW(t.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 || cred.is_null() || (*cred).CredentialBlob.is_null() {
            return None;
        }
        let c = &*cred;
        let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let s = String::from_utf8(bytes.to_vec()).ok();
        CredFree(cred as *const _);
        s.filter(|s| !s.is_empty())
    }
}

fn daemon_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|d| d.join("clipshare-next.exe"))
}

/// The own recorder, next to the window's exe.
fn capture_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|d| d.join("clipshare-capture.exe"))
}

fn capture_cmd() -> Option<std::process::Command> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = capture_exe().filter(|p| p.exists())?;
    let mut c = std::process::Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW).stdin(std::process::Stdio::null());
    Some(c)
}

/// Can this be the clip key? Takes it for a moment; a failure means another program holds it. The window asks
/// after the recorder gave its own key up (`key_capture`), so ours never counts as taken.
#[tauri::command]
async fn key_free(modifiers: u32, vk: u32) -> bool {
    // SAFETY: no pointers are passed.
    tauri::async_runtime::spawn_blocking(move || unsafe {
        // Registered and released on the same thread, as Windows wants it.
        let ok = RegisterHotKey(std::ptr::null_mut(), 1, modifiers | MOD_NOREPEAT, vk) != 0;
        if ok {
            UnregisterHotKey(std::ptr::null_mut(), 1);
        }
        ok
    })
    .await
    .unwrap_or(false)
}

/// "Přehrát" next to the sound after a saved clip: the recorder plays it, so it sounds the same.
#[tauri::command]
fn play_sound(sound: String, volume: u32) -> Result<(), String> {
    let mut c = capture_cmd().ok_or_else(|| t("settings.recorderMissing").to_string())?;
    c.args(["--play-sound", &sound, "--volume", &volume.min(100).to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// What the settings can offer on this PC: codecs the graphics card really encodes (each tried on one frame), the
/// monitors and the microphones. Takes about a second, so the window asks once.
#[tauri::command]
async fn recorder_probe(monitor: Option<String>) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        let out = capture_cmd().and_then(|mut c| c.args(["--probe", "--monitor", monitor.as_deref().unwrap_or("1")]).output().ok()).map(|o| o.stdout).unwrap_or_default();
        serde_json::from_slice(out.trim_ascii()).unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

/// The running `--levels`. It ends when its stdin closes, so also with this window.
static LEVELS: std::sync::Mutex<Option<std::process::ChildStdin>> = std::sync::Mutex::new(None);

/// Moving bars of the mixer: `levels` events with how loud the computer, Discord and the microphone are now.
/// `on: false` stops them. They run only while the sound settings are open.
#[tauri::command]
fn levels(app: tauri::AppHandle, on: bool, microphone: Option<String>) {
    let mut running = LEVELS.lock().unwrap();
    *running = None;
    let Some(mut c) = capture_cmd().filter(|_| on) else { return };
    c.arg("--levels");
    if let Some(id) = microphone {
        c.args(["--mic", &id]);
    }
    let child = c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn();
    let Ok(mut child) = child else { return };
    *running = child.stdin.take();
    let Some(out) = child.stdout.take() else { return };
    std::thread::spawn(move || {
        for line in std::io::BufRead::lines(std::io::BufReader::new(out)).map_while(Result::ok) {
            // Lines with `ev` are its messages, not levels.
            if let Some(v) = serde_json::from_str::<Value>(&line).ok().filter(|v| v.get("ev").is_none()) {
                let _ = app.emit("levels", v);
            }
        }
        let _ = child.wait();
    });
}

/// Clips in a folder with their time. Only names of the program where others share its folder (the same rule as the
/// daemon's `detect::name_filter`).
fn clips_in(source: &Value) -> Vec<(f64, PathBuf, u64)> {
    type Found = Vec<(f64, PathBuf, u64)>;
    fn look(dir: &std::path::Path, depth: u32, skip: &[&str], wanted: fn(&str) -> bool, out: &mut Found) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                if depth > 0 && !skip.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                    look(&path, depth - 1, &[], wanted, out);
                }
            } else if name.to_lowercase().ends_with(".mp4") && wanted(&name) {
                let saved = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
                out.push((saved, path, meta.len()));
            }
        }
    }
    let Some(folder) = source["folder"].as_str() else { return Vec::new() };
    let (skip, wanted): (&[&str], fn(&str) -> bool) = match source["kind"].as_str() {
        Some("Nvidia") => (&["Medal", "SteelSeries Moments", "Clips", "Captures", "Radeon ReLive", "Clipshare"], |n| n.ends_with(".DVR.mp4")),
        Some("Amd") => (&[], |n| n.contains("_replay_")),
        _ => (&[], |_| true),
    };
    let mut out = Vec::new();
    look(std::path::Path::new(folder), 2, skip, wanted, &mut out);
    out
}

/// Clips on this PC for the library, newest first (the queue knows only those saved while Clipshare ran): the folder
/// clips are saved to now and those the user added from other programs.
#[tauri::command]
async fn library() -> Vec<Value> {
    const LIMIT: usize = 5000;
    tauri::async_runtime::spawn_blocking(|| {
        let cfg = config();
        let older = cfg["library"].as_array().cloned().unwrap_or_default();
        let mut out: Vec<(f64, PathBuf, u64)> = std::iter::once(&cfg["source"]).chain(&older).flat_map(clips_in).collect();
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut seen = std::collections::HashSet::new();
        let one = |(saved, path, size): (f64, PathBuf, u64)| json!({ "path": path, "end_unix": saved, "size": size });
        out.into_iter().filter(|c| seen.insert(c.1.clone())).take(LIMIT).map(one).collect()
    })
    .await
    .unwrap_or_default()
}

/// Clips for the wall behind the first start: the newest ones, one from each folder (game) in turn. There are some more
/// than the wall shows, for those whose picture cannot be made.
#[tauri::command]
async fn wall_clips(app: tauri::AppHandle) -> Vec<Value> {
    const SHOWN: usize = 36;
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = config();
        let older = cfg["library"].as_array().cloned().unwrap_or_default();
        let mut all: Vec<(f64, PathBuf, u64)> = candidates().iter().chain([&cfg["source"]]).chain(&older).flat_map(clips_in).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.dedup_by(|a, b| a.1 == b.1);
        // A clip of the desktop can show a call or messages. Those are not for a decoration.
        all.retain(|c| !of_desktop(&c.1));
        let out = in_turns(all, SHOWN);
        out.into_iter()
            .map(|(_, path, size)| {
                let _ = app.asset_protocol_scope().allow_file(&path);
                json!({ "path": path, "size": size })
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Names for "no game": ours (now and earlier) and NVIDIA's.
fn of_desktop(clip: &std::path::Path) -> bool {
    let none = |s: Option<&std::ffi::OsStr>| {
        let s = s.unwrap_or_default().to_string_lossy().to_lowercase();
        ["desktop", "clipshare", "base profile"].iter().any(|n| s.starts_with(n))
    };
    none(clip.file_name()) || none(clip.parent().and_then(|p| p.file_name()))
}

/// The first of every folder, then the second of every folder and so on.
fn in_turns(clips: Vec<(f64, PathBuf, u64)>, most: usize) -> Vec<(f64, PathBuf, u64)> {
    let mut nth = std::collections::HashMap::new();
    let mut out: Vec<(usize, (f64, PathBuf, u64))> = clips
        .into_iter()
        .map(|c| {
            let n = nth.entry(c.1.parent().map(PathBuf::from)).or_insert(0);
            *n += 1;
            (*n, c)
        })
        .collect();
    out.sort_by_key(|(n, _)| *n); // keeps the newest first within a turn
    out.into_iter().take(most).map(|(_, c)| c).collect()
}

/// Folders of other clipping programs with how many clips are in them, for moving here from another program.
#[tauri::command]
async fn older_clips() -> Vec<Value> {
    tauri::async_runtime::spawn_blocking(|| {
        let cfg = config();
        let videos = videos_dir();
        let mut all = candidates();
        // Programs without support of their own: their clips are ordinary files as well.
        for (name, folder) in [("Outplayed", videos.join("Overwolf").join("Outplayed")), ("Xbox Game Bar", videos.join("Captures"))] {
            all.push(json!({ "kind": "Custom", "name": name, "folder": folder }));
        }
        // Folders the user added by hand.
        for s in cfg["library"].as_array().into_iter().flatten() {
            if !all.iter().any(|c| c["folder"] == s["folder"]) {
                let name = s["folder"].as_str().and_then(|f| f.rsplit('\\').next()).unwrap_or_default();
                all.push(json!({ "kind": s["kind"], "name": name, "folder": s["folder"] }));
            }
        }
        let mut out = Vec::new();
        for mut c in all.into_iter().filter(|c| c["folder"] != cfg["source"]["folder"]) {
            let count = clips_in(&c).len();
            let on = cfg["library"].as_array().into_iter().flatten().any(|s| s["folder"] == c["folder"]);
            if count > 0 || on {
                c["count"] = json!(count);
                c["on"] = json!(on);
                out.push(c);
            }
        }
        out
    })
    .await
    .unwrap_or_default()
}

/// Where the NVIDIA app really saves clips: the user may have picked any folder there.
fn nvidia_folder() -> Option<PathBuf> {
    let key = w("Software\\NVIDIA Corporation\\Global\\ShadowPlay\\NVSPCAPS");
    let name = w("DefaultPathW");
    let mut buf = [0u16; 512];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: the texts end with zero, and `size` is the size of the buffer in bytes. Everything lives through the
    // call.
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_BINARY, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut size) } == 0;
    let text = String::from_utf16_lossy(&buf[..(size as usize / 2).min(buf.len())]);
    let text = text.trim_end_matches('\0').trim();
    (ok && !text.is_empty()).then(|| PathBuf::from(text))
}

/// An own sound after a saved clip: at most 5 s (docs/recorder.md part 4). The recorder checks it the same way
/// it will load it; a good one is copied to `sounds\`, so moving or deleting the original does not break it.
/// Returns its file name there.
#[tauri::command]
async fn own_sound(path: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut c = capture_cmd().ok_or_else(|| t("settings.recorderMissing").to_string())?;
        let out = c.args(["--probe-sound", &path]).output().map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_slice(out.stdout.trim_ascii()).unwrap_or_default();
        if v["ok"].as_bool() != Some(true) {
            let secs = v["ms"].as_u64().map(|ms| format!("{:.1}", ms as f64 / 1000.0).replace('.', if en() { "." } else { "," }));
            return Err(match (v["code"].as_str(), secs) {
                (Some("too_long"), Some(s)) => t("settings.soundTooLong").replace("{seconds}", &s),
                (Some("too_long"), None) => t("settings.soundTooLongUnknown").to_string(),
                _ => t("settings.soundUnreadable").to_string(),
            });
        }
        let dir = data_dir().join("sounds");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = keep_sound(&PathBuf::from(&path), &dir).map_err(|e| e.to_string())?;
        Ok(json!({ "file": file, "ms": v["ms"] }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// How long the sound of a file is (also a video), in ms; `None` = it has none the recorder can read.
#[tauri::command]
async fn sound_length(path: String) -> Option<u64> {
    tauri::async_runtime::spawn_blocking(move || {
        let out = capture_cmd()?.args(["--sound-length", &path]).output().ok()?;
        serde_json::from_slice::<Value>(out.stdout.trim_ascii()).ok()?["ms"].as_u64()
    })
    .await
    .ok()
    .flatten()
}

/// A part of a longer sound or of a video as a WAV, named as the file, for trying it and then for `own_sound`.
#[tauri::command]
async fn sound_cut(path: String, from: u64, len: u64) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = std::env::temp_dir().join("clipshare-sound");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stem = PathBuf::from(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "sound".into());
        let out = dir.join(format!("{stem}.wav"));
        let (from, len) = (from.to_string(), len.min(5000).to_string());
        let mut c = capture_cmd().ok_or_else(|| t("settings.recorderMissing").to_string())?;
        let ok = c.args(["--cut-sound", &path, "--from", &from, "--for", &len, "--to"]).arg(&out).status().is_ok_and(|s| s.success());
        if ok { Ok(out.to_string_lossy().into_owned()) } else { Err(t("settings.soundUnreadable").to_string()) }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Copies the sound to `dir`. Another one of the same name stays and this one gets a number; the same file again is not
/// copied twice.
fn keep_sound(src: &std::path::Path, dir: &std::path::Path) -> std::io::Result<String> {
    let data = std::fs::read(src)?;
    let part = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, ext) = (part(src.file_stem()), part(src.extension()));
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") };
        match std::fs::read(dir.join(&name)) {
            Ok(there) if there == data => return Ok(name),
            Ok(_) => n += 1,
            Err(_) => return std::fs::write(dir.join(&name), &data).map(|_| name),
        }
    }
}

fn daemon_running() -> bool {
    let class = w(DAEMON_CLASS);
    // SAFETY: the class name ends with zero and lives through the call.
    unsafe { !FindWindowW(class.as_ptr(), std::ptr::null()).is_null() }
}

/// Website of the server in use: the API host without its `api.` subdomain (the same split as
/// the backend's router: `api.<domain>` = API, `<domain>` = website). Nothing hardcoded.
fn web_origin(api_base: &str) -> String {
    let base = api_base.trim().trim_end_matches('/');
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    let host = rest.split('/').next().unwrap_or(rest);
    format!("{scheme}://{}", host.strip_prefix("api.").unwrap_or(host))
}

/// Privacy policy or terms of use on the website of a party (frontend/privacy.html, terms.html). `api` is what the user
/// has typed so far when signing in, without it the main party.
#[tauri::command]
fn open_web(page: String, api: Option<String>) -> Result<(), String> {
    let file = match page.as_str() {
        "privacy" => "privacy.html",
        "terms" => "terms.html",
        _ => return Err(t("app.invalidLinkKind").into()),
    };
    let web = format!("{}/{file}", web_origin(&base_of(&api)));
    if !is_web(&web) {
        return Err(t("app.addressMustStartHttps").into());
    }
    shell_open(&web);
    Ok(())
}

/// The website with the clips of a party. `/health` says where it is (`web`, docs/backend-zmeny.md); a server that does
/// not say it yet has the website next to the API.
#[tauri::command]
async fn open_party(api: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let base = base_of(&api);
        let said = agent().get(&format!("{base}/health")).timeout(Duration::from_secs(4)).call().ok().and_then(|r| r.into_json::<Value>().ok());
        let web = said.and_then(|v| v["web"].as_str().filter(|w| is_web(w)).map(String::from));
        shell_open(&web.unwrap_or_else(|| format!("{}/spa.html", web_origin(&base))));
    })
    .await
    .map_err(|e| e.to_string())
}

/// Only a website may be opened: Windows would also start a program from an address that a server sends.
fn is_web(address: &str) -> bool {
    let local = ["http://127.0.0.1", "http://localhost"].iter().any(|l| address.strip_prefix(l).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])));
    (address.starts_with("https://") || local) && !address.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

fn shell_open(target: &str) {
    let t = w(target);
    let op = w("open");
    // SAFETY: the texts end with zero and live through the call; the others may be null.
    unsafe {
        ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), t.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
    }
}

fn ensure_daemon() {
    if !daemon_running() {
        if let Some(exe) = daemon_exe().filter(|p| p.exists()) {
            let _ = std::process::Command::new(exe).spawn();
            std::thread::sleep(Duration::from_millis(600));
        }
    }
}

// ---------- backend ----------

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("clipshare-client-ui/", env!("CARGO_PKG_VERSION")))
        .build()
}

fn api_call(api: &Option<String>, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    api_try(api, method, path, body).map_err(|e| e.text)
}

/// The server said no: its code (API.md 3.6, empty when there was none) and the text for the user.
#[derive(Debug, PartialEq)]
struct Refused {
    code: String,
    text: String,
}
impl From<String> for Refused {
    fn from(text: String) -> Refused {
        Refused { code: String::new(), text }
    }
}

/// What the server answered with an error. An older server sends a sentence instead of a code: shown as it is.
fn refused(status: u16, body: Option<Value>) -> Refused {
    let code = body.and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_default();
    let text = match code.as_str() {
        "clip_changed" => t("server.clip_changed"),
        "clip_not_found" => t("server.clip_not_found"),
        "delete_incomplete" => t("server.delete_incomplete"),
        "internal_error" => t("server.internal_error"),
        "invalid_category" => t("server.invalid_category"),
        "invalid_color" => t("server.invalid_color"),
        "invalid_external_id" => t("server.invalid_external_id"),
        "invalid_label" => t("server.invalid_label"),
        "label_too_long" => t("server.label_too_long"),
        "link_conflict" => t("server.link_conflict"),
        "link_not_found" => t("server.link_not_found"),
        "link_taken" => t("server.link_taken"),
        "member_not_on_server" => t("server.member_not_on_server"),
        "no_changes" => t("server.no_changes"),
        "not_owner" => t("server.not_owner"),
        "storage_error" => t("server.storage_error"),
        "tag_exists" => t("server.tag_exists"),
        "tag_not_found" => t("server.tag_not_found"),
        "wrong_tag_category" => t("server.wrong_tag_category"),
        // Tags from Discord (API.md 20.3).
        "invalid_time" => t("app.clipHasNoValid"),
        "invalid_range" => t("app.clipHasInvalidLength"),
        "invalid_discord_uid" => t("app.clipHasNoValid2"),
        "autotagging_failed" => t("app.couldNotGetTags"),
        "" => return format!("{} {status}.", t("app.serverReturnedError")).into(),
        said if said.contains(' ') => said,
        other => return Refused { text: format!("{} {status} ({other}).", t("app.serverReturnedError")), code },
    }
    .to_string();
    Refused { code, text }
}

fn api_try(api: &Option<String>, method: &str, path: &str, body: Option<Value>) -> Result<Value, Refused> {
    let base = base_of(api);
    let tok = token(&base).ok_or_else(|| t("app.areNotSigned").to_string())?;
    let req = agent().request(method, &format!("{base}{path}")).set("Cookie", &format!("relace={tok}"));
    let resp = match body {
        Some(b) => req.send_json(b),
        None => req.call(),
    };
    match resp {
        Ok(r) => r.into_json::<Value>().map_err(|e| format!("{} ({e}).", t("app.invalidServerResponse")).into()),
        Err(ureq::Error::Status(401, _)) => {
            // Session expired: the daemon forgets the key, the window then shows the sign-in.
            let _ = daemon(json!({ "cmd": "expired", "api": base }));
            Err(t("app.signExpiredSignAgain").to_string().into())
        }
        Err(ureq::Error::Status(status, r)) => Err(refused(status, r.into_json().ok())),
        Err(e) => Err(format!("{} ({e}).", t("app.cannotReachServer")).into()),
    }
}

// ---------- commands ----------

/// Clipping programs with their folders, the same as the daemon's detect.rs (the first existing one of each program);
/// logos are bundled in web/img.
fn candidates() -> Vec<Value> {
    let videos = videos_dir();
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let first = |l: Vec<PathBuf>| l.iter().find(|p| p.exists()).cloned().unwrap_or_else(|| l[0].clone());
    let mut out: Vec<Value> = vec![
        // The own recorder: always there, it makes its own folder.
        json!({ "kind": "Clipshare", "name": "Clipshare Client", "folder": videos.join("Clipshare"), "exists": capture_exe().is_some_and(|p| p.exists()) }),
    ];
    out.extend([
        ("Nvidia", "NVIDIA ShadowPlay", nvidia_folder().into_iter().chain([videos.clone()]).collect()),
        ("Medal", "Medal.tv", vec![PathBuf::from(format!(r"{drive}\Medal\Clips")), videos.join(r"Medal\Clips")]),
        ("SteelSeries", "SteelSeries Moments", vec![videos.join("Clips"), videos.join("SteelSeries Moments")]),
        ("Amd", "AMD Adrenalin", vec![videos.join("Radeon ReLive")]),
    ]
    .into_iter()
    .map(|(kind, name, folders)| {
        let folder = first(folders);
        // NVIDIA's folder is Videos itself, which every PC has: only its own settings say it is there.
        let exists = folder.is_dir() && (kind != "Nvidia" || nvidia_folder().is_some());
        json!({ "kind": kind, "name": name, "folder": folder, "exists": exists })
    }));
    out
}

/// All the window shows. It asks again and again while it is open; `known` is the `stamp` of what it has, and when
/// nothing has changed since then, the answer is only `same`: the queue can be long.
#[tauri::command(async)]
fn get_state(app: tauri::AppHandle, known: Option<String>) -> Value {
    let cfg = config();
    let data = data_dir();
    // Parties with a sign-in.
    let signed: Vec<&str> = cfg["parties"].as_array().into_iter().flatten().filter_map(|p| p["api"].as_str()).filter(|a| token(a).is_some()).collect();
    // Before reading: what is written meanwhile will be seen the next time.
    let files = [env_dir("APPDATA").join("Clipshare Next").join("config.json"), data.join("queue.json"), data.join("encoders.json"), data.join("recorder.json")];
    let written = files.map(|f| std::fs::metadata(f).ok().and_then(|m| Some((m.len(), m.modified().ok()?))));
    let stamp = format!("{written:?} {signed:?} {}", daemon_running());
    if known.is_some_and(|k| k == stamp) {
        return json!({ "same": true });
    }
    let queue = read_json(data.join("queue.json")).unwrap_or_else(|| json!({ "clips": [] }));
    allow_clip_folders(&app, &cfg, &queue);
    json!({
        "stamp": stamp,
        "queue": queue,
        "config": cfg,
        "paired": !signed.is_empty(),
        "signed": signed,
        "daemon": daemon_running(),
        "candidates": candidates(),
        "view": take_view(),
        "autostart": autostart_enabled(),
        "lang": if en() { "en" } else { "cs" },
        "language": chosen_lang(),
        "version": env!("CARGO_PKG_VERSION"),
        // Working AV1 encoders the daemon detected (null = not probed yet).
        "encoders": read_json(data_dir().join("encoders.json")),
        // What the own recorder does now (the daemon writes it on every change).
        "recorder": read_json(data_dir().join("recorder.json")),
        "sounds_dir": data_dir().join("sounds"),
    })
}

/// Send a JSON command to the daemon (see daemon `on_ui_command`). Not on the main thread: while the daemon is busy, for
/// example with the Recycle Bin, the window must not freeze. The page sends them one after another.
#[tauri::command(async)]
fn daemon(cmd: Value) -> Result<(), String> {
    ensure_daemon();
    let class = w(DAEMON_CLASS);
    // SAFETY: the class name ends with zero and lives through the call.
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if hwnd.is_null() {
        return Err(t("app.notRunningBackground").into());
    }
    let bytes = cmd.to_string().into_bytes();
    let cds = COPYDATASTRUCT { dwData: 2, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as *mut _ };
    // SAFETY: `cds` and `bytes` live until the call returns, and Windows gives the other program its own copy.
    let done = unsafe { SendMessageTimeoutW(hwnd, WM_COPYDATA, 0, &cds as *const _ as isize, SMTO_NORMAL, 20_000, std::ptr::null_mut()) };
    if done != 0 { Ok(()) } else { Err(t("app.notRunningBackground").into()) }
}

/// Is the session still valid? Called when the window opens (3 days after its last use it expires).
#[tauri::command]
async fn check_login(api: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || api_call(&api, "GET", "/api/me", None).map(|_| ())).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_tags(api: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || api_call(&api, "GET", "/api/tags", None)).await.map_err(|e| e.to_string())?
}

/// Members of the Discord server (the bot sends them to the backend), for linking a people tag (API.md 10.x).
#[tauri::command]
async fn discord_members(api: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || api_call(&api, "GET", "/api/discord/members", None)).await.map_err(|e| e.to_string())?
}

/// Link a tag with a Discord member (`user`), a game (`game`, Discord app ID) or a game name (`game_name`).
/// `force` like the web: a thing linked to another tag moves here (the window warned about it).
#[tauri::command]
async fn tag_link(api: Option<String>, tag_id: i64, kind: String, external_id: String) -> Result<Value, String> {
    if !matches!(kind.as_str(), "user" | "game" | "game_name") {
        return Err(t("app.invalidLinkKind").into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        api_call(&api, "POST", "/api/tag/link", Some(json!({ "tag_id": tag_id, "kind": kind, "external_id": external_id, "force": true })))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Games from Discord's list (games-ids.txt from the daemon) whose name or alias matches `q`:
/// first those that start with it, then those that contain it. At most 30.
/// `ids`: instead of searching, return these games (names of a tag's linked games).
/// `icon` = Discord icon hash (cdn.discordapp.com/app-icons/<id>/<icon>.png), may be empty.
#[tauri::command]
async fn discord_games(q: String, ids: Option<Vec<String>>) -> Vec<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let q = q.trim().to_lowercase();
        if q.is_empty() && ids.is_none() {
            return Vec::new();
        }
        let text = std::fs::read_to_string(data_dir().join("games-ids.txt")).unwrap_or_default();
        let (mut starts, mut contains) = (Vec::new(), Vec::new());
        for line in text.lines() {
            let mut cols = line.split('\t');
            let (Some(id), Some(name)) = (cols.next(), cols.next()) else { continue };
            let aliases = cols.next().unwrap_or("");
            let item = json!({ "id": id, "name": name, "icon": cols.next().unwrap_or("") });
            if let Some(ids) = &ids {
                if ids.iter().any(|i| i == id) {
                    starts.push(item);
                }
                continue;
            }
            let names: Vec<String> = std::iter::once(name).chain(aliases.split('|')).filter(|n| !n.is_empty()).map(str::to_lowercase).collect();
            if names.iter().any(|n| n.starts_with(&q)) {
                starts.push(item);
            } else if names.iter().any(|n| n.contains(&q)) {
                contains.push(item);
            }
            if starts.len() >= 30 && ids.is_none() {
                break;
            }
        }
        starts.extend(contains);
        if ids.is_none() {
            starts.truncate(30);
        }
        starts
    })
    .await
    .unwrap_or_default()
}

fn query_escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Uploaded clips as the server has them now (title, tags, thumbnail…), so the window shows
/// what is on Clipshare, not what was saved locally. `ids` = public_ids from the queue,
/// `since` = ISO time a bit before the oldest of them was uploaded.
/// Returns { public_id: clip from /api/clips/search, or null when the clip was deleted }.
/// A clip whose state is unknown (network error, other account) is left out.
#[tauri::command]
async fn remote_clips(api: Option<String>, ids: Vec<String>, since: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let uid = my_uid(&api)?;
        let mut out = serde_json::Map::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let mut path = format!("/api/clips/search?owners={uid}&uploaded_from={}&sort=uploaded&count=32", query_escape(&since));
            if let Some(c) = &cursor {
                path += &format!("&cursor={}", query_escape(c));
            }
            let v = api_call(&api, "GET", &path, None)?;
            for c in v["clips"].as_array().into_iter().flatten() {
                if let Some(id) = c["public_id"].as_str().filter(|id| ids.iter().any(|x| x == id)) {
                    out.insert(id.to_string(), c.clone());
                }
            }
            cursor = v["next_cursor"].as_str().map(String::from);
            if cursor.is_none() || out.len() == ids.len() {
                break;
            }
        }
        // Not in the list: deleted only when /api/clip/info says 404.
        let base = base_of(&api);
        let tok = token(&base).unwrap_or_default();
        let missing: Vec<String> = ids.iter().filter(|id| !out.contains_key(*id)).cloned().collect();
        for id in &missing {
            let r = agent().get(&format!("{base}/api/clip/info?c={}", query_escape(id))).set("Cookie", &format!("relace={tok}")).call();
            if let Err(ureq::Error::Status(404, _)) = r {
                out.insert(id.clone(), Value::Null);
            }
        }
        Ok(Value::Object(out))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A clip file from the queue (mp4/webm that exists), for the editor's "Soubor" buttons.
fn clip_file(path: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(path);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !p.is_file() || !matches!(ext.as_str(), "mp4" | "webm") {
        return Err(t("app.clipFileNoLonger").into());
    }
    Ok(p)
}

/// Picture size, codec, frame rate, length and size of a clip on this PC (`info.rs`).
#[tauri::command]
async fn clip_info(path: String) -> Option<Value> {
    let p = clip_file(&path).ok()?;
    tauri::async_runtime::spawn_blocking(move || info::read(&p)).await.ok()?
}

/// Explorer with the clip selected.
#[tauri::command]
fn reveal_clip(path: String) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let p = clip_file(&path)?;
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Fullscreen for the video player (the page puts the player over the whole window).
#[tauri::command]
fn set_fullscreen(window: tauri::WebviewWindow, on: bool) -> Result<(), String> {
    window.set_fullscreen(on).map_err(|e| e.to_string())
}

const TAG_CATEGORIES: [&str; 4] = ["members", "games", "events", "other"];

fn is_hex_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
}

/// The fields of a tag as the backend wants them, checked the way the web's tag dialog does it (category, colors; API.md tags).
fn tag_fields(label: &str, category: &str, background_color: &str, text_color: &str) -> Result<Value, String> {
    let label: String = label.trim().chars().take(32).collect();
    if label.is_empty() {
        return Err(t("app.tagNeedsName").into());
    }
    if !TAG_CATEGORIES.contains(&category) || !is_hex_color(background_color) || !is_hex_color(text_color) {
        return Err(t("app.invalidTagCategoryColor").into());
    }
    Ok(json!({ "label": label, "category": category, "text_color": text_color, "background_color": background_color }))
}

#[tauri::command]
async fn create_tag(api: Option<String>, label: String, category: String, background_color: String, text_color: String) -> Result<Value, String> {
    let tag = tag_fields(&label, &category, &background_color, &text_color)?;
    tauri::async_runtime::spawn_blocking(move || api_call(&api, "POST", "/api/tags", Some(tag))).await.map_err(|e| e.to_string())?
}

/// Edit a tag: all fields (API.md 10.4). Changing the category drops links of the old kind.
#[tauri::command]
async fn update_tag(api: Option<String>, id: i64, label: String, category: String, background_color: String, text_color: String) -> Result<Value, String> {
    let tag = tag_fields(&label, &category, &background_color, &text_color)?;
    tauri::async_runtime::spawn_blocking(move || api_call(&api, "PUT", &format!("/api/tag?t={id}"), Some(tag))).await.map_err(|e| e.to_string())?
}

/// Delete a tag everywhere: from all clips and its Discord links (API.md 10.5).
#[tauri::command]
async fn delete_tag(api: Option<String>, id: i64) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || api_call(&api, "DELETE", &format!("/api/tag?t={id}"), None)).await.map_err(|e| e.to_string())?
}

/// Remove one Discord link of a tag (`id` from `links[].id`). Already gone = fine.
#[tauri::command]
async fn tag_unlink(api: Option<String>, id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || match api_try(&api, "DELETE", &format!("/api/tag/link?id={id}"), None) {
        Ok(_) => Ok(()),
        Err(e) if e.code == "link_not_found" => Ok(()),
        Err(e) => Err(e.text),
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Deserialize)]
struct UploadedEdit {
    public_id: String,
    title: String,
    description: String,
    tag_ids: Vec<i64>,
    can_be_public: bool,
    start: f64,
    end: f64,
    /// ISO time with zone, only when the user changed "Čas natočení".
    #[serde(default)]
    clipped_at: Option<String>,
}

/// Save edits of a clip that is already on the server.
#[tauri::command]
async fn save_uploaded(api: Option<String>, edit: UploadedEdit) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut body = json!({
            "public_id": edit.public_id,
            "description": if edit.description.trim().is_empty() { Value::Null } else { json!(edit.description) },
            "can_be_public": edit.can_be_public,
            "start_time": edit.start,
            "end_time": edit.end,
        });
        if !edit.title.trim().is_empty() {
            body["title"] = json!(edit.title.trim());
        }
        if let Some(at) = edit.clipped_at.filter(|a| !a.is_empty()) {
            body["clipped_at"] = json!(at);
        }
        api_call(&api, "POST", "/api/clip/edit", Some(body))?;
        api_call(&api, "POST", "/api/clip/tags", Some(json!({ "public_id": edit.public_id, "tag_ids": edit.tag_ids })))?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Deletes the user's own clip on Clipshare (API.md 9.2). The file on this PC stays. Already gone = done.
#[tauri::command]
async fn delete_uploaded(api: Option<String>, public_id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let base = base_of(&api);
        let tok = token(&base).ok_or(t("app.areNotSigned"))?;
        let req = agent().delete(&format!("{base}/api/clip/delete?c={}", query_escape(&public_id))).set("Cookie", &format!("relace={tok}"));
        match req.call() {
            Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(()),
            Err(ureq::Error::Status(401, _)) => {
                let _ = daemon(json!({ "cmd": "expired", "api": base }));
                Err(t("app.signExpiredSignAgain").into())
            }
            Err(ureq::Error::Status(403, _)) => Err(t("app.deleteNotYours").into()),
            Err(ureq::Error::Status(status, r)) => {
                let no = refused(status, r.into_json().ok());
                Err(if no.code == "clip_in_moment" { t("app.deleteInMoment").into() } else { no.text })
            }
            Err(e) => Err(format!("{} ({e}).", t("app.cannotReachServer"))),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Where Windows says which programs may use the microphone.
#[tauri::command]
fn open_microphone_settings() {
    shell_open("ms-settings:privacy-microphone");
}

/// How to host an own Clipshare.
#[tauri::command]
fn open_repo() {
    shell_open("https://github.com/petikwastaken/clipshare");
}

#[tauri::command]
async fn share_link(api: Option<String>, public_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let v = api_call(&api, "POST", "/api/clip/share", Some(json!({ "public_id": public_id })))?;
        v["share_url"].as_str().map(String::from).ok_or_else(|| t("app.serverReturnedNoLink").into())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Is there a Clipshare backend at this address? Checked before saving it.
#[tauri::command]
async fn check_server(url: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !is_web(&url) {
            return Err(t("app.addressMustStartHttps").to_string());
        }
        let resp = agent()
            .get(&format!("{}/health", url.trim_end_matches('/')))
            .call()
            .map_err(|_| t("app.notRunningAtAddress").to_string())?;
        let v: Value = resp.into_json().map_err(|_| t("app.notRunningAtAddress").to_string())?;
        if v["status"] == "ok" { Ok(()) } else { Err(t("app.serverDownRightNow").to_string()) }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_logs() {
    shell_open(&data_dir().join("logs").to_string_lossy());
}

// ---------- custom games ----------

unsafe extern "system" fn collect_window(hwnd: HWND, list: LPARAM) -> BOOL {
    let list = &mut *(list as *mut Vec<(u32, String)>);
    let len = GetWindowTextLengthW(hwnd);
    if IsWindowVisible(hwnd) == 0 || len == 0 {
        return 1;
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != 0 && n > 0 {
        list.push((pid, String::from_utf16_lossy(&buf[..n as usize])));
    }
    1
}

fn exe_path(pid: u32) -> Option<String> {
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
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

// ---------- game being played (header of the window) ----------

/// Running processes as (pid, lowercase exe name).
fn processes() -> Vec<(u32, String)> {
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
                let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
                out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

/// Same rule as the daemon's `games::matches` (Discord's way): the exe path ends
/// with the entry; without a readable path the exe name alone decides.
fn game_matches(list: &[String], exe: &str, full_path: Option<&str>) -> bool {
    let path = full_path.map(|p| format!("/{}", p.to_lowercase().replace('\\', "/")));
    list.iter().any(|entry| {
        let name = entry.rsplit('/').next().unwrap_or(entry);
        name == exe && path.as_ref().is_none_or(|p| p.ends_with(&format!("/{entry}")))
    })
}

/// The game the user plays right now, for the window header: a still running
/// game the daemon waits for (`waiting` = its pids), else a running hand-added
/// game or one from Discord's list (the foreground one first). Only while the
/// window is open; unlike the daemon it never guesses from the foreground app.
#[tauri::command]
async fn current_game(waiting: Vec<u32>) -> Option<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let procs = processes();
        let mut titles: Vec<(u32, String)> = Vec::new();
        // SAFETY: `EnumWindows` calls the function only before it returns, and that one casts the pointer back to the
        // same `Vec`.
        unsafe { EnumWindows(Some(collect_window), &mut titles as *mut _ as LPARAM) };
        // games.txt from the daemon: "<exe pattern>\t<game name>" per line.
        let named: Vec<(String, String)> = std::fs::read_to_string(data_dir().join("games.txt"))
            .map(|s| {
                s.lines()
                    .map(|l| {
                        let (e, n) = l.split_once('\t').unwrap_or((l, ""));
                        (e.to_string(), n.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Games the user removed, by name or by exe (the daemon does the same, games::load).
        let hidden = config()["hidden_games"].as_array().cloned().unwrap_or_default();
        let is = |key: &str, value: &str| !value.is_empty() && hidden.iter().any(|h| h[key].as_str().unwrap_or("").to_lowercase() == value.to_lowercase());
        let not_games: Vec<&str> = named.iter().filter(|(_, n)| is("name", n)).map(|(e, _)| e.rsplit('/').next().unwrap_or(e)).collect();
        let list: Vec<String> = named.iter().filter(|(_, n)| !is("name", n)).map(|(e, _)| e.clone()).collect();
        // Name: Discord's game name, else the window title, else the exe name.
        let describe = |pid: u32, exe: &str, is_waiting: bool| {
            let path = exe_path(pid);
            let discord = named
                .iter()
                .find(|(e, n)| !n.is_empty() && game_matches(std::slice::from_ref(e), exe, path.as_deref()))
                .map(|(_, n)| n.clone());
            let name = discord
                .or_else(|| titles.iter().find(|(p, t)| *p == pid && !t.trim().is_empty()).map(|(_, t)| t.trim().to_string()))
                .unwrap_or_else(|| exe.trim_end_matches(".exe").to_string());
            json!({ "pid": pid, "path": path, "exe": exe, "name": name, "waiting": is_waiting })
        };
        if let Some((pid, exe)) = procs.iter().find(|(p, _)| waiting.contains(p)) {
            return Some(describe(*pid, exe, true));
        }
        let custom: Vec<String> = config()["custom_games"]
            .as_array()
            .map(|a| a.iter().filter_map(|g| g.as_str()).map(|g| g.to_lowercase().replace('\\', "/")).collect())
            .unwrap_or_default();
        // SAFETY: `pid` is a valid place for the result; without a window in front it stays zero.
        let fg = unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
            pid
        };
        let mut found: Vec<&(u32, String)> = procs
            .iter()
            .filter(|(pid, exe)| {
                let hit = |l: &[String]| game_matches(l, exe, None) && game_matches(l, exe, exe_path(*pid).as_deref());
                // From the list only with a window: Roblox can wait in the background all day.
                !is("exe", exe) && !not_games.contains(&exe.as_str()) && (hit(&custom) || (titles.iter().any(|(p, _)| p == pid) && hit(&list)))
            })
            .collect();
        found.sort_by_key(|(pid, _)| *pid != fg);
        found.first().map(|(pid, exe)| describe(*pid, exe, false))
    })
    .await
    .ok()
    .flatten()
}

/// Icon of an exe as 64x64 RGBA pixels (the window draws it on a canvas).
#[tauri::command]
async fn exe_icon(path: String) -> Option<Value> {
    // SAFETY: zeros are valid structures. The buffers have the sizes that are passed. The icon and its bitmaps belong
    // to us and are freed once.
    tauri::async_runtime::spawn_blocking(move || unsafe {
        let wide = w(&path);
        let mut icon = std::ptr::null_mut();
        if SHDefExtractIconW(wide.as_ptr(), 0, 0, &mut icon, std::ptr::null_mut(), 64) != 0 || icon.is_null() {
            return None;
        }
        let mut info: ICONINFO = std::mem::zeroed();
        let ok = GetIconInfo(icon, &mut info) != 0;
        DestroyIcon(icon);
        if !ok {
            return None;
        }
        let mut out = None;
        let mut bm: BITMAP = std::mem::zeroed();
        if !info.hbmColor.is_null()
            && GetObjectW(info.hbmColor, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut _) != 0
        {
            let (wd, ht) = (bm.bmWidth, bm.bmHeight);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wd,
                biHeight: -ht, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut px = vec![0u8; (wd * ht * 4) as usize];
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let lines = GetDIBits(dc, info.hbmColor, 0, ht as u32, px.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS);
            DeleteDC(dc);
            if lines == ht {
                // Old icons have no alpha channel: show them opaque.
                let no_alpha = px.chunks(4).all(|c| c[3] == 0);
                for c in px.chunks_mut(4) {
                    c.swap(0, 2); // BGRA -> RGBA
                    if no_alpha {
                        c[3] = 255;
                    }
                }
                out = Some(json!({ "w": wd, "h": ht, "rgba": px }));
            }
        }
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
        out
    })
    .await
    .ok()
    .flatten()
}

/// Programs with a visible window, to pick a game from (like Discord's "Add it!").
/// One entry per exe: `{ path, exe, title }`, sorted by window title.
#[tauri::command(async)]
fn running_apps() -> Vec<Value> {
    let mut windows: Vec<(u32, String)> = Vec::new();
    // SAFETY: `EnumWindows` calls the function only before it returns, and that one casts the pointer back to the same
    // `Vec`.
    unsafe { EnumWindows(Some(collect_window), &mut windows as *mut _ as LPARAM) };
    let own = std::process::id();
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<Value> = windows
        .into_iter()
        .filter(|(pid, _)| *pid != own)
        .filter_map(|(pid, title)| {
            let path = exe_path(pid)?;
            let exe = path.rsplit('\\').next().unwrap_or(&path).to_string();
            let lower = exe.to_lowercase();
            if ["explorer.exe", "clipshare.exe", "clipshare-ui.exe", "clipshare-next.exe", "clipshare-next-ui.exe", "clipshare-capture.exe", "applicationframehost.exe", "textinputhost.exe"].contains(&lower.as_str())
                || !seen.insert(path.to_lowercase())
            {
                return None;
            }
            Some(json!({ "path": path, "exe": exe, "title": title }))
        })
        .collect();
    out.sort_by_key(|v| v["title"].as_str().unwrap_or("").to_lowercase());
    out
}

/// Allow the webview to load clips from a folder (video previews and the editor).
/// The window plays clips straight from disk (asset protocol). The scope lives only as long as
/// the window, so every folder that holds a queued clip (or its own thumbnail image) is allowed
/// again on each start: clips from an older clip folder or added by hand keep playing.
fn allow_clip_folders(app: &tauri::AppHandle, cfg: &Value, queue: &Value) {
    use std::sync::Mutex;
    static DONE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let mut done = DONE.lock().unwrap();
    let folders = cfg["library"].as_array().into_iter().flatten().chain([&cfg["source"]]).filter_map(|s| s["folder"].as_str());
    for dir in folders.map(PathBuf::from) {
        if !done.contains(&dir) {
            let _ = app.asset_protocol_scope().allow_directory(&dir, true);
            done.push(dir);
        }
    }
    for c in queue["clips"].as_array().into_iter().flatten() {
        for p in [c["path"].as_str(), c["thumb"]["Image"].as_str()].into_iter().flatten() {
            if let Some(dir) = std::path::Path::new(p).parent().map(PathBuf::from) {
                if !done.contains(&dir) {
                    let _ = app.asset_protocol_scope().allow_directory(&dir, false);
                    done.push(dir);
                }
            }
        }
    }
}

#[tauri::command]
fn allow_folder(app: tauri::AppHandle, folder: String) {
    let _ = app.asset_protocol_scope().allow_directory(folder, true);
}

// ---------- start with Windows (HKCU Run) ----------

fn autostart_enabled() -> bool {
    let key = w(RUN_KEY);
    let val = w(RUN_VALUE);
    let mut size: u32 = 0;
    // SAFETY: the texts end with zero. Without a buffer only the size is asked for.
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) == 0
            && !turned_off_in_windows()
    }
}

/// Windows then does not start it, though the value in `Run` is there. An odd first byte means off.
fn turned_off_in_windows() -> bool {
    let (key, val) = (w(RUN_OFF_KEY), w(RUN_VALUE));
    let mut data = [0u8; 64];
    let mut size = data.len() as u32;
    // SAFETY: the texts end with zero, and `size` is the size of `data` in bytes.
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_BINARY, std::ptr::null_mut(), data.as_mut_ptr() as *mut _, &mut size) == 0
            && data[0] & 1 == 1
    }
}

#[tauri::command]
fn set_autostart(enabled: bool) -> Result<(), String> {
    let key = w(RUN_KEY);
    let val = w(RUN_VALUE);
    // SAFETY: the texts end with zero and live through the calls, and the length is that of `data` in bytes.
    unsafe {
        if enabled {
            let exe = daemon_exe().ok_or(t("app.exeNotFound"))?;
            let data = w(&format!("\"{}\" --autostart", exe.display())); // as the daemon writes it
            let r = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                val.as_ptr(),
                REG_SZ,
                data.as_ptr() as *const _,
                (data.len() * 2) as u32,
            );
            if r != 0 {
                return Err(t("app.couldNotTurnStart").into());
            }
            if turned_off_in_windows() {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, w(RUN_OFF_KEY).as_ptr(), val.as_ptr());
            }
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr());
        }
    }
    Ok(())
}

/// Only one window: a second start (tray click while the window is open)
/// brings the running window to the front and exits.
fn already_running() -> bool {
    let name = w("Local\\ClipshareNextUI");
    // The mutex lives as long as this process; Windows frees it on exit.
    // SAFETY: the name ends with zero and lives through the call. The handle is closed at most once.
    let first = || unsafe {
        let m = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        let first = !m.is_null() && GetLastError() != ERROR_ALREADY_EXISTS;
        if !first && !m.is_null() {
            CloseHandle(m);
        }
        first
    };
    // Started instead of a window that stayed empty: that one is just closing.
    for _ in 0..if alive::is_again() { 100 } else { 1 } {
        if first() {
            return false;
        }
        if alive::is_again() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let mut windows: Vec<(u32, String)> = Vec::new();
    // SAFETY: `EnumWindows` calls the function only before it returns, and that one casts the pointer back to the same
    // `Vec`.
    unsafe { EnumWindows(Some(collect_window), &mut windows as *mut _ as LPARAM) };
    let own = std::process::id();
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: `EnumWindows` calls the function only before it returns, and that one casts the pointer back to the same
    // `Vec`.
    unsafe { EnumWindows(Some(collect_hwnd), &mut handles as *mut _ as LPARAM) };
    for hwnd in handles {
        let mut pid = 0u32;
        // SAFETY: `pid` is a valid place for the result; when the window is gone, it stays zero.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        let ours = pid != own
            && windows.iter().any(|(p, title)| *p == pid && title == "Clipshare Client")
            && exe_path(pid).is_some_and(|e| e.to_lowercase().ends_with("clipshare-next-ui.exe"));
        if ours {
            // SAFETY: no pointers are passed, and when the window is gone, the calls only fail.
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
            break;
        }
    }
    true
}

unsafe extern "system" fn collect_hwnd(hwnd: HWND, list: LPARAM) -> BOOL {
    let list = &mut *(list as *mut Vec<HWND>);
    if IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
        list.push(hwnd);
    }
    1
}

/// Windows "Open" dialog. `kind` = "video" (several mp4/webm), "image" (one thumbnail) or "sound" (one own sound).
#[tauri::command]
async fn pick_files(window: tauri::WebviewWindow, kind: String) -> Result<Vec<String>, String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    tauri::async_runtime::spawn_blocking(move || {
        // A fresh thread: the dialog wants its own COM apartment.
        std::thread::spawn(move || open_dialog(owner, &kind)).join().unwrap_or_default()
    })
    .await
    .map_err(|e| e.to_string())
}

/// Windows folder picker for the clip folder. `None` = cancelled.
#[tauri::command]
async fn pick_folder(window: tauri::WebviewWindow, start: Option<String>) -> Option<String> {
    let start = start.map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(videos_dir);
    tauri::async_runtime::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title(t("app.chooseClipFolder"))
            .set_directory(start)
            .set_parent(&window)
            .pick_folder()
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten()
}

/// Tags from the Discord bot for a clip, like the web's "Tagy z Discordu" button
/// (API.md 20.3). `start`/`end` are ISO times with zone; the author is this user.
#[tauri::command]
async fn autotag(api: Option<String>, start: String, end: String) -> Result<Value, String> {
    let uid = my_uid(&api)?;
    tauri::async_runtime::spawn_blocking(move || {
        api_call(&api, "POST", "/api/autotag", Some(json!({ "discord_uid": uid, "start": start, "end": end }))).map(|v| v["tags"].clone())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn open_dialog(owner: isize, kind: &str) -> Vec<String> {
    let image = kind == "image";
    let filter = if kind == "sound" {
        w(&format!("{} (wav, mp3, ogg, m4a, mp4)\0*.wav;*.mp3;*.ogg;*.m4a;*.wma;*.mp4;*.mov;*.mkv;*.webm;*.avi\0", t("app.sounds")))
    } else if image {
        w(&format!("{} (jpg, png, webp, gif)\0*.jpg;*.jpeg;*.png;*.webp;*.gif\0", t("app.images")))
    } else {
        w(&format!("{} (mp4, webm)\0*.mp4;*.webm\0", t("app.videos")))
    };
    let title = w(if kind == "sound" { t("app.chooseSound") } else if image { t("app.chooseThumbnailImage") } else { t("app.chooseClipsUpload") });
    let mut buf = vec![0u16; 32 * 1024];
    // SAFETY: zeros are a valid OPENFILENAMEW, and its size is filled in. The texts end with zero, `nMaxFile` is the
    // size of `buf`, and all live until the dialog is closed. This thread is a new one, only for the dialog.
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner as HWND;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | if image { 0 } else { OFN_ALLOWMULTISELECT };
        let ok = GetOpenFileNameW(&mut ofn) != 0;
        CoUninitialize();
        if !ok {
            return Vec::new();
        }
    }
    // One file: "C:\dir\a.mp4\0\0". Several: "C:\dir\0a.mp4\0b.mp4\0\0".
    let parts: Vec<String> = buf
        .split(|c| *c == 0)
        .take_while(|p| !p.is_empty())
        .map(String::from_utf16_lossy)
        .collect();
    match parts.as_slice() {
        [] => Vec::new(),
        [one] => vec![one.clone()],
        [dir, files @ ..] => files.iter().map(|f| format!("{}\\{f}", dir.trim_end_matches('\\'))).collect(),
    }
}

/// What the tray wants to see (`--view=`), handed over in a file: the window may already be open, in another process.
fn view_file() -> PathBuf {
    data_dir().join("view.txt")
}

fn ask_view() {
    let _ = match std::env::args().find_map(|a| a.strip_prefix("--view=").map(String::from)) {
        Some(v) => std::fs::write(view_file(), v),
        None => std::fs::remove_file(view_file()),
    };
}

/// Only once: after that the user goes wherever they want.
fn take_view() -> Option<String> {
    let v = std::fs::read_to_string(view_file()).ok()?;
    let _ = std::fs::remove_file(view_file());
    Some(v)
}

fn main() {
    ask_view();
    if already_running() {
        return;
    }
    std::thread::spawn(copy::forget_old);
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_state,
            lang,
            play_sound,
            sound_length,
            sound_cut,
            key_free,
            recorder_probe,
            levels,
            library,
            older_clips,
            wall_clips,
            clip_info,
            open_party,
            own_sound,
            open_web,
            daemon,
            list_tags,
            create_tag,
            discord_members,
            tag_link,
            tag_unlink,
            update_tag,
            delete_tag,
            discord_games,
            save_uploaded,
            share_link, delete_uploaded, open_repo, open_microphone_settings,
            check_server,
            open_logs,
            allow_folder,
            running_apps,
            set_autostart,
            pick_files,
            current_game,
            exe_icon,
            pick_folder,
            autotag,
            remote_clips,
            set_fullscreen,
            set_language,
            reveal_clip,
            update::update_check,
            update::update_install,
            copy::copy_clip,
            copy::copy_stop,
            copy::show_clip,
            copy::show_stop,
            copy::clip_picture,
            copy::clip_sounds,
            copy::split_sounds,
            check_login
        ])
        .setup(|app| {
            alive::watch(app);
            Ok(())
        })
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| alive::log(&format!("cannot start the window: {e}")));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_website_is_opened() {
        for good in ["https://clipshare.example/spa.html", "http://127.0.0.1:5000/spa.html", "http://localhost"] {
            assert!(super::is_web(good), "{good}");
        }
        for bad in ["http://clipshare.example", "file:///C:/Windows/notepad.exe", "calc.exe", "https://a.cz/\" --x", "http://localhost.evil.cz/"] {
            assert!(!super::is_web(bad), "{bad}");
        }
    }

    #[test]
    fn sounds_of_the_same_name_do_not_replace_each_other() {
        let root = std::env::temp_dir().join(format!("clipshare-sounds-{}", std::process::id()));
        let (a, b, dir) = (root.join("a"), root.join("b"), root.join("sounds"));
        [&a, &b, &dir].iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
        std::fs::write(a.join("ping.wav"), "1").unwrap();
        std::fs::write(b.join("ping.wav"), "2").unwrap();
        let keep = |d: &std::path::Path| super::keep_sound(&d.join("ping.wav"), &dir).unwrap();
        assert_eq!([keep(&a), keep(&b), keep(&a), keep(&b)], ["ping.wav", "ping (2).wav", "ping.wav", "ping (2).wav"]);
        std::fs::remove_file(a.join("ping.wav")).unwrap();
        assert_eq!(std::fs::read(dir.join("ping.wav")).unwrap(), b"1", "the original is gone, the copy stays");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_desktop_is_not_on_the_wall() {
        let of = |p: &str| super::of_desktop(std::path::Path::new(p));
        assert!(of(r"C:\v\Desktop\Desktop 2026.12.14 - 22.34.50.03.DVR.mp4"));
        assert!(of(r"C:\v\Clipshare\Clipshare 2026.12.19 - 12.40.53.651.mp4"));
        assert!(!of(r"C:\v\Clipshare\Valorant\Valorant 2026.12.19 - 12.40.53.651.mp4"));
    }

    #[test]
    fn the_wall_takes_games_in_turns() {
        let clip = |t: f64, p: &str| (t, std::path::PathBuf::from(p), 1);
        let all = vec![clip(9.0, r"C:\v\CS\3.mp4"), clip(8.0, r"C:\v\CS\2.mp4"), clip(7.0, r"C:\v\GTA\1.mp4"), clip(6.0, r"C:\v\CS\1.mp4")];
        let times: Vec<f64> = super::in_turns(all, 3).iter().map(|c| c.0).collect();
        assert_eq!(times, [9.0, 7.0, 8.0]);
    }

    /// The later one would silently replace the first ("0×" for the bitrate).
    #[test]
    fn no_function_of_the_window_twice() {
        let mut seen = std::collections::HashSet::new();
        for line in include_str!("../web/index.html").lines() {
            if let Some(name) = line.strip_prefix("  function ").and_then(|l| l.split('(').next()) {
                assert!(seen.insert(name), "{name}");
            }
        }
        assert!(seen.len() > 100);
    }

    #[test]
    fn the_codes_of_the_server_are_sentences() {
        let said = |code: &str| refused(409, Some(json!({ "error": code })));
        for (code, key) in [("tag_exists", "server.tag_exists"), ("link_conflict", "server.link_conflict"), ("invalid_range", "app.clipHasInvalidLength")] {
            assert_eq!(said(code), Refused { code: code.into(), text: t(key).into() });
            assert!(t(key).contains(' '), "{key} has no text");
        }
        assert_eq!(said("Tag už existuje.").text, "Tag už existuje.", "an older server");
        assert!(said("brand_new").text.ends_with(" 409 (brand_new)."), "a code nobody knows yet");
        assert!(refused(502, None).text.ends_with(" 502."), "not JSON (Cloudflare)");
    }

    /// A picture that is used and is not there stops the whole list it belongs to (the tags of a clip did not redraw).
    #[test]
    fn every_picture_of_the_window_is_there() {
        let page = include_str!("../web/index.html");
        let mut used = 0;
        for (i, _) in page.match_indices("ICON_") {
            let name = page[i..].split(|c: char| !c.is_ascii_uppercase() && c != '_').next().unwrap();
            assert!(page.contains(&format!("var {name} = '")), "{name}");
            used += 1;
        }
        for part in page.split("ico('").skip(1) {
            let name = part.split('\'').next().unwrap();
            assert!(page.contains(&format!("\n    {name}: '<")), "{name}");
            used += 1;
        }
        assert!(used > 50, "{used}");
    }

    #[test]
    fn website_from_api_address() {
        assert_eq!(web_origin("https://api.example.org"), "https://example.org");
        assert_eq!(web_origin("https://api.example.org/"), "https://example.org");
        assert_eq!(web_origin("https://clips.example.org"), "https://clips.example.org");
        assert_eq!(web_origin("http://127.0.0.1:5000"), "http://127.0.0.1:5000");
    }
}
