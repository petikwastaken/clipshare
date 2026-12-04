//! AV1 encode and GIF thumbnail through ffmpeg.exe (next to clipshare.exe, or on PATH).
//! Runs only on the upload thread after the game ended, at idle priority, so a
//! game started meanwhile still gets the CPU first.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::util;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;

/// Hardware encoders first (NVIDIA RTX 40+, AMD RX 7000+, Intel Arc), then the CPU one.
const ENCODERS: &[&str] = &["av1_nvenc", "av1_amf", "av1_qsv", "libsvtav1"];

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

pub fn cmd() -> Command {
    let mut c = base_cmd();
    c.args(["-loglevel", "error"]);
    c
}

/// First AV1 encoder that actually works on this PC (a listed encoder can still
/// fail without the right GPU). `None` when ffmpeg is missing or none works.
pub fn probe_encoder() -> Option<String> {
    for enc in ENCODERS {
        let ok = cmd()
            .args(["-f", "lavfi", "-i", "color=c=black:s=320x240:d=0.2", "-frames:v", "3", "-c:v", enc, "-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            util::log(&format!("AV1 encoder: {enc}"));
            return Some(enc.to_string());
        }
    }
    util::log("no AV1 encoder (ffmpeg missing?), uploading originals");
    None
}

fn quality_args(encoder: &str) -> &'static [&'static str] {
    match encoder {
        "av1_nvenc" => &["-preset", "p5", "-rc", "vbr", "-cq", "32", "-b:v", "0"],
        "av1_amf" => &["-quality", "balanced", "-rc", "cqp", "-qp_i", "30", "-qp_p", "32"],
        "av1_qsv" => &["-preset", "medium", "-global_quality", "30"],
        _ => &["-preset", "8", "-crf", "34"],
    }
}

pub fn work_dir() -> PathBuf {
    let d = util::data_dir().join("encoded");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Encode `input` to AV1 (audio copied). Returns the new file, or `None` when
/// encoding failed or did not make the file smaller (then the original is uploaded).
pub fn encode(input: &Path, id: &str, encoder: &str) -> Option<PathBuf> {
    let out = work_dir().join(format!("{id}.mp4"));
    let started = util::now_unix();
    let status = cmd()
        .arg("-y")
        .arg("-i")
        .arg(input)
        .args(["-map", "0:v:0", "-map", "0:a?", "-c:v", encoder])
        .args(quality_args(encoder))
        .args(["-c:a", "copy", "-movflags", "+faststart"])
        .arg(&out)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let ok = status.map(|s| s.success()).unwrap_or(false);
    let new_size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    let old_size = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);
    if !ok || new_size == 0 || new_size >= old_size {
        util::log(&format!("AV1 encode not used for {} (ok={ok}, {old_size} -> {new_size} B)", input.display()));
        let _ = std::fs::remove_file(&out);
        return None;
    }
    util::log(&format!(
        "AV1 {} {old_size} -> {new_size} B in {:.0} s",
        input.display(),
        util::now_unix() - started
    ));
    Some(out)
}

/// Thumbnail as (bytes, extension): the animated GIF, or a JPEG frame when no
/// GIF fits the limit.
pub fn thumbnail(input: &Path, duration: f64) -> Option<(Vec<u8>, &'static str)> {
    if let Some(g) = crate::gif::make(input, duration) {
        return Some((g, "gif"));
    }
    jpeg(input, duration).map(|j| (j, "jpg"))
}

/// JPEG frame (640 px wide, under 1 MiB) from about a second into the clip.
fn jpeg(input: &Path, duration: f64) -> Option<Vec<u8>> {
    let at = format!("{:.2}", (duration / 2.0).min(1.0).max(0.0));
    let out = cmd()
        .args(["-ss", &at, "-i"])
        .arg(input)
        .args(["-frames:v", "1", "-vf", "scale=640:-2", "-q:v", "5", "-f", "image2", "-c:v", "mjpeg", "pipe:1"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && !out.stdout.is_empty() && out.stdout.len() < 1024 * 1024).then_some(out.stdout)
}

/// Remove encoded files that no queued clip points to (left over after a crash or "ignore").
pub fn cleanup(keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(work_dir()) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if !keep.iter().any(|k| *k == p) {
            let _ = std::fs::remove_file(p);
        }
    }
}
