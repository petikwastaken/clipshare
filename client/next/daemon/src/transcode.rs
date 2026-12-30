//! AV1 conversion before upload (client/docs/prevod-videa.md) and GIF thumbnail through ffmpeg.exe (next to clipshare-next.exe, or on PATH).
//! Runs only on the upload thread after the game ended, at idle priority, so a
//! game started meanwhile still gets the CPU first.

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::OnceLock;

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

use crate::tracks::{self, Track, Volumes};
use crate::util;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;

/// AV1 encoders in order of preference (client/docs: "Výběr enkodéru"). Hardware
/// first (NVIDIA RTX 40+, AMD RX 7000+, Intel Arc / Core Ultra), then the CPU one.
/// HEVC fallbacks from that document are left out on purpose: the client uploads AV1 only.
pub const ENCODERS: &[&str] = &["av1_nvenc", "av1_amf", "av1_qsv", "libsvtav1"];

/// Originals with a lower bitrate are uploaded as they are (little to save).
const MIN_KBPS: u32 = 5000;
/// AV1/HEVC originals up to this bitrate are uploaded as they are. Above it they are converted
/// too: AMD Adrenalin records AV1 at 30+ Mbit/s, which is big and stutters on slower connections.
const MAX_MODERN_KBPS: u32 = 15_000;
/// A result this many times over the bitrate cap means the encoder ignored it: try the next one.
const CAP_TOLERANCE: f64 = 1.3;
/// The result must be at most this share of the original, or the original is uploaded.
const MAX_RATIO: f64 = 0.8;
/// Allowed difference of output and original duration.
const MAX_DURATION_DIFF: f64 = 0.5;

fn ffmpeg() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("ffmpeg.exe")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("ffmpeg"))
}

/// ffmpeg without a log level (stream info goes to stderr), no window, idle priority.
pub fn base_cmd() -> Command {
    let mut c = Command::new(ffmpeg());
    c.args(["-hide_banner", "-nostdin"])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS);
    c
}

/// Job that kills every ffmpeg when the daemon exits (Quit, crash, installer
/// closing it), so no converter keeps running or holds a file without the daemon.
fn job() -> usize {
    static JOB: OnceLock<usize> = OnceLock::new();
    // SAFETY: zeros are a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION, and its real size is passed. The job is never
    // closed on purpose: it ends its programs when this one ends.
    *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        job as usize
    })
}

/// Start ffmpeg inside the job.
pub fn spawn(c: &mut Command) -> std::io::Result<Child> {
    let child = c.spawn()?;
    let job = job();
    if job != 0 {
        // SAFETY: the job is never closed, and `child` keeps its handle open.
        unsafe { AssignProcessToJobObject(job as _, child.as_raw_handle() as _) };
    }
    Ok(child)
}

/// Like `Command::output` (stdout and stderr captured unless set), inside the job.
pub fn output(c: &mut Command) -> std::io::Result<Output> {
    c.stdout(Stdio::piped());
    spawn(c)?.wait_with_output()
}

pub fn cmd() -> Command {
    let mut c = base_cmd();
    c.args(["-loglevel", "error"]);
    c
}

/// What ffmpeg says about a file (no ffprobe needed: `ffmpeg -i` prints it).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Info {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// Overall bitrate in kbit/s.
    pub kbps: Option<u32>,
    pub duration: Option<f64>,
    /// Sound tracks for mixing, after the finished one.
    pub tracks: Vec<Track>,
}

pub fn probe(path: &Path) -> Option<Info> {
    let out = spawn(base_cmd().arg("-i").arg(path).stdout(Stdio::null()).stderr(Stdio::piped())).ok()?.wait_with_output().ok()?;
    parse_info(&String::from_utf8_lossy(&out.stderr))
}

fn parse_info(text: &str) -> Option<Info> {
    let mut info = Info { tracks: tracks::read(text), ..Info::default() };
    if let Some(line) = text.lines().map(str::trim_start).find(|l| l.starts_with("Duration:")) {
        let d = line["Duration:".len()..].split(',').next().unwrap_or("");
        let p: Vec<f64> = d.split(':').filter_map(|x| x.trim().parse().ok()).collect();
        if p.len() == 3 {
            info.duration = Some(p[0] * 3600.0 + p[1] * 60.0 + p[2]);
        }
        info.kbps = line.split("bitrate:").nth(1).and_then(|b| b.split_whitespace().next()).and_then(|b| b.parse().ok());
    }
    let video = text.lines().find(|l| l.contains("Video:"))?.split("Video:").nth(1)?.trim();
    info.codec = video.split([' ', ',']).next()?.to_lowercase();
    for part in video.split(',').map(str::trim) {
        if let Some(f) = part.strip_suffix(" fps") {
            info.fps = f.trim().parse().unwrap_or(0.0);
        }
        if info.width == 0 {
            let tok = part.split(' ').next().unwrap_or("");
            if let Some((w, h)) = tok.split_once('x') {
                if let (Ok(w), Ok(h)) = (w.parse(), h.parse()) {
                    info.width = w;
                    info.height = h;
                }
            }
        }
    }
    Some(info)
}

/// Does the encoder work on this PC? `ffmpeg -encoders` lists all of them no
/// matter the hardware, so a short test encode decides.
fn works(encoder: &str) -> bool {
    spawn(
        cmd()
            .args(["-f", "lavfi", "-i", "color=black:s=1920x1080:r=60", "-frames:v", "30", "-c:v", encoder, "-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )
    .and_then(|mut c| c.wait())
    .map(|s| s.success())
    .unwrap_or(false)
}

fn cache_file() -> PathBuf {
    util::data_dir().join("encoders.json")
}

/// Working AV1 encoders, best first. Probed once and kept in `encoders.json`;
/// probed again after `forget()` ("Znovu zjistit" in the window, or when every
/// encoder failed, e.g. after a driver or GPU change).
pub fn detected() -> Vec<String> {
    if let Some(list) = std::fs::read(cache_file()).ok().and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok()) {
        return list;
    }
    let list: Vec<String> = ENCODERS.iter().filter(|e| works(e)).map(|e| e.to_string()).collect();
    util::log(&format!("AV1 encoders: {list:?}"));
    if let Ok(b) = serde_json::to_vec(&list) {
        let _ = std::fs::write(cache_file(), b);
    }
    list
}

pub fn forget() {
    let _ = std::fs::remove_file(cache_file());
}

/// Encoders to try for a clip: the one chosen in settings first, then the detected ones.
pub fn encoders_for(manual: Option<&str>) -> Vec<String> {
    let mut list: Vec<String> = manual.filter(|m| ENCODERS.contains(m)).map(|m| vec![m.to_string()]).unwrap_or_default();
    for e in detected() {
        if !list.contains(&e) {
            list.push(e);
        }
    }
    list
}

/// Bitrate cap in kbit/s: 10 Mbit/s up to 1080p60, 12 Mbit/s for more pixels per second
/// (120 fps, 1440p). Measured in client/docs/prevod-videa.md.
fn cap_kbps(info: &Info) -> u32 {
    let fps = if info.fps > 0.0 { info.fps } else { 60.0 };
    if info.width as f64 * info.height as f64 * fps <= 1920.0 * 1080.0 * 75.0 { 10_000 } else { 12_000 }
}

/// Why the original goes up without conversion, if it does.
fn skip_reason(src: &Info) -> Option<String> {
    let kbps = src.kbps.unwrap_or(0);
    if (src.codec == "av1" || src.codec == "hevc") && kbps <= MAX_MODERN_KBPS {
        return Some(format!("is already {} with {kbps} kbit/s", src.codec));
    }
    src.kbps.filter(|k| *k < MIN_KBPS).map(|k| format!("has {k} kbit/s"))
}

/// Video part of the command. Quality values are the document's starting
/// points (target VMAF ~90-93); calibrate them on real clips.
fn video_args(encoder: &str, info: &Info) -> Vec<String> {
    let fps = if info.fps > 0.0 { info.fps } else { 60.0 };
    let cap = cap_kbps(info);
    let (max, buf, mbr) = (format!("{cap}k"), format!("{}k", cap * 2), format!("mbr={cap}"));
    let gop = ((fps * 2.0).round() as u32).max(1).to_string(); // keyframe every 2 s
    let v: &[&str] = match encoder {
        "av1_nvenc" => &[
            "-preset", "p6", "-tune", "hq", "-rc", "vbr", "-cq", "34", "-b:v", "0", "-maxrate", &max, "-bufsize", &buf,
            "-spatial-aq", "1", "-temporal-aq", "1", "-rc-lookahead", "32",
        ],
        "av1_amf" => &["-usage", "transcoding", "-quality", "quality", "-rc", "qvbr", "-qvbr_quality_level", "28", "-maxrate", &max, "-bufsize", &buf],
        "av1_qsv" => &["-preset", "slower", "-global_quality", "30", "-maxrate", &max, "-bufsize", &buf],
        // preset 10, 8 bit: 2.4x faster than the document's preset 8 / 10 bit for ~1.5 VMAF (docs/prevod-videa.md)
        _ => &["-preset", "10", "-crf", "32", "-svtav1-params", &mbr],
    };
    let mut out = vec!["-c:v".to_string(), encoder.to_string()];
    out.extend(v.iter().map(|s| s.to_string()));
    out.extend(["-g".to_string(), gop]);
    out
}

pub enum Converted {
    /// AV1 file to upload instead of the original.
    File(PathBuf),
    /// Upload the original (skipped, or the result was not worth it).
    Original,
    /// Every encoder failed: upload the original and probe encoders again next time.
    Failed,
    /// Auto-upload was paused: ffmpeg killed, convert again later.
    Stopped,
}

/// Convert a clip to AV1 (client/docs: "Postup" steps 3-6):
/// - skip originals under 5 Mbit/s, and AV1/HEVC up to 15 Mbit/s,
/// - check the output (ffmpeg exit 0, readable, duration within 0.5 s); when that
///   fails or the bitrate is far over the cap, try the next encoder,
/// - the output must be at most 80 % of the original, otherwise the original goes.
///
/// Sound as `sound_args` says, metadata kept, `+faststart`.
pub fn convert(input: &Path, id: &str, encoders: &[String], range: Option<(f64, f64)>, sound: Option<&Volumes>, progress: &dyn Fn(u8)) -> Converted {
    let Some(mut src) = probe(input) else {
        util::log(&format!("cannot read {}, uploading original", input.display()));
        return Converted::Original;
    };
    if let Some(why) = skip_reason(&src) {
        util::log(&format!("{} {why}, uploading original", input.display()));
        return Converted::Original;
    }
    if encoders.is_empty() {
        return Converted::Failed;
    }
    let mut old_size = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);
    // Only a part of the clip: compared with the same part of the original.
    let seek = match range {
        Some((s, e)) => {
            if let Some(d) = src.duration.filter(|d| *d > 0.0) {
                old_size = (old_size as f64 * ((e - s) / d).clamp(0.0, 1.0)) as u64;
            }
            src.duration = Some(e - s);
            vec!["-ss".to_string(), format!("{s:.3}"), "-t".to_string(), format!("{:.3}", e - s)]
        }
        None => Vec::new(),
    };
    let out = work_dir().join(format!("{id}.mp4"));
    for (i, enc) in encoders.iter().enumerate() {
        let started = util::now_unix();
        progress(0);
        let child = spawn(
            cmd()
                .args(["-nostats", "-progress", "pipe:1", "-y"])
                .args(&seek)
                .arg("-i")
                .arg(input)
                .args(["-map", "0:v:0"])
                .args(sound_args(&src.tracks, sound))
                .args(video_args(enc, &src))
                .args(["-map_metadata", "0", "-movflags", "+faststart"])
                .arg(&out)
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        );
        let ok = match child {
            Ok(mut child) => {
                // `-progress` prints `out_time_us=<us>` about twice a second.
                if let (Some(stdout), Some(total)) = (child.stdout.take(), src.duration.filter(|d| *d > 0.0)) {
                    let mut last = 0u8;
                    for line in std::io::BufRead::lines(std::io::BufReader::new(stdout)).map_while(Result::ok) {
                        if util::stopping() {
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = std::fs::remove_file(&out);
                            return Converted::Stopped;
                        }
                        if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                            let pct = (us / 1e6 / total * 100.0).clamp(0.0, 99.0) as u8;
                            if pct != last {
                                last = pct;
                                progress(pct);
                            }
                        }
                    }
                }
                child.wait().map(|s| s.success()).unwrap_or(false)
            }
            Err(_) => false,
        };
        let res = if ok { probe(&out).filter(|r| r.width > 0) } else { None };
        let Some(res) = res else {
            util::log(&format!("{enc} failed on {}", input.display()));
            let _ = std::fs::remove_file(&out);
            continue;
        };
        if let (Some(a), Some(b)) = (src.duration, res.duration) {
            if (a - b).abs() > MAX_DURATION_DIFF {
                util::log(&format!("{enc}: duration {b:.2} s instead of {a:.2} s"));
                let _ = std::fs::remove_file(&out);
                continue;
            }
        }
        // The last encoder's result is still better than a huge original.
        if i + 1 < encoders.len() && res.kbps.is_some_and(|k| k as f64 > cap_kbps(&src) as f64 * CAP_TOLERANCE) {
            util::log(&format!("{enc}: {} kbit/s, the cap is {}, trying the next encoder", res.kbps.unwrap_or(0), cap_kbps(&src)));
            let _ = std::fs::remove_file(&out);
            continue;
        }
        let new_size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(u64::MAX);
        if new_size as f64 > old_size as f64 * MAX_RATIO {
            util::log(&format!("{enc}: {old_size} -> {new_size} B is not worth it, uploading original"));
            let _ = std::fs::remove_file(&out);
            return Converted::Original;
        }
        util::log(&format!(
            "{enc} {} {old_size} -> {new_size} B ({:.0} %) in {:.0} s",
            input.display(),
            new_size as f64 * 100.0 / old_size.max(1) as f64,
            util::now_unix() - started
        ));
        return Converted::File(out);
    }
    Converted::Failed
}

/// The party gets one sound: the mix, as recorded or as the user changed it in the player. Never the tracks alone, a
/// friend turned off there would still be in the file. Files of other programs keep all theirs.
fn sound_args(tracks: &[Track], volumes: Option<&Volumes>) -> Vec<String> {
    let list = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
    if tracks.is_empty() {
        return list(&["-map", "0:a?", "-c:a", "copy"]);
    }
    match tracks::filter(tracks, volumes) {
        Some(f) => list(&["-filter_complex", &f, "-map", "[a]", "-c:a", "aac", "-b:a", "192k"]),
        None => list(&["-map", "0:a:0", "-c:a", "copy"]),
    }
}

/// Does the file have to be written again before the party may get it?
pub fn has_tracks(input: &Path) -> bool {
    probe(input).is_some_and(|i| !i.tracks.is_empty())
}

/// The clip with the picture copied (no conversion), all of it or only `range`: that starts at the keyframe before
/// `range.0`, so it can be up to a keyframe interval longer. `None` when ffmpeg fails.
pub fn cut_copy(input: &Path, id: &str, range: Option<(f64, f64)>, sound: Option<&Volumes>) -> Option<PathBuf> {
    let part = range.map_or(Vec::new(), |(s, e)| vec!["-ss".to_string(), format!("{s:.3}"), "-t".into(), format!("{:.3}", e - s)]);
    let tracks = probe(input)?.tracks;
    let out = work_dir().join(format!("{id}-cut.mp4"));
    let ok = output(
        cmd()
            .arg("-y")
            .args(&part)
            .arg("-i")
            .arg(input)
            .args(["-map", "0:v:0", "-c:v", "copy"])
            .args(sound_args(&tracks, sound))
            .args(["-map_metadata", "0", "-movflags", "+faststart"])
            .arg(&out),
    )
    .map(|o| o.status.success())
    .unwrap_or(false);
    if ok && probe(&out).is_some_and(|i| i.width > 0) {
        return Some(out);
    }
    util::log(&format!("cutting {} failed", input.display()));
    let _ = std::fs::remove_file(&out);
    None
}

pub fn work_dir() -> PathBuf {
    let d = util::data_dir().join("encoded");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Thumbnail as (bytes, extension): the animated GIF, or a JPEG frame when no
/// GIF fits the limit.
pub fn thumbnail(input: &Path, duration: f64, gif_start: Option<f64>) -> Option<(Vec<u8>, &'static str)> {
    if let Some(g) = crate::gif::make(input, duration, gif_start) {
        return Some((g, "gif"));
    }
    jpeg(input, duration).map(|j| (j, "jpg"))
}

/// JPEG frame (640 px wide, under 1 MiB) from about a second into the clip.
fn jpeg(input: &Path, duration: f64) -> Option<Vec<u8>> {
    frame(input, (duration / 2.0).min(1.0))
}

/// JPEG frame (640 px wide, under 1 MiB) at `at` seconds.
pub fn frame(input: &Path, at: f64) -> Option<Vec<u8>> {
    let at = format!("{:.3}", at.max(0.0));
    let out = output(
        cmd()
            .args(["-ss", &at, "-i"])
            .arg(input)
            .args(["-frames:v", "1", "-vf", "scale=640:-2", "-q:v", "5", "-f", "image2", "-c:v", "mjpeg", "pipe:1"])
            .stderr(Stdio::null()),
    )
    .ok()?;
    (out.status.success() && !out.stdout.is_empty() && out.stdout.len() < 1024 * 1024).then_some(out.stdout)
}

/// Remove encoded files that no queued clip points to (left over after a crash or "ignore").
pub fn cleanup(keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(work_dir()) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if !keep.contains(&p) {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pausing auto-upload kills a running conversion (needs ffmpeg with libx264 + libsvtav1 on PATH).
    #[test]
    #[ignore]
    fn pause_stops_conversion() {
        let dir = std::env::temp_dir().join(format!("cs-stop-{}", util::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("in.mp4");
        let ok = Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=60:d=40", "-c:v", "libx264", "-b:v", "20M", "-preset", "ultrafast"])
            .arg(&src)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let t = std::thread::spawn({
            let src = src.clone();
            move || convert(&src, "stoptest", &["libsvtav1".to_string()], None, None, &|_| {})
        });
        std::thread::sleep(std::time::Duration::from_secs(3));
        let at = std::time::Instant::now();
        util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
        let r = t.join().unwrap();
        util::STOP.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(r, Converted::Stopped), "not stopped");
        assert!(at.elapsed().as_secs() < 3, "took {:?}", at.elapsed());
        assert!(!work_dir().join("stoptest.mp4").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every ffmpeg runs in the kill-on-close job, so it cannot outlive the daemon.
    #[test]
    fn children_run_in_the_job() {
        let mut child = spawn(Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).creation_flags(CREATE_NO_WINDOW)).unwrap();
        let mut inside = 0;
        // SAFETY: both handles are open, and `inside` is a valid place for the result.
        let ok = unsafe { windows_sys::Win32::System::JobObjects::IsProcessInJob(child.as_raw_handle() as _, job() as _, &mut inside) };
        let _ = child.kill();
        assert!(ok != 0 && inside != 0);
    }

    #[test]
    fn parses_ffmpeg_info() {
        let text = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':\n  Duration: 00:01:40.02, start: 0.000000, bitrate: 9876 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1728x1080 [SAR 1:1 DAR 8:5], 9700 kb/s, 59.94 fps, 60 tbr\n  Stream #0:1: Audio: aac\n";
        let i = parse_info(text).unwrap();
        assert_eq!((i.codec.as_str(), i.width, i.height, i.kbps), ("h264", 1728, 1080, Some(9876)));
        assert!((i.fps - 59.94).abs() < 1e-9 && (i.duration.unwrap() - 100.02).abs() < 1e-9);
    }

    /// Real clip: `CLIPSHARE_TEST_CLIP=<mp4> cargo test -- --ignored convert_clip`.
    #[test]
    #[ignore]
    fn convert_clip() {
        let clip = PathBuf::from(std::env::var("CLIPSHARE_TEST_CLIP").unwrap());
        forget();
        let list = encoders_for(None);
        println!("encoders {list:?}, source {:?}", probe(&clip));
        match convert(&clip, "test", &list, None, None, &|_| {}) {
            Converted::File(f) => println!("converted {:?}", probe(&f)),
            Converted::Original => println!("original"),
            Converted::Failed => println!("failed"),
            Converted::Stopped => println!("stopped"),
        }
    }

    /// Clip of the own recorder with more tracks: `CLIPSHARE_TEST_CLIP=<mp4> cargo test -- --ignored party_gets_one`.
    #[test]
    #[ignore]
    fn party_gets_one_sound() {
        let clip = PathBuf::from(std::env::var("CLIPSHARE_TEST_CLIP").unwrap());
        let i = probe(&clip).unwrap();
        println!("{:?}", i.tracks);
        assert!(has_tracks(&clip));
        let quiet: Volumes = i.tracks.iter().map(|t| (t.kind.to_string(), 0)).collect();
        for (name, range, sound) in [("whole", None, None), ("part", Some((1.5, 4.0)), None), ("mixed", Some((1.5, 4.0)), Some(&quiet))] {
            let out = cut_copy(&clip, &format!("test-{name}"), range, sound).unwrap();
            let text = String::from_utf8_lossy(&spawn(base_cmd().arg("-i").arg(&out).stderr(Stdio::piped())).unwrap().wait_with_output().unwrap().stderr).into_owned();
            println!("{name}: {} {:?}", out.display(), probe(&out).unwrap());
            assert_eq!(text.matches(" Audio:").count(), 1);
        }
    }

    #[test]
    fn manual_encoder_goes_first() {
        let args = video_args("av1_nvenc", &info("h264", 1080, 60.0, 50_000));
        assert_eq!(&args[..2], ["-c:v", "av1_nvenc"]);
        assert_eq!(&args[args.len() - 2..], ["-g", "120"]);
    }

    fn info(codec: &str, height: u32, fps: f64, kbps: u32) -> Info {
        Info { codec: codec.into(), width: height * 16 / 9, height, fps, kbps: Some(kbps), duration: Some(60.0), ..Info::default() }
    }

    /// A big AV1/HEVC recording (AMD Adrenalin: 1080p120 AV1, 32 Mbit/s) is converted, a small one is not.
    #[test]
    fn skips_only_small_originals() {
        assert!(skip_reason(&info("av1", 1080, 120.0, 32_154)).is_none());
        assert!(skip_reason(&info("hevc", 1440, 60.0, 50_000)).is_none());
        assert!(skip_reason(&info("av1", 1080, 60.0, 15_000)).is_some());
        assert!(skip_reason(&Info { kbps: None, ..info("hevc", 1080, 60.0, 0) }).is_some());
        assert!(skip_reason(&info("h264", 1080, 60.0, 4_999)).is_some());
        assert!(skip_reason(&info("h264", 1080, 60.0, 9_000)).is_none());
    }

    #[test]
    fn cap_follows_resolution_and_fps() {
        assert_eq!(cap_kbps(&info("h264", 1080, 60.0, 0)), 10_000);
        assert_eq!(cap_kbps(&info("h264", 1080, 0.0, 0)), 10_000);
        assert_eq!(cap_kbps(&info("h264", 1080, 120.0, 0)), 12_000);
        assert_eq!(cap_kbps(&info("h264", 1440, 60.0, 0)), 12_000);
        for e in ENCODERS {
            let args = video_args(e, &info("av1", 1080, 120.0, 32_000)).join(" ");
            assert!(args.contains("12000") && args.ends_with("-g 240"), "{args}");
        }
    }
}
