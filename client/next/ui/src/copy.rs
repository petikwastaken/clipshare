//! "Kopírovat do 20 MB": makes a clip small enough for a chat and puts the file on the clipboard, so Ctrl+V sends it.
//! Nothing leaves the PC and the clip itself stays as it was (docs/recorder.md part 15).
//!
//! The copy is H.264 with AAC, because that plays inside a chat on every device. One copy runs at a time: the
//! clipboard holds one clip, so a newer wish stops the older one.

use std::hash::{Hash, Hasher};
use std::io::BufRead;
use std::os::windows::{io::AsRawHandle, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::tracks::{self, Track, Volumes};
use serde_json::{json, Value};
use tauri::Emitter;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT};
use windows_sys::Win32::UI::Shell::DROPFILES;

/// The graphics card first; the last one is in every Windows and needs no card.
const ENCODERS: [(&str, &[&str]); 4] = [
    ("h264_nvenc", &["-preset", "p5", "-multipass", "fullres", "-rc", "vbr"]),
    ("h264_amf", &["-quality", "quality", "-rc", "vbr_peak"]),
    ("h264_qsv", &["-preset", "slower"]),
    ("h264_mf", &[]),
];
/// Bits per pixel H.264 needs to look good in a game. With less, a smaller picture looks better than a blocky one.
const GOOD: f64 = 0.04;
/// Below this not even the smallest picture is worth watching.
const MIN_KBPS: f64 = 150.0;
const KEEP_COPIES: Duration = Duration::from_secs(24 * 3600);
/// All copies together. Only the ones in use may be over it: one long clip can be bigger than this alone.
const MAX_COPIES: u64 = 1_000_000_000;

/// Copies that must stay: what the player shows, its sounds, and what waits on the clipboard.
#[derive(Clone, Copy)]
enum Use {
    Player,
    Sounds,
    Clipboard,
}
static IN_USE: Mutex<[Option<PathBuf>; 3]> = Mutex::new([None, None, None]);

static TURN: AtomicU64 = AtomicU64::new(0);
/// The same for the copy the player shows.
static SHOW_TURN: AtomicU64 = AtomicU64::new(0);
/// The first encoder worth trying on this PC.
static WORKS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Default, PartialEq)]
struct Info {
    codec: String,
    width: u32,
    height: u32,
    fps: f64,
    kbps: f64,
    secs: f64,
    sounds: usize,
    /// Sound tracks for mixing, after the finished one.
    tracks: Vec<Track>,
}

#[derive(Debug, PartialEq)]
struct Plan {
    kbps: f64,
    audio: f64,
    /// Picture height and frame rate when they go down.
    height: Option<u32>,
    fps: Option<u32>,
}

/// How to fit `secs` of the clip into `limit` bytes. `None` = too long for that.
fn plan(i: &Info, secs: f64, limit: Option<f64>) -> Option<Plan> {
    // Never more than the original needs (H.264 takes about half more than HEVC or AV1).
    let most = if i.kbps > 0.0 { (i.kbps * 1.5).min(40_000.0) } else { 20_000.0 };
    let total = limit.map_or(f64::MAX, |l| l * 8.0 / 1000.0 / secs * 0.95);
    let audio = if total > 1500.0 { 128.0 } else { 64.0 };
    let kbps = (total - audio).min(most);
    if kbps < MIN_KBPS {
        return None;
    }
    let (h, fps) = (i.height.max(1), if i.fps > 0.0 { i.fps } else { 60.0 });
    let good = |h2: u32, f2: f64| {
        let w2 = i.width as f64 * h2 as f64 / h as f64;
        kbps * 1000.0 / (w2 * h2 as f64 * f2) >= GOOD
    };
    let mut out = Plan { kbps, audio, height: None, fps: None };
    if limit.is_none() || good(h, fps) {
        return Some(out);
    }
    let steps = [(1440, 60), (1080, 60), (720, 60), (720, 30), (540, 30), (480, 30), (360, 30)];
    let (h2, f2) = steps.into_iter().find(|(a, b)| *a <= h && good(*a, fps.min(*b as f64))).unwrap_or((360, 30));
    out.height = (h2 < h).then_some(h2);
    out.fps = (fps > f2 as f64 + 1.0).then_some(f2);
    Some(out)
}

/// What `ffmpeg -i` prints about the file.
fn parse(text: &str) -> Option<Info> {
    let line = text.lines().map(str::trim_start).find(|l| l.starts_with("Duration:"))?;
    let time: Vec<f64> = line[9..].split(',').next()?.split(':').filter_map(|x| x.trim().parse().ok()).collect();
    let video = text.lines().find(|l| l.contains("Video:"))?.split("Video:").nth(1)?.trim();
    let mut i = Info {
        codec: video.split([' ', ',']).next()?.to_lowercase(),
        secs: time.iter().fold(0.0, |a, b| a * 60.0 + b),
        kbps: line.split("bitrate:").nth(1).and_then(|b| b.split_whitespace().next()?.parse().ok()).unwrap_or(0.0),
        sounds: text.lines().filter(|l| l.contains(" Audio:")).count(),
        tracks: tracks::read(text),
        ..Default::default()
    };
    for part in video.split(',').map(str::trim) {
        if let Some(f) = part.strip_suffix(" fps") {
            i.fps = f.trim().parse().unwrap_or(0.0);
        } else if let Some((w, h)) = part.split(' ').next().and_then(|s| s.split_once('x')).filter(|_| i.width == 0) {
            if let (Ok(w), Ok(h)) = (w.parse(), h.parse()) {
                (i.width, i.height) = (w, h);
            }
        }
    }
    (i.secs > 0.0 && i.width > 0).then_some(i)
}

fn ffmpeg() -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL: u32 = 0x4000;
    let own = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("ffmpeg.exe"))).filter(|p| p.exists());
    let mut c = Command::new(own.unwrap_or_else(|| "ffmpeg".into()));
    c.args(["-hide_banner", "-nostdin"]).stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL);
    c
}

/// The converter ends with the window.
fn tie(child: &std::process::Child) {
    static JOB: OnceLock<usize> = OnceLock::new();
    // SAFETY: zeros are a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION, and its real size is passed. The job is never
    // closed on purpose: it ends its programs when the window ends.
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as _, std::mem::size_of_val(&info) as u32);
        job as usize
    });
    // SAFETY: the job is never closed, and `child` keeps its handle open.
    unsafe { AssignProcessToJobObject(job as _, child.as_raw_handle() as _) };
}

/// One run of ffmpeg. `None` = somebody wants another copy (or none), so this one stopped.
fn run(mut c: Command, secs: f64, (turns, turn): (&AtomicU64, u64), pct: &dyn Fn(u32)) -> Option<bool> {
    let Ok(mut child) = c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return Some(false) };
    tie(&child);
    if let Some(out) = child.stdout.take() {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if turns.load(Ordering::SeqCst) != turn {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                pct((us / 1e4 / secs).clamp(0.0, 99.0) as u32);
            }
        }
    }
    Some(child.wait().is_ok_and(|s| s.success()))
}

/// The sound of the copy: a chat plays only the first track. Two of them are the game and the microphone (NVIDIA), so
/// they are mixed; with more the first one already has everything (Medal, OBS). A clip of ours can be mixed again.
fn sound(c: &mut Command, i: &Info, volumes: Option<&Volumes>) {
    if let Some(f) = tracks::filter(&i.tracks, volumes) {
        c.args(["-filter_complex", &f, "-map", "[a]"]);
    } else if i.sounds == 2 && i.tracks.is_empty() {
        c.args(["-filter_complex", "[0:a:0][0:a:1]amix=inputs=2:normalize=0[a]", "-map", "[a]"]);
    } else {
        c.args(["-map", "0:a:0?"]);
    }
}

/// What to make from the clip.
struct Wish<'a> {
    input: &'a Path,
    range: Option<(f64, f64)>,
    volumes: Option<&'a Volumes>,
}

fn args(c: &mut Command, w: &Wish, i: &Info, p: &Plan, enc: (&str, &[&str]), out: &Path) {
    c.args(["-loglevel", "error", "-nostats", "-progress", "pipe:1", "-y"]);
    if let Some((s, e)) = w.range {
        c.args(["-ss", &format!("{s:.3}"), "-t", &format!("{:.3}", e - s)]);
    }
    c.arg("-i").arg(w.input).args(["-map", "0:v:0"]);
    sound(c, i, w.volumes);
    let mut vf = vec![];
    vf.extend(p.fps.map(|f| format!("fps={f}")));
    vf.extend(p.height.map(|h| format!("scale=-2:{h}")));
    vf.push("format=yuv420p".into());
    c.args(["-vf", &vf.join(","), "-c:v", enc.0]).args(enc.1);
    let k = |n: f64| format!("{n:.0}k");
    c.args(["-b:v", &k(p.kbps), "-maxrate", &k(p.kbps * 1.5), "-bufsize", &k(p.kbps * 2.0), "-g", "120"]);
    c.args(["-c:a", "aac", "-b:a", &k(p.audio), "-ac", "2", "-map_metadata", "-1", "-movflags", "+faststart"]).arg(out);
}

/// A name Windows takes, from the name of the clip.
fn file_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(80).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches(['.', ' ']);
    if s.is_empty() { "Clipshare.mp4".into() } else { format!("{s}.mp4") }
}

fn folder() -> PathBuf {
    crate::data_dir().join("copies")
}

/// Copies older than a day go away, and the oldest ones while all together take more than `MAX_COPIES`.
pub fn forget_old() {
    let keep: Vec<PathBuf> = IN_USE.lock().unwrap().iter().flatten().cloned().collect();
    sweep(&folder(), MAX_COPIES, &keep);
}

fn sweep(dir: &Path, most: u64, keep: &[PathBuf]) {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let size = std::fs::read_dir(e.path()).ok()?.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum::<u64>();
            Some((e.metadata().ok()?.modified().ok()?, size, e.path()))
        })
        .collect();
    all.sort();
    let mut total: u64 = all.iter().map(|a| a.1).sum();
    for (made, size, path) in all {
        let old = made.elapsed().is_ok_and(|a| a > KEEP_COPIES);
        if (old || total > most) && !keep.contains(&path) && std::fs::remove_dir_all(&path).is_ok() {
            total -= size;
        }
    }
}

/// `file` is used from now on, instead of the one before for the same thing.
fn in_use(what: Use, file: &Path) {
    IN_USE.lock().unwrap()[what as usize] = file.parent().map(Into::into);
    forget_old();
}

/// The small file, or `None` when it was stopped.
fn make(w: &Wish, name: &str, mb: Option<f64>, dir: &Path, turn: u64, pct: &dyn Fn(u32)) -> Result<Option<PathBuf>, &'static str> {
    let Wish { input, range, volumes } = *w;
    let meta = std::fs::metadata(input).map_err(|_| "app.clipFileNoLonger")?;
    // A megabyte is the smaller one (1000 x 1000), so it fits however the chat counts.
    let limit = mb.map(|m| m * 1e6);
    let said = ffmpeg().arg("-i").arg(input).output().map_err(|_| "copy.failed")?;
    let info = match parse(&String::from_utf8_lossy(&said.stderr)) {
        Some(i) => i,
        None if range.is_none() && limit.is_none() => return Ok(Some(input.into())),
        None => return Err("copy.failed"),
    };
    let fits = |len: u64| limit.is_none_or(|l| len as f64 <= l);
    let as_it_is = range.is_none() && fits(meta.len()) && (limit.is_none() || (info.codec == "h264" && info.sounds != 2));
    if as_it_is && info.tracks.is_empty() {
        return Ok(Some(input.into()));
    }
    let secs = range.map_or(info.secs, |(s, e)| (e.min(info.secs) - s).max(0.1));
    let mut p = plan(&info, secs, limit).ok_or("copy.tooLong")?;

    let mut key = std::collections::hash_map::DefaultHasher::new();
    (input, meta.len(), meta.modified().ok(), format!("{range:?}{mb:?}{volumes:?}")).hash(&mut key);
    let dir = dir.join(format!("{:016x}", key.finish()));
    let done = dir.join(file_name(name));
    if done.exists() {
        return Ok(Some(done)); // the same wish again
    }
    std::fs::create_dir_all(&dir).map_err(|_| "copy.failed")?;
    let part = dir.join("part.mp4");
    if as_it_is {
        // The picture stays, only the tracks for mixing go away: they are for this PC.
        let mut c = ffmpeg();
        c.args(["-loglevel", "error", "-y", "-i"]).arg(input).args(["-map", "0:v:0", "-c:v", "copy"]);
        sound(&mut c, &info, volumes);
        let codec: &[&str] = if tracks::filter(&info.tracks, volumes).is_some() { &["-c:a", "aac", "-b:a", "192k"] } else { &["-c:a", "copy"] };
        c.args(codec).args(["-map_metadata", "-1", "-movflags", "+faststart"]).arg(&part);
        if run(c, info.secs, (&TURN, turn), pct) == Some(true) && std::fs::metadata(&part).is_ok_and(|m| fits(m.len())) {
            std::fs::rename(&part, &done).map_err(|_| "copy.failed")?;
            return Ok(Some(done));
        }
    }
    for at in WORKS.load(Ordering::SeqCst) as usize..ENCODERS.len() {
        for _ in 0..3 {
            let mut c = ffmpeg();
            args(&mut c, w, &info, &p, ENCODERS[at], &part);
            match run(c, secs, (&TURN, turn), pct) {
                None => {
                    let _ = std::fs::remove_dir_all(&dir);
                    return Ok(None);
                }
                Some(false) => break,
                Some(true) => {}
            }
            WORKS.store(at as u64, Ordering::SeqCst);
            let size = std::fs::metadata(&part).map_or(f64::MAX, |m| m.len() as f64);
            if limit.is_none_or(|l| size <= l) {
                std::fs::rename(&part, &done).map_err(|_| "copy.failed")?;
                return Ok(Some(done));
            }
            // A bit over: again with as much less as it was over.
            p.kbps *= limit.unwrap_or(size) / size * 0.94;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    Err("copy.failed")
}

/// The file as Explorer's "Copy" puts it there.
fn to_clipboard(owner: isize, file: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    const CF_HDROP: u32 = 15;
    let path: Vec<u16> = file.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY: the memory has room for the header and the whole path, and `at` is checked before anything is written
    // there. It belongs to Windows after `SetClipboardData` succeeds, otherwise it is freed here. The clipboard is
    // closed on every way out.
    unsafe {
        // Another program can have it open for a moment.
        if !(0..20).any(|n| OpenClipboard(owner as HWND) != 0 || { std::thread::sleep(Duration::from_millis(n * 5)); false }) {
            return false;
        }
        let head = std::mem::size_of::<DROPFILES>();
        let mem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, head + path.len() * 2);
        let at = if mem.is_null() { std::ptr::null_mut() } else { GlobalLock(mem) } as *mut u8;
        let mut ok = false;
        if !at.is_null() {
            let mut d: DROPFILES = std::mem::zeroed();
            d.pFiles = head as u32;
            d.fWide = 1;
            std::ptr::write_unaligned(at as *mut DROPFILES, d);
            std::ptr::copy_nonoverlapping(path.as_ptr() as *const u8, at.add(head), path.len() * 2);
            GlobalUnlock(mem);
            EmptyClipboard();
            ok = !SetClipboardData(CF_HDROP, mem as _).is_null();
        }
        if !ok && !mem.is_null() {
            GlobalFree(mem);
        }
        CloseClipboard();
        ok
    }
}

/// `mb: null` = as it is. `range` = only this part. Answers with the size, or `null` when it was stopped.
#[tauri::command]
pub async fn copy_clip(app: tauri::AppHandle, window: tauri::WebviewWindow, path: String, name: String, range: Option<(f64, f64)>, mb: Option<f64>, sound: Option<Volumes>) -> Result<Value, String> {
    let input = crate::clip_file(&path)?;
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let dir = folder();
    tauri::async_runtime::spawn_blocking(move || {
        forget_old();
        let range = range.filter(|(s, e)| s.is_finite() && e.is_finite() && *s >= 0.0 && e > s);
        let mb = mb.map(|m| m.clamp(1.0, 4000.0));
        let pct = |p: u32| {
            let _ = app.emit("copying", json!({ "path": path, "pct": p }));
        };
        let Some(file) = make(&Wish { input: &input, range, volumes: sound.as_ref() }, &name, mb, &dir, turn, &pct).map_err(|k| crate::t(k).to_string())? else { return Ok(Value::Null) };
        if TURN.load(Ordering::SeqCst) != turn {
            return Ok(Value::Null);
        }
        if !to_clipboard(owner, &file) {
            return Err(crate::t("copy.noClipboard").to_string());
        }
        in_use(Use::Clipboard, &file);
        Ok(json!({ "size": std::fs::metadata(&file).map_or(0, |m| m.len()) }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Fast settings for `ENCODERS`, in the same order.
const QUICK: [&[&str]; 4] = [&["-preset", "p1"], &["-quality", "speed"], &["-preset", "veryfast"], &[]];

/// A copy in H.264 for the player, when Windows has no decoder for the codec of the clip (HEVC on Windows 10 without the
/// extension from the Store). The clip stays as it was. `None` = another clip was opened meanwhile.
fn show(input: &Path, all: &Path, turn: u64, pct: &dyn Fn(u32)) -> Result<Option<PathBuf>, &'static str> {
    let meta = std::fs::metadata(input).map_err(|_| "app.clipFileNoLonger")?;
    let mut key = std::collections::hash_map::DefaultHasher::new();
    (input, meta.len(), meta.modified().ok(), "show").hash(&mut key);
    let dir = all.join(format!("{:016x}", key.finish()));
    let (done, part) = (dir.join("show.mp4"), dir.join(format!("part{turn}.mp4")));
    if done.exists() {
        return Ok(Some(done));
    }
    let said = ffmpeg().arg("-i").arg(input).output().map_err(|_| "editor.cannotPlay")?;
    let info = parse(&String::from_utf8_lossy(&said.stderr)).ok_or("editor.cannotPlay")?;
    std::fs::create_dir_all(&dir).map_err(|_| "editor.cannotPlay")?;
    for at in WORKS.load(Ordering::SeqCst) as usize..ENCODERS.len() {
        let mut c = ffmpeg();
        c.args(["-loglevel", "error", "-nostats", "-progress", "pipe:1", "-y", "-i"]).arg(input).args(["-map", "0:v:0", "-map", "0:a:0?"]);
        let mut vf = vec![];
        vf.extend((info.fps > 61.0).then_some("fps=60"));
        vf.extend((info.height > 1080).then_some("scale=-2:1080"));
        vf.push("format=yuv420p");
        c.args(["-vf", &vf.join(","), "-c:v", ENCODERS[at].0]).args(QUICK[at]);
        c.args(["-b:v", "12M", "-maxrate", "20M", "-bufsize", "24M", "-g", "60", "-c:a", "copy", "-map_metadata", "-1", "-movflags", "+faststart"]).arg(&part);
        match run(c, info.secs, (&SHOW_TURN, turn), pct) {
            None => {
                let _ = std::fs::remove_file(&part);
                return Ok(None);
            }
            Some(true) => {
                WORKS.store(at as u64, Ordering::SeqCst);
                return std::fs::rename(&part, &done).map(|_| Some(done)).map_err(|_| "editor.cannotPlay");
            }
            Some(false) => {}
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    Err("editor.cannotPlay")
}

#[tauri::command]
pub async fn show_clip(app: tauri::AppHandle, path: String) -> Result<Option<String>, String> {
    use tauri::Manager;
    let input = crate::clip_file(&path)?;
    let turn = SHOW_TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let all = folder();
    tauri::async_runtime::spawn_blocking(move || {
        forget_old();
        let pct = |p: u32| {
            let _ = app.emit("showing", json!({ "path": path, "pct": p }));
        };
        let file = show(&input, &all, turn, &pct).map_err(|k| crate::t(k).to_string())?;
        if let Some(f) = &file {
            in_use(Use::Player, f);
            let _ = app.asset_protocol_scope().allow_file(f);
        }
        Ok(file.map(|f| f.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The player is closed: its copy is not needed.
#[tauri::command]
pub fn show_stop() {
    SHOW_TURN.fetch_add(1, Ordering::SeqCst);
    let mut used = IN_USE.lock().unwrap();
    used[Use::Player as usize] = None;
    used[Use::Sounds as usize] = None;
}

/// One frame as JPEG for a card, for a clip the window cannot decode.
#[tauri::command]
pub async fn clip_picture(path: String, at: f64, width: u32) -> Result<tauri::ipc::Response, String> {
    static N: AtomicU64 = AtomicU64::new(0);
    let input = crate::clip_file(&path)?;
    let jpg = tauri::async_runtime::spawn_blocking(move || {
        let file = std::env::temp_dir().join(format!("clipshare-{}-{}.jpg", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let mut c = ffmpeg();
        c.args(["-loglevel", "error", "-y", "-ss", &format!("{:.3}", at.max(0.0)), "-i"]).arg(&input);
        c.args(["-map", "0:v:0", "-frames:v", "1", "-vf", &format!("scale={}:-2", width.clamp(16, 1920)), "-c:v", "mjpeg", "-q:v", "4", "-f", "image2", "-update", "1"]).arg(&file);
        let ok = c.status().is_ok_and(|s| s.success());
        let jpg = std::fs::read(&file).ok().filter(|j| ok && !j.is_empty());
        let _ = std::fs::remove_file(&file);
        jpg
    });
    let jpg = jpg.await.map_err(|e| e.to_string())?.ok_or_else(|| crate::t("editor.cannotPlay").to_string())?;
    Ok(tauri::ipc::Response::new(jpg))
}

#[tauri::command]
pub fn copy_stop() {
    TURN.fetch_add(1, Ordering::SeqCst);
}

/// Kinds of sound that can be mixed again in this clip, with their recorded volumes. Empty = only one sound.
#[tauri::command]
pub async fn clip_sounds(path: String) -> Result<Value, String> {
    let input = crate::clip_file(&path)?;
    let read = move || ffmpeg().arg("-i").arg(&input).output().map(|o| tracks::read(&String::from_utf8_lossy(&o.stderr))).unwrap_or_default();
    let found = tauri::async_runtime::spawn_blocking(read).await.map_err(|e| e.to_string())?;
    Ok(found.iter().map(|t| json!({ "kind": t.kind, "volume": t.volume })).collect())
}

/// The same sounds as files the player can play next to the picture, in the same order.
#[tauri::command]
pub async fn split_sounds(app: tauri::AppHandle, path: String) -> Result<Vec<String>, String> {
    use tauri::Manager;
    let input = crate::clip_file(&path)?;
    let all = folder();
    let files = tauri::async_runtime::spawn_blocking(move || {
        forget_old();
        let meta = std::fs::metadata(&input).ok()?;
        let count = tracks::read(&String::from_utf8_lossy(&ffmpeg().arg("-i").arg(&input).output().ok()?.stderr)).len();
        let mut key = std::collections::hash_map::DefaultHasher::new();
        (&input, meta.len(), meta.modified().ok(), "sounds").hash(&mut key);
        let dir = all.join(format!("{:016x}", key.finish()));
        let files: Vec<PathBuf> = (1..=count).map(|n| dir.join(format!("{n}.mp4"))).collect();
        if files.iter().all(|f| f.exists()) {
            in_use(Use::Sounds, files.first()?);
            return Some(files);
        }
        std::fs::create_dir_all(&dir).ok()?;
        let mut c = ffmpeg();
        c.args(["-loglevel", "error", "-y", "-i"]).arg(&input);
        for (n, f) in files.iter().enumerate() {
            c.args(["-map", &format!("0:a:{}", n + 1), "-c", "copy"]).arg(f);
        }
        let ok = c.status().is_ok_and(|s| s.success());
        if !ok {
            let _ = std::fs::remove_dir_all(&dir);
        }
        if ok {
            in_use(Use::Sounds, files.first()?);
        }
        ok.then_some(files)
    })
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| crate::t("editor.mixFailed").to_string())?;
    for f in &files {
        let _ = app.asset_protocol_scope().allow_file(f);
    }
    Ok(files.iter().map(|f| f.to_string_lossy().into_owned()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(height: u32, fps: f64, kbps: f64) -> Info {
        Info { codec: "hevc".into(), width: height * 16 / 9, height, fps, kbps, secs: 30.0, sounds: 1, tracks: vec![] }
    }

    #[test]
    fn picture_gets_smaller_only_when_it_must() {
        let full = clip(1080, 60.0, 18_000.0);
        let at = |secs, mb: f64| plan(&full, secs, Some(mb * 1e6)).map(|p| (p.height, p.fps));
        assert_eq!(at(20.0, 20.0), Some((None, None)));
        assert_eq!(at(60.0, 20.0), Some((Some(720), None)));
        assert_eq!(at(60.0, 50.0), Some((None, None)));
        assert_eq!(at(120.0, 20.0), Some((Some(720), Some(30))));
        assert_eq!(at(300.0, 20.0), Some((Some(360), Some(30))));
        assert_eq!(at(1200.0, 20.0), None);
        // It fits the limit, and never takes more than the original is worth.
        let p = plan(&full, 30.0, Some(20e6)).unwrap();
        assert!((p.kbps + p.audio) * 30.0 * 125.0 <= 20e6);
        assert_eq!(plan(&clip(720, 60.0, 4000.0), 5.0, Some(50e6)).unwrap().kbps, 6000.0);
        assert_eq!(plan(&full, 30.0, None).unwrap().height, None);
    }

    #[test]
    fn reads_what_ffmpeg_says() {
        let text = "  Duration: 00:01:05.50, start: 0.000000, bitrate: 18211 kb/s\n  Stream #0:0[0x1](und): Video: hevc (Main) (hvc1 / 0x31637668), yuv420p(tv, bt709), 1920x1200, 18000 kb/s, 75 fps, 75 tbr\n  Stream #0:1: Audio: aac (LC)\n  Stream #0:2: Audio: aac (LC)\n";
        let i = parse(text).unwrap();
        assert_eq!((i.codec.as_str(), i.width, i.height, i.fps, i.secs, i.sounds), ("hevc", 1920, 1200, 75.0, 65.5, 2));
        assert_eq!(parse("nothing"), None);
    }

    #[test]
    fn oldest_copies_go_first_and_used_ones_stay() {
        let root = std::env::temp_dir().join(format!("clipshare-copies-{}", std::process::id()));
        let fill = |names: &[(&str, usize)]| {
            let _ = std::fs::remove_dir_all(&root);
            for (name, size) in names {
                std::fs::create_dir_all(root.join(name)).unwrap();
                std::fs::write(root.join(name).join("show.mp4"), vec![0; *size]).unwrap();
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let left = || {
            let mut l: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            l.sort();
            l.join(" ")
        };
        fill(&[("a", 40), ("b", 40), ("c", 40)]);
        sweep(&root, 120, &[]);
        assert_eq!(left(), "a b c");
        sweep(&root, 100, &[]);
        assert_eq!(left(), "b c");
        sweep(&root, 50, &[root.join("b")]);
        assert_eq!(left(), "b");
        // One bigger than the limit stays while it plays, and goes when another one is open.
        fill(&[("a", 40), ("big", 500)]);
        sweep(&root, 100, &[root.join("big")]);
        assert_eq!(left(), "big");
        std::fs::create_dir_all(root.join("next")).unwrap();
        std::fs::write(root.join("next").join("show.mp4"), [0; 10]).unwrap();
        sweep(&root, 100, &[root.join("next")]);
        assert_eq!(left(), "next");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn names_for_files() {
        assert_eq!(file_name("Ace: 1v5 / \"clutch\"?"), "Ace 1v5 clutch.mp4");
        assert_eq!(file_name(" ... "), "Clipshare.mp4");
    }
}
