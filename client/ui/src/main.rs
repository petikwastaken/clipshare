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
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SendMessageW,
    SW_SHOWNORMAL, WM_COPYDATA,
};

const DAEMON_CLASS: &str = "ClipshareDaemonWindow";
const DEFAULT_API: &str = "https://api.clipshare.tech";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Clipshare";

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
    read_json(env_dir("APPDATA").join("Clipshare").join("config.json")).unwrap_or_else(|| json!({}))
}

fn api_base() -> String {
    config()["api_base"].as_str().unwrap_or(DEFAULT_API).trim_end_matches('/').to_string()
}

fn token(api: &str) -> Option<String> {
    let t = w(&format!("Clipshare:{api}"));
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
    std::env::current_exe().ok()?.parent().map(|d| d.join("clipshare.exe"))
}

fn daemon_running() -> bool {
    let class = w(DAEMON_CLASS);
    unsafe { !FindWindowW(class.as_ptr(), std::ptr::null()).is_null() }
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
    let tok = token(&base).ok_or("Klient není spárovaný.")?;
    let req = agent().request(method, &format!("{base}{path}")).set("Authorization", &format!("Bearer {tok}"));
    let resp = match body {
        Some(b) => req.send_json(b),
        None => req.call(),
    };
    match resp {
        Ok(r) => r.into_json::<Value>().map_err(|e| format!("Neplatná odpověď serveru ({e}).")),
        Err(ureq::Error::Status(401, _)) => Err("Server klienta odmítl. Spáruj ho znovu.".into()),
        Err(ureq::Error::Status(code, r)) => {
            let msg = r.into_json::<Value>().ok().and_then(|v| v["error"].as_str().map(String::from));
            Err(msg.unwrap_or_else(|| format!("Server vrátil chybu {code}.")))
        }
        Err(e) => Err(format!("Nepodařilo se spojit se serverem ({e}).")),
    }
}

// ---------- commands ----------

#[tauri::command]
fn get_state() -> Value {
    let cfg = config();
    let base = api_base();
    let queue = read_json(env_dir("LOCALAPPDATA").join("Clipshare").join("queue.json")).unwrap_or_else(|| json!({ "clips": [] }));
    let videos = env_dir("USERPROFILE").join("Videos");
    let candidates: Vec<Value> = [
        ("Nvidia", "NVIDIA ShadowPlay", videos.clone()),
        ("Medal", "Medal.tv", videos.join("Medal").join("Clips")),
        ("SteelSeries", "SteelSeries Moments", videos.join("SteelSeries Moments")),
    ]
    .into_iter()
    .map(|(kind, name, folder)| json!({ "kind": kind, "name": name, "folder": folder, "exists": folder.is_dir() }))
    .collect();
    json!({
        "queue": queue,
        "config": cfg,
        "paired": token(&base).is_some(),
        "daemon": daemon_running(),
        "candidates": candidates,
        "view": std::env::args().find_map(|a| a.strip_prefix("--view=").map(String::from)),
        "autostart": autostart_enabled(),
        // Working AV1 encoders the daemon detected (null = not probed yet).
        "encoders": read_json(env_dir("LOCALAPPDATA").join("Clipshare").join("encoders.json")),
    })
}

/// Send a JSON command to the daemon (see daemon `on_ui_command`).
#[tauri::command]
fn daemon(cmd: Value) -> Result<(), String> {
    ensure_daemon();
    let class = w(DAEMON_CLASS);
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if hwnd.is_null() {
        return Err("Clipshare na pozadí neběží.".into());
    }
    let bytes = cmd.to_string().into_bytes();
    let cds = COPYDATASTRUCT { dwData: 2, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as *mut _ };
    unsafe {
        SendMessageW(hwnd, WM_COPYDATA, 0, &cds as *const _ as isize);
    }
    Ok(())
}

#[tauri::command]
async fn list_tags() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| api_call("GET", "/api/tags", None)).await.map_err(|e| e.to_string())?
}

/// New tags are gray; the user recolors them on the web (docs/api-spec.md 5.4).
#[tauri::command]
async fn create_tag(label: String) -> Result<Value, String> {
    let label: String = label.trim().chars().take(32).collect();
    tauri::async_runtime::spawn_blocking(move || {
        api_call(
            "POST",
            "/api/tags",
            Some(json!({ "label": label, "category": "other", "text_color": "#ffffff", "background_color": "#4a4a55" })),
        )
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
        v["share_url"].as_str().map(String::from).ok_or_else(|| "Server nevrátil odkaz.".into())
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
            return Err("Adresa musí začínat https://".to_string());
        }
        let resp = agent()
            .get(&format!("{}/health", url.trim_end_matches('/')))
            .call()
            .map_err(|_| "Na téhle adrese Clipshare neběží.".to_string())?;
        let v: Value = resp.into_json().map_err(|_| "Na téhle adrese Clipshare neběží.".to_string())?;
        if v["status"] == "ok" { Ok(()) } else { Err("Server Clipshare teď nefunguje.".to_string()) }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_logs() {
    shell_open(&env_dir("LOCALAPPDATA").join("Clipshare").join("logs").to_string_lossy());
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
            if ["explorer.exe", "clipshare.exe", "clipshare-ui.exe", "applicationframehost.exe", "textinputhost.exe"].contains(&lower.as_str())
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
            let exe = daemon_exe().ok_or("Nenašel jsem clipshare.exe.")?;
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
                return Err("Nepodařilo se zapnout spouštění s Windows.".into());
            }
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr());
        }
    }
    Ok(())
}

fn main() {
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
            daemon,
            list_tags,
            create_tag,
            save_uploaded,
            share_link,
            check_server,
            open_logs,
            allow_folder,
            running_apps,
            set_autostart
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the Clipshare window");
}
