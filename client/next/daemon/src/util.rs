//! Small helpers: UTF-16 strings, paths, UTC time, logging.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath};

/// Set when auto-upload is paused (or the app reset) while the worker runs:
/// the running conversion is killed and the upload stops after the current piece.
/// The clip goes back to the queue and continues from its last uploaded part.
pub static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn stopping() -> bool {
    STOP.load(std::sync::atomic::Ordering::Relaxed)
}

/// Null-terminated UTF-16 for Win32 calls.
pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copy a string into a fixed UTF-16 buffer, truncating and null-terminating.
pub fn copy_w(dst: &mut [u16], s: &str) {
    let mut i = 0;
    for c in s.encode_utf16() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = c;
        i += 1;
    }
    if i < dst.len() {
        dst[i] = 0;
    }
}

pub fn from_w(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Read a JSON file. A missing file gives the default; a damaged one is kept
/// as `<name>.bad` (so the clip queue is not silently overwritten) and logged.
pub fn load_json<T: serde::de::DeserializeOwned + Default>(path: &std::path::Path) -> T {
    let mut tries = 0;
    let bytes = loop {
        match fs::read(path) {
            Ok(b) => break b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
            // An antivirus or a backup has it open: the default would be saved over all the clips have.
            Err(_) if tries < 50 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => {
                log(&format!("{} cannot be read: {e}", path.display()));
                let _ = fs::copy(path, path.with_extension("json.bad"));
                return T::default();
            }
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(e) => {
            log(&format!("{} is damaged ({e}), kept as .bad", path.display()));
            let _ = fs::rename(path, path.with_extension("json.bad"));
            T::default()
        }
    }
}

/// Moves a file to the Recycle Bin, without any dialog.
pub fn to_recycle_bin(path: &std::path::Path) -> bool {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    // The list of files ends with an empty one: two zeros.
    let mut from = w(&path.to_string_lossy());
    from.push(0);
    // SAFETY: zeros are a valid SHFILEOPSTRUCTW. `from` ends with two zeros, as the list of files has to, and lives
    // through the call.
    unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16;
        SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0
    }
}

/// %APPDATA%\Clipshare Next (settings).
pub fn config_dir() -> PathBuf {
    let p = env_dir("APPDATA").join("Clipshare Next");
    let _ = fs::create_dir_all(&p);
    p
}

/// %LOCALAPPDATA%\Clipshare Next (queue, game list, logs).
pub fn data_dir() -> PathBuf {
    let p = env_dir("LOCALAPPDATA").join("Clipshare Next");
    let _ = fs::create_dir_all(&p);
    p
}

/// The user's Videos folder, also when it was moved to another drive.
pub fn videos_dir() -> PathBuf {
    // SAFETY: after a success `out` is a text ended by zero. It is copied and then freed once.
    unsafe {
        let mut out: *mut u16 = std::ptr::null_mut();
        let hr = SHGetKnownFolderPath(&FOLDERID_Videos, 0, std::ptr::null_mut(), &mut out);
        if hr >= 0 && !out.is_null() {
            let mut len = 0;
            while *out.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(out, len));
            CoTaskMemFree(out as *const _);
            return PathBuf::from(s);
        }
        if !out.is_null() {
            CoTaskMemFree(out as *const _);
        }
    }
    env_dir("USERPROFILE").join("Videos")
}

pub fn now_unix() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn system_time_unix(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Days since 1970-01-01 to (year, month, day). Howard Hinnant's algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe as i64 + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

/// ISO 8601 UTC, e.g. 2026-11-08T20:41:12Z.
pub fn iso(unix: f64) -> String {
    let secs = unix.floor() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Secret random string (hex) from the system RNG, for the login `state`.
pub fn random_hex(bytes: usize) -> String {
    use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut buf = vec![0u8; bytes];
    // SAFETY: `buf` has exactly `bytes` bytes.
    let ok = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), bytes as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } == 0;
    assert!(ok, "system RNG failed");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// Content hash of a video file: FNV-1a 64 over the size, the first and the
/// last MiB. Cheap (reads 2 MiB) and stable across Rust versions; enough to
/// recognise the same clip after a rename or copy.
pub fn quick_hash(path: &std::path::Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    const CHUNK: u64 = 1024 * 1024;
    let mut f = fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(&size.to_le_bytes());
    let mut buf = vec![0u8; CHUNK.min(size) as usize];
    f.read_exact(&mut buf).ok()?;
    eat(&buf);
    if size > CHUNK {
        let tail = CHUNK.min(size - CHUNK);
        f.seek(SeekFrom::End(-(tail as i64))).ok()?;
        let mut buf = vec![0u8; tail as usize];
        f.read_exact(&mut buf).ok()?;
        eat(&buf);
    }
    Some(format!("{h:016x}-{size:x}"))
}

/// Short unique id for local queue entries.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:x}-{:x}-{:x}", nanos, std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// English unless Windows is in Czech or Slovak (the window decides the same way).
pub fn en() -> bool {
    match EN.load(Relaxed) {
        0 => {
            // LANG_CZECH, LANG_SLOVAK
            // SAFETY: no conditions, the language comes back by value.
            let en = chosen_lang().unwrap_or_else(|| !matches!(unsafe { GetUserDefaultUILanguage() } & 0x3ff, 0x05 | 0x1b));
            EN.store(1 + en as u8, Relaxed);
            en
        }
        known => known == 2,
    }
}

/// 0 = look again, 1 = Czech, 2 = English.
static EN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Another language was picked in the window.
pub fn language_changed() {
    EN.store(0, Relaxed);
}

/// Is it English that was picked in the installer or in the settings (`HKCU\\Software\\Clipshare Next`, `Language`)?
/// `None` = as Windows.
fn chosen_lang() -> Option<bool> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let (key, name) = (w("Software\\Clipshare Next"), w("Language"));
    let mut buf = [0u16; 8];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: the texts end with zero, and `size` is the size of `buf` in bytes. Everything lives through the call.
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut size) } == 0;
    let text = from_w(if ok { &buf } else { &[] });
    match text.as_str() {
        "cs" if ok => Some(false),
        "en" if ok => Some(true),
        _ => None,
    }
}

/// UI text by key from `client/next/lang/cs.json` / `en.json` (the system language, see `en`).
/// Only the used language is parsed, once, and only the daemon's own keys are kept (the files
/// also hold the window's texts; little RAM). A missing key returns the key (a test checks they all exist).
pub fn t(key: &'static str) -> &'static str {
    static PACKS: [std::sync::OnceLock<std::collections::HashMap<String, String>>; 2] = [const { std::sync::OnceLock::new() }; 2];
    let en = en();
    let pack = PACKS[en as usize].get_or_init(|| {
        let src = if en { include_str!("../../lang/en.json") } else { include_str!("../../lang/cs.json") };
        let all: std::collections::HashMap<String, serde_json::Value> = serde_json::from_str(src).unwrap_or_default();
        all.into_iter()
            .filter(|(k, _)| ["tray.", "login.", "clips.one", "clips.few", "clips.many"].iter().any(|p| k.starts_with(p)))
            .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
            .collect()
    });
    pack.get(key).map(|s| s.as_str()).unwrap_or(key)
}

/// `t` with `{name}` placeholders filled in.
pub fn tf(key: &'static str, vars: &[(&str, String)]) -> String {
    let mut s = t(key).to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// Append one line to %LOCALAPPDATA%\Clipshare Next\logs\daemon.log. The file is not kept open.
pub fn log(msg: &str) {
    // Tests must not write into the user's real log.
    if cfg!(test) {
        return;
    }
    let dir = data_dir().join("logs");
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("daemon.log");
    if fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = fs::rename(&path, dir.join("daemon.old.log"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        // One write per line: threads logging at once must not interleave.
        let _ = f.write_all(format!("{} {}\n", iso(now_unix()), msg).as_bytes());
    }
    #[cfg(debug_assertions)]
    eprintln!("{msg}");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both languages have the same keys, and every key the code uses (Rust and the window) exists
    /// in client/next/lang/*.json, the one place for all texts.
    #[test]
    fn lang_files_are_complete() {
        use std::collections::BTreeSet;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let read = |p: &str| fs::read_to_string(root.join(p)).unwrap();
        let used = |src: &str, open: &str, close: char| -> BTreeSet<String> {
            src.match_indices(open)
                // Not the end of another name, as in `asset("`.
                .filter(|(i, _)| !src[..*i].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
                .filter_map(|(i, _)| src[i + open.len()..].split(close).next().map(String::from))
                .filter(|k| k.contains('.') && !k.contains(' '))
                .collect()
        };

        let json = |p: &str| -> BTreeSet<String> {
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&read(p)).unwrap().keys().cloned().collect()
        };
        let (cs, en) = (json("lang/cs.json"), json("lang/en.json"));
        assert_eq!(cs, en, "lang/cs.json and en.json differ");
        let mut rust = BTreeSet::new();
        let sources = ["daemon/src", "ui/src"].iter().flat_map(|d| fs::read_dir(root.join(d)).unwrap().flatten());
        for f in sources.filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
            let src = fs::read_to_string(f.path()).unwrap();
            rust.extend(used(&src, "t(\"", '"'));
            rust.extend(used(&src, "tf(\"", '"'));
        }
        let missing: Vec<_> = rust.difference(&cs).collect();
        assert!(missing.is_empty(), "missing in lang/*.json: {missing:?}");

        let page = read("ui/web/index.html");
        let missing: Vec<_> = used(&page, "tx('", '\'').into_iter().filter(|k| !cs.contains(k)).collect();
        assert!(missing.is_empty(), "missing in lang/*.json (window): {missing:?}");
        assert!(!root.join("ui/web/lang").exists(), "texts belong in client/next/lang/*.json only");
    }

    /// A damaged queue.json is kept as .bad, not overwritten by an empty queue.
    #[test]
    fn damaged_json_is_kept() {
        let dir = std::env::temp_dir().join(format!("cs-json-{}", random_hex(4)));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("queue.json");
        assert_eq!(load_json::<Vec<u32>>(&p), Vec::<u32>::new());
        fs::write(&p, "{\"clips\": [").unwrap();
        assert_eq!(load_json::<Vec<u32>>(&p), Vec::<u32>::new());
        assert!(!p.exists());
        assert_eq!(fs::read_to_string(dir.join("queue.json.bad")).unwrap(), "{\"clips\": [");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn iso_formats_known_dates() {
        assert_eq!(iso(0.0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_778_272_872.0), "2026-05-08T20:41:12Z");
        assert_eq!(iso(951_782_400.0), "2000-02-29T00:00:00Z");
    }
}
