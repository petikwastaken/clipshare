//! New version of the client: the releases of the repository on GitHub. The window asks when it opens (at most every
//! few hours), the background process never does. Nothing is downloaded until the user clicks.
//!
//! The installer is run only when its SHA-256 is the one GitHub has for it, and only from this repository.

use std::io::Read;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::Emitter;

use crate::{data_dir, t};

const API: &str = "https://api.github.com";
const FILES: &str = "https://github.com/petikwastaken/clipshare/releases/download/";
const REPO: &str = "petikwastaken/clipshare";
/// The installer has about 30 MB.
const MAX: u64 = 300 * 1024 * 1024;

#[derive(Debug, PartialEq)]
struct Release {
    version: String,
    url: String,
    size: u64,
    sha256: String,
}

fn agent() -> ureq::Agent {
    // No limit for the whole download: a slow line may take minutes.
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .user_agent(concat!("clipshare-client-ui/", env!("CARGO_PKG_VERSION")))
        .build()
}

fn parts(version: &str) -> Option<[u32; 3]> {
    let mut n = version.split('.').map(|p| p.parse::<u32>().ok());
    let v = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(v)
}

/// The newest release with an installer that is newer than `now`. Releases of the rest of the project (the server, the
/// website) have no such file, so they are passed by.
fn newest(releases: &Value, now: &str) -> Option<Release> {
    let found = releases.as_array()?.iter().filter(|r| r["draft"].as_bool() != Some(true)).flat_map(|r| r["assets"].as_array().into_iter().flatten()).filter_map(|a| {
        let version = a["name"].as_str()?.strip_prefix("Clipshare-")?.strip_suffix("-setup.exe")?;
        let sha256 = a["digest"].as_str()?.strip_prefix("sha256:").filter(|h| h.len() == 64)?.to_lowercase();
        let url = a["browser_download_url"].as_str().filter(|u| u.starts_with(FILES))?;
        Some((parts(version)?, Release { version: version.into(), url: url.into(), size: a["size"].as_u64().filter(|s| *s <= MAX)?, sha256 }))
    });
    let (version, release) = found.max_by_key(|(v, _)| *v)?;
    (version > parts(now)?).then_some(release)
}

fn look() -> Result<Option<Release>, String> {
    let get = agent().get(&format!("{API}/repos/{REPO}/releases?per_page=30")).set("Accept", "application/vnd.github+json");
    match get.call() {
        Ok(r) => Ok(newest(&r.into_json().map_err(|e| e.to_string())?, env!("CARGO_PKG_VERSION"))),
        // No releases to see.
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// `{ version, size }` of a newer version, or null.
#[tauri::command]
pub async fn update_check() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| Ok(look()?.map_or(Value::Null, |r| json!({ "version": r.version, "size": r.size })))).await.map_err(|e| e.to_string())?
}

/// Downloads the installer (`update` events with the percent) and runs it. It closes the client, replaces it and opens
/// the window again.
#[tauri::command]
pub async fn update_install(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let fail = |e: String| format!("{} ({e})", t("update.failed"));
        let r = look().map_err(fail)?.ok_or_else(|| t("update.none").to_string())?;
        let mut body = agent().get(&r.url).call().map_err(|e| fail(e.to_string()))?.into_reader().take(r.size + 1);
        let mut data = Vec::with_capacity(r.size as usize);
        let (mut chunk, mut told) = (vec![0u8; 256 * 1024], 0);
        loop {
            let n = body.read(&mut chunk).map_err(|e| fail(e.to_string()))?;
            if n == 0 {
                break;
            }
            data.extend_from_slice(&chunk[..n]);
            let pct = data.len() as u64 * 100 / r.size.max(1);
            if pct != told {
                told = pct;
                let _ = app.emit("update", pct);
            }
        }
        if data.len() as u64 != r.size || sha256(&data) != r.sha256 {
            return Err(t("update.damaged").to_string());
        }
        let dir = data_dir().join("update");
        std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
        // Installers of the versions before.
        std::fs::read_dir(&dir).into_iter().flatten().flatten().for_each(|f| drop(std::fs::remove_file(f.path())));
        let exe = dir.join(format!("Clipshare-{}-setup.exe", r.version));
        std::fs::write(&exe, &data).map_err(|e| fail(e.to_string()))?;
        std::process::Command::new(&exe).args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SHOW=1"]).spawn().map(|_| ()).map_err(|e| fail(e.to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn sha256(data: &[u8]) -> String {
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    // SAFETY: both buffers have the lengths that are passed, and a SHA-256 is always 32 bytes.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    if status != 0 {
        return String::new();
    }
    out.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str, url: &str, digest: Value) -> Value {
        json!({ "name": name, "browser_download_url": url, "size": 5, "digest": digest })
    }

    #[test]
    fn newest_installer_is_found() {
        let good = json!(format!("sha256:{}", "A".repeat(64)));
        let of = |v: &str| asset(&format!("Clipshare-{v}-setup.exe"), &format!("{FILES}v{v}/Clipshare-{v}-setup.exe"), good.clone());
        let list = json!([
            { "draft": true, "assets": [of("9.0.0")] },
            { "assets": [of("0.9.0"), asset("Clipshare-0.9.0-windows.zip", "x", good.clone())] },
            { "assets": [of("0.10.0")] },
            { "assets": [asset("Clipshare-2.0.0-setup.exe", "https://example.com/Clipshare-2.0.0-setup.exe", good.clone())] },
            { "assets": [asset("Clipshare-3.0.0-setup.exe", &format!("{FILES}a"), Value::Null)] },
            { "assets": [] },
        ]);
        let r = newest(&list, "0.2.0").unwrap();
        assert_eq!((r.version.as_str(), r.sha256.as_str()), ("0.10.0", "a".repeat(64).as_str()));
        assert_eq!(newest(&list, "0.10.0"), None, "the same version");
        assert_eq!(newest(&json!({ "message": "Not Found" }), "0.2.0"), None);
    }

    #[test]
    fn checksum() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
