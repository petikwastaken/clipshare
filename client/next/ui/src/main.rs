//! Clipshare window. Started by the daemon from the tray and exits when closed.
//!
//! It reads the daemon's queue.json and config.json and sends every change to
//! the daemon as a JSON command (WM_COPYDATA), so the daemon stays the only
//! writer. Calls to the backend for already uploaded clips (edit, tags, share)
//! are made here in Rust, because the backend's CORS does not allow the
//! webview's origin.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::Manager;
use windows_sys::Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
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
    DestroyIcon, EnumWindows, FindWindowW, GetForegroundWindow, GetIconInfo, ICONINFO, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SendMessageW,
    SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOWNORMAL, WM_COPYDATA,
};

const DAEMON_CLASS: &str = "ClipshareNextDaemonWindow";
/// Server address of a new install, from `client/server.txt` (shared with the daemon).
const DEFAULT_API: &str = include_str!("../../../server.txt");
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Clipshare Next";

/// English unless Windows is in Czech or Slovak (same rule as the daemon's `util::en`).
fn en() -> bool {
    static EN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *EN.get_or_init(|| {
        let primary = unsafe { GetUserDefaultUILanguage() } & 0x3ff;
        primary != 0x05 && primary != 0x1b // LANG_CZECH, LANG_SLOVAK
    })
}

/// Text in the system language: Czech, else English.
const LANG_CS: &str = include_str!("../../lang/cs.json");
const LANG_EN: &str = include_str!("../../lang/en.json");

/// All texts of both languages for the page (`tx` in index.html): one place for every text.
#[tauri::command]
fn lang() -> Value {
    serde_json::json!({
        "cs": serde_json::from_str::<Value>(LANG_CS).unwrap_or_default(),
        "en": serde_json::from_str::<Value>(LANG_EN).unwrap_or_default(),
    })
}

/// Text by key from `client/lang/cs.json` / `en.json` (one file per language for the whole client).
fn t(key: &'static str) -> &'static str {
    static PACK: std::sync::OnceLock<std::collections::HashMap<String, String>> = std::sync::OnceLock::new();
    let pack = PACK.get_or_init(|| {
        let all: std::collections::HashMap<String, Value> = serde_json::from_str(if en() { LANG_EN } else { LANG_CS }).unwrap_or_default();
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

fn read_json(path: PathBuf) -> Option<Value> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

fn config() -> Value {
    read_json(env_dir("APPDATA").join("Clipshare Next").join("config.json")).unwrap_or_else(|| json!({}))
}

fn api_base() -> String {
    config()["api_base"].as_str().unwrap_or(DEFAULT_API.trim()).trim_end_matches('/').to_string()
}

fn token(api: &str) -> Option<String> {
    let t = w(&format!("Clipshare Next:{api}"));
    unsafe {
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        if CredReadW(t.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 || cred.is_null() {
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

/// An own sound after a saved clip: at most 5 s (docs/recorder.md part 4). The recorder checks it the same way
/// it will load it; a good one is copied to `sounds\`, so moving or deleting the original does not break it.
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
        let src = PathBuf::from(&path);
        let name = src.file_name().ok_or_else(|| t("settings.soundUnreadable").to_string())?;
        let dir = env_dir("LOCALAPPDATA").join("Clipshare Next").join("sounds");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let dest = dir.join(name);
        if dest != src {
            std::fs::copy(&src, &dest).map_err(|e| e.to_string())?;
        }
        Ok(json!({ "path": dest, "name": name.to_string_lossy(), "ms": v["ms"] }))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn daemon_running() -> bool {
    let class = w(DAEMON_CLASS);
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

/// Privacy policy or terms of use on the website (frontend/privacy.html, terms.html).
#[tauri::command]
fn open_web(page: String) -> Result<(), String> {
    let file = match page.as_str() {
        "privacy" => "privacy.html",
        "terms" => "terms.html",
        _ => return Err(t("app.invalidLinkKind").into()),
    };
    let cfg = config();
    let api = cfg["api_base"].as_str().filter(|s| !s.is_empty()).unwrap_or(DEFAULT_API.trim());
    shell_open(&format!("{}/{file}", web_origin(api)));
    Ok(())
}

fn shell_open(target: &str) {
    let t = w(target);
    let op = w("open");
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

fn api_call(method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let base = api_base();
    let tok = token(&base).ok_or(t("app.areNotSigned"))?;
    let req = agent().request(method, &format!("{base}{path}")).set("Cookie", &format!("relace={tok}"));
    let resp = match body {
        Some(b) => req.send_json(b),
        None => req.call(),
    };
    match resp {
        Ok(r) => r.into_json::<Value>().map_err(|e| format!("{} ({e}).", t("app.invalidServerResponse"))),
        Err(ureq::Error::Status(401, _)) => {
            // Session expired: the daemon forgets the key, the window then shows the sign-in.
            let _ = daemon(json!({ "cmd": "expired" }));
            Err(t("app.signExpiredSignAgain").into())
        }
        Err(ureq::Error::Status(code, r)) => {
            let msg = r.into_json::<Value>().ok().and_then(|v| v["error"].as_str().map(String::from));
            Err(msg.unwrap_or_else(|| format!("{} {code}.", t("app.serverReturnedError"))))
        }
        Err(e) => Err(format!("{} ({e}).", t("app.cannotReachServer"))),
    }
}

// ---------- commands ----------

#[tauri::command]
fn get_state(app: tauri::AppHandle) -> Value {
    let cfg = config();
    let base = api_base();
    let queue = read_json(env_dir("LOCALAPPDATA").join("Clipshare Next").join("queue.json")).unwrap_or_else(|| json!({ "clips": [] }));
    allow_clip_folders(&app, &queue);
    // Same folders as the daemon's detect.rs (first existing one per program); logos are bundled in web/img.
    let videos = env_dir("USERPROFILE").join("Videos");
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let first = |l: Vec<PathBuf>| l.iter().find(|p| p.exists()).cloned().unwrap_or_else(|| l[0].clone());
    let mut candidates: Vec<Value> = vec![
        // The own recorder: always there, it makes its own folder.
        json!({ "kind": "Clipshare", "name": "Clipshare", "folder": videos.join("Clipshare"), "exists": capture_exe().is_some_and(|p| p.exists()) }),
    ];
    candidates.extend([
        ("Nvidia", "NVIDIA ShadowPlay", vec![videos.clone()]),
        ("Medal", "Medal.tv", vec![PathBuf::from(format!(r"{drive}\Medal\Clips")), videos.join(r"Medal\Clips")]),
        ("SteelSeries", "SteelSeries Moments", vec![videos.join("Clips"), videos.join("SteelSeries Moments")]),
        ("Amd", "AMD Adrenalin", vec![videos.join("Radeon ReLive")]),
    ]
    .into_iter()
    .map(|(kind, name, folders)| {
        let folder = first(folders);
        json!({ "kind": kind, "name": name, "folder": folder, "exists": folder.is_dir() })
    }));
    json!({
        "queue": queue,
        "config": cfg,
        "default_api": DEFAULT_API.trim(),
        "paired": token(&base).is_some(),
        "daemon": daemon_running(),
        "candidates": candidates,
        "view": std::env::args().find_map(|a| a.strip_prefix("--view=").map(String::from)),
        "autostart": autostart_enabled(),
        "lang": if en() { "en" } else { "cs" },
        "version": env!("CARGO_PKG_VERSION"),
        // Working AV1 encoders the daemon detected (null = not probed yet).
        "encoders": read_json(env_dir("LOCALAPPDATA").join("Clipshare Next").join("encoders.json")),
        // What the own recorder does now (the daemon writes it on every change).
        "recorder": read_json(env_dir("LOCALAPPDATA").join("Clipshare Next").join("recorder.json")),
        "sounds_dir": env_dir("LOCALAPPDATA").join("Clipshare Next").join("sounds"),
    })
}

/// Send a JSON command to the daemon (see daemon `on_ui_command`).
#[tauri::command]
fn daemon(cmd: Value) -> Result<(), String> {
    ensure_daemon();
    let class = w(DAEMON_CLASS);
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if hwnd.is_null() {
        return Err(t("app.notRunningBackground").into());
    }
    let bytes = cmd.to_string().into_bytes();
    let cds = COPYDATASTRUCT { dwData: 2, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as *mut _ };
    unsafe {
        SendMessageW(hwnd, WM_COPYDATA, 0, &cds as *const _ as isize);
    }
    Ok(())
}

/// Is the session still valid? Called when the window opens (24 h after its last use it expires).
#[tauri::command]
async fn check_login() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| api_call("GET", "/api/me", None).map(|_| ())).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_tags() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| api_call("GET", "/api/tags", None)).await.map_err(|e| e.to_string())?
}

/// Members of the Discord server (the bot sends them to the backend), for linking a people tag (API.md 10.x).
#[tauri::command]
async fn discord_members() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| api_call("GET", "/api/discord/members", None)).await.map_err(|e| e.to_string())?
}

/// Link a tag with a Discord member (`user`), a game (`game`, Discord app ID) or a game name (`game_name`).
/// `force` like the web: a thing linked to another tag moves here (the window warned about it).
#[tauri::command]
async fn tag_link(tag_id: i64, kind: String, external_id: String) -> Result<Value, String> {
    if !matches!(kind.as_str(), "user" | "game" | "game_name") {
        return Err(t("app.invalidLinkKind").into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        api_call("POST", "/api/tag/link", Some(json!({ "tag_id": tag_id, "kind": kind, "external_id": external_id, "force": true })))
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
        let text = std::fs::read_to_string(env_dir("LOCALAPPDATA").join("Clipshare Next").join("games-ids.txt")).unwrap_or_default();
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
async fn remote_clips(ids: Vec<String>, since: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let uid = config()["discord_uid"].as_str().map(String::from).ok_or(t("app.areNotSigned"))?;
        let mut out = serde_json::Map::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let mut path = format!("/api/clips/search?owners={uid}&uploaded_from={}&sort=uploaded&count=32", query_escape(&since));
            if let Some(c) = &cursor {
                path += &format!("&cursor={}", query_escape(c));
            }
            let v = api_call("GET", &path, None)?;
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
        let base = api_base();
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

/// Open the clip in the system's default media player.
#[tauri::command]
fn open_clip(path: String) -> Result<(), String> {
    let p = clip_file(&path)?;
    shell_open(&p.to_string_lossy());
    Ok(())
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

/// New tag, same fields as the web's tag dialog (category, colors; API.md tags).
#[tauri::command]
async fn create_tag(label: String, category: String, background_color: String, text_color: String) -> Result<Value, String> {
    let label: String = label.trim().chars().take(32).collect();
    if label.is_empty() {
        return Err(t("app.tagNeedsName").into());
    }
    if !TAG_CATEGORIES.contains(&category.as_str()) || !is_hex_color(&background_color) || !is_hex_color(&text_color) {
        return Err(t("app.invalidTagCategoryColor").into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        api_call(
            "POST",
            "/api/tags",
            Some(json!({ "label": label, "category": category, "text_color": text_color, "background_color": background_color })),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Edit a tag: all fields, like the web's tag dialog (API.md 10.4). Changing the category drops links of the old kind.
#[tauri::command]
async fn update_tag(id: i64, label: String, category: String, background_color: String, text_color: String) -> Result<Value, String> {
    let label: String = label.trim().chars().take(32).collect();
    if label.is_empty() {
        return Err(t("app.tagNeedsName").into());
    }
    if !TAG_CATEGORIES.contains(&category.as_str()) || !is_hex_color(&background_color) || !is_hex_color(&text_color) {
        return Err(t("app.invalidTagCategoryColor").into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        api_call(
            "PUT",
            &format!("/api/tag?t={id}"),
            Some(json!({ "label": label, "category": category, "text_color": text_color, "background_color": background_color })),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Delete a tag everywhere: from all clips and its Discord links (API.md 10.5).
#[tauri::command]
async fn delete_tag(id: i64) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || api_call("DELETE", &format!("/api/tag?t={id}"), None)).await.map_err(|e| e.to_string())?
}

/// Remove one Discord link of a tag (`id` from `links[].id`). Already gone = fine.
#[tauri::command]
async fn tag_unlink(id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || match api_call("DELETE", &format!("/api/tag/link?id={id}"), None) {
        Ok(_) => Ok(()),
        Err(e) if e.contains("404") || e.to_lowercase().contains("neexistuje") => Ok(()),
        Err(e) => Err(e),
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
async fn save_uploaded(edit: UploadedEdit) -> Result<(), String> {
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
        api_call("POST", "/api/clip/edit", Some(body))?;
        api_call("POST", "/api/clip/tags", Some(json!({ "public_id": edit.public_id, "tag_ids": edit.tag_ids })))?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn share_link(public_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let v = api_call("POST", "/api/clip/share", Some(json!({ "public_id": public_id })))?;
        v["share_url"].as_str().map(String::from).ok_or_else(|| t("app.serverReturnedNoLink").into())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Is there a Clipshare backend at this address? Checked before saving it.
#[tauri::command]
async fn check_server(url: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let ok_scheme = url.starts_with("https://") || url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost");
        if !ok_scheme {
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
    shell_open(&env_dir("LOCALAPPDATA").join("Clipshare Next").join("logs").to_string_lossy());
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
        name == exe && path.as_ref().map_or(true, |p| p.ends_with(&format!("/{entry}")))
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
        unsafe { EnumWindows(Some(collect_window), &mut titles as *mut _ as LPARAM) };
        // games.txt from the daemon: "<exe pattern>\t<game name>" per line.
        let named: Vec<(String, String)> = std::fs::read_to_string(env_dir("LOCALAPPDATA").join("Clipshare Next").join("games.txt"))
            .map(|s| {
                s.lines()
                    .map(|l| {
                        let (e, n) = l.split_once('\t').unwrap_or((l, ""));
                        (e.to_string(), n.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let list: Vec<String> = named.iter().map(|(e, _)| e.clone()).collect();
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
            json!({ "pid": pid, "path": path, "name": name, "waiting": is_waiting })
        };
        if let Some((pid, exe)) = procs.iter().find(|(p, _)| waiting.contains(p)) {
            return Some(describe(*pid, exe, true));
        }
        let custom: Vec<String> = config()["custom_games"]
            .as_array()
            .map(|a| a.iter().filter_map(|g| g.as_str()).map(|g| g.to_lowercase().replace('\\', "/")).collect())
            .unwrap_or_default();
        let fg = unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
            pid
        };
        let mut found: Vec<&(u32, String)> = procs
            .iter()
            .filter(|(pid, exe)| {
                let hit = |l: &[String]| game_matches(l, exe, None) && game_matches(l, exe, exe_path(*pid).as_deref());
                hit(&custom) || hit(&list)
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
#[tauri::command]
fn running_apps() -> Vec<Value> {
    let mut windows: Vec<(u32, String)> = Vec::new();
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
fn allow_clip_folders(app: &tauri::AppHandle, queue: &Value) {
    use std::sync::Mutex;
    static DONE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let mut done = DONE.lock().unwrap();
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
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) == 0
    }
}

#[tauri::command]
fn set_autostart(enabled: bool) -> Result<(), String> {
    let key = w(RUN_KEY);
    let val = w(RUN_VALUE);
    unsafe {
        if enabled {
            let exe = daemon_exe().ok_or(t("app.exeNotFound"))?;
            let data = w(&format!("\"{}\"", exe.display()));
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
    let first = unsafe { !CreateMutexW(std::ptr::null(), 0, name.as_ptr()).is_null() && GetLastError() != ERROR_ALREADY_EXISTS };
    if first {
        return false;
    }
    let mut windows: Vec<(u32, String)> = Vec::new();
    unsafe { EnumWindows(Some(collect_window), &mut windows as *mut _ as LPARAM) };
    let own = std::process::id();
    let mut handles: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(collect_hwnd), &mut handles as *mut _ as LPARAM) };
    for hwnd in handles {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        let ours = pid != own
            && windows.iter().any(|(p, title)| *p == pid && title == "Clipshare")
            && exe_path(pid).is_some_and(|e| e.to_lowercase().ends_with("clipshare-next-ui.exe"));
        if ours {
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

/// Windows "Open" dialog. `kind` = "video" (several mp4/webm) or "image" (one thumbnail).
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
async fn pick_folder(window: tauri::WebviewWindow) -> Option<String> {
    let start = env_dir("USERPROFILE").join("Videos");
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
async fn autotag(start: String, end: String) -> Result<Value, String> {
    let uid = config()["discord_uid"].as_str().map(String::from).ok_or(t("app.areNotSigned"))?;
    tauri::async_runtime::spawn_blocking(move || {
        api_call("POST", "/api/autotag", Some(json!({ "discord_uid": uid, "start": start, "end": end }))).map(|v| v["tags"].clone())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| match e.as_str() {
        "invalid_time" => t("app.clipHasNoValid").to_string(),
        "invalid_range" => t("app.clipHasInvalidLength").to_string(),
        "invalid_discord_uid" => t("app.clipHasNoValid2").to_string(),
        "autotagging_failed" => t("app.couldNotGetTags").to_string(),
        _ => e,
    })
}

fn open_dialog(owner: isize, kind: &str) -> Vec<String> {
    let image = kind == "image" || kind == "sound";
    let filter = if kind == "sound" {
        w(&format!("{} (wav, mp3, ogg, m4a)\0*.wav;*.mp3;*.ogg;*.m4a;*.wma\0", t("app.sounds")))
    } else if image {
        w(&format!("{} (jpg, png, webp, gif)\0*.jpg;*.jpeg;*.png;*.webp;*.gif\0", t("app.images")))
    } else {
        w(&format!("{} (mp4, webm)\0*.mp4;*.webm\0", t("app.videos")))
    };
    let title = w(if kind == "sound" { t("app.chooseSound") } else if image { t("app.chooseThumbnailImage") } else { t("app.chooseClipsUpload") });
    let mut buf = vec![0u16; 32 * 1024];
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

fn main() {
    if already_running() {
        return;
    }
    tauri::Builder::default()
        .setup(|app| {
            // Clip previews come straight from the clip folder.
            if let Some(folder) = config()["source"]["folder"].as_str() {
                let _ = app.asset_protocol_scope().allow_directory(folder, true);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            lang,
            play_sound,
            key_free,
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
            share_link,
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
            open_clip,
            reveal_clip,
            check_login
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the Clipshare window");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn website_from_api_address() {
        assert_eq!(web_origin("https://api.example.org"), "https://example.org");
        assert_eq!(web_origin("https://api.example.org/"), "https://example.org");
        assert_eq!(web_origin("https://clips.example.org"), "https://clips.example.org");
        assert_eq!(web_origin("http://127.0.0.1:5000"), "http://127.0.0.1:5000");
    }
}
