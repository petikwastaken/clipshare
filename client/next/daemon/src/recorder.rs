//! The own recorder: `clipshare-capture.exe --ipc` next to this exe (docs/recorder.md part 15).
//! A separate process: a crash of the GPU driver or the encoder takes down only the recorder, and a pause gives
//! back all of its memory. It runs inside the same job as ffmpeg, so it ends with the daemon.
//! Talk is JSON lines on its stdout and plain commands on its stdin; a thread reads stdout and posts each line
//! to the window. End of stdout = the process ended (no polling, no timer).

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};

use crate::config::Recording;
use crate::msg;
use crate::util;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What the recorder reported, with the number of the run it belongs to (older runs are ignored).
#[derive(Debug, PartialEq)]
pub enum Event {
    /// Recording runs. `moved` = the default F8 was taken, so `key` is F9 or F7.
    Ready { key: String, moved: bool, codec: String },
    /// Another clip key is set while recording.
    Key { key: String, moved: bool },
    /// The new clip key is taken, the old one stays.
    KeyFailed { code: String },
    /// A clip is saved and complete under its final name.
    Saved { path: PathBuf, start_ms: i64, end_ms: i64 },
    /// A key press saved nothing (`too_soon`, `nothing_new`, `empty`, `write`). No sound played.
    Skipped { reason: String },
    /// The own sound cannot be used, the default one plays.
    SoundFailed,
    /// The recorder cannot run: `key_taken`, `keys_taken`, `key_unknown`, `no_encoder`, `no_monitor`, `media_foundation`...
    Error { code: String },
    /// The process ended.
    Exited,
}

/// Errors after which starting again does not help until the user changes something.
pub fn is_final(code: &str) -> bool {
    matches!(code, "key_taken" | "keys_taken" | "key_unknown" | "no_encoder" | "media_foundation" | "options")
}

pub fn parse(line: &str) -> Option<Event> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    Some(match v.get("ev")?.as_str()? {
        "ready" => Event::Ready { key: text("key"), moved: v.get("moved").and_then(|x| x.as_bool()).unwrap_or(false), codec: text("codec") },
        "key" => Event::Key { key: text("key"), moved: v.get("moved").and_then(|x| x.as_bool()).unwrap_or(false) },
        "key_failed" => Event::KeyFailed { code: text("code") },
        "saved" => Event::Saved {
            path: PathBuf::from(text("path")),
            start_ms: v.get("start_ms")?.as_i64()?,
            end_ms: v.get("end_ms")?.as_i64()?,
        },
        "skipped" => Event::Skipped { reason: text("reason") },
        "sound_failed" => Event::SoundFailed,
        "error" => Event::Error { code: text("code") },
        _ => return None,
    })
}

/// Where the own sound is kept (copied there, so it survives deleting the original).
pub fn sounds_dir() -> PathBuf {
    util::data_dir().join("sounds")
}

pub fn exe() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.join("clipshare-capture.exe");
    p.exists().then_some(p)
}

/// Arguments for the recorder from the settings.
pub fn args(r: &Recording, folder: &Path) -> Vec<String> {
    let mut a: Vec<String> = vec!["--ipc".into(), "--out".into(), folder.to_string_lossy().into(), "--len".into(), r.len.clamp(5, 900).to_string()];
    a.extend(["--prefer".into(), if r.prefer == "game" { "game" } else { "clip" }.into()]);
    if !r.microphone {
        a.push("--no-mic".into());
    }
    if let Some(k) = &r.key {
        a.extend(["--key".into(), k.clone()]);
    }
    a.extend(["--sound".into(), sound_arg(r), "--volume".into(), r.volume.min(100).to_string()]);
    a
}

pub struct Recorder {
    stdin: Option<ChildStdin>,
}

impl Recorder {
    /// Starts the recorder; its events come to `hwnd` as `WM_RECORDER` with (`run`, `Event`).
    pub fn start(hwnd: usize, run: u32, r: &Recording, folder: &Path) -> Result<Recorder, String> {
        let exe = exe().ok_or("clipshare-capture.exe not found")?;
        let mut cmd = Command::new(exe);
        cmd.args(args(r, folder)).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
        let mut child = crate::transcode::spawn(&mut cmd).map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stdin = child.stdin.take();
        let reader = std::thread::Builder::new().name("recorder".into()).spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                match parse(&line) {
                    Some(ev) => msg::post(hwnd, msg::WM_RECORDER, (run, ev)),
                    None => util::log(&format!("recorder: {line}")),
                }
            }
            let code = child.wait().ok().and_then(|s| s.code());
            util::log(&format!("recorder ended ({code:?})"));
            msg::post(hwnd, msg::WM_RECORDER, (run, Event::Exited));
        });
        reader.map_err(|e| e.to_string())?;
        Ok(Recorder { stdin })
    }
}

/// The sound as the recorder takes it: a built-in id or a path.
fn sound_arg(r: &Recording) -> String {
    match (r.sound.as_str(), &r.own_sound) {
        ("own", Some(name)) => sounds_dir().join(name).to_string_lossy().into_owned(),
        ("own", None) => "ping".into(),
        (s, _) => s.to_string(),
    }
}

/// How to bring a running recorder from `old` to `new`: lines for its stdin (the buffer stays), or `None` when it
/// has to start again. What only the upload uses (`send_len`, `game_only`) changes nothing.
pub fn live_changes(old: &Recording, new: &Recording) -> Option<Vec<String>> {
    if (old.len, &old.prefer, old.microphone) != (new.len, &new.prefer, new.microphone) {
        return None;
    }
    let mut lines = Vec::new();
    if old.key != new.key {
        lines.push(key_line(new));
    }
    if (sound_arg(old), old.volume) != (sound_arg(new), new.volume) {
        lines.push(format!("sound {} {}", new.volume.min(100), sound_arg(new)));
    }
    Some(lines)
}

pub fn key_line(r: &Recording) -> String {
    r.key.as_ref().map_or("key".into(), |k| format!("key {k}"))
}

impl Recorder {
    pub fn send(&mut self, line: &str) {
        if let Some(stdin) = &mut self.stdin {
            let _ = stdin.write_all(format!("{line}\n").as_bytes());
        }
    }
}

impl Drop for Recorder {
    /// Asks the recorder to end; closing stdin ends it too. Its buffer files go away with it.
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(b"quit\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_recorder_lines() {
        let saved = parse(r#"{"ev":"saved","path":"C:\\Videa\\Clipshare 1.mp4","start_ms":1000,"end_ms":31000,"size":5,"follows":false}"#);
        assert_eq!(saved, Some(Event::Saved { path: "C:\\Videa\\Clipshare 1.mp4".into(), start_ms: 1000, end_ms: 31000 }));
        assert_eq!(parse(r#"{"ev":"ready","key":"F9","moved":true,"codec":"HEVC"}"#), Some(Event::Ready { key: "F9".into(), moved: true, codec: "HEVC".into() }));
        assert_eq!(parse(r#"{"ev":"error","code":"no_encoder","detail":"x"}"#), Some(Event::Error { code: "no_encoder".into() }));
        assert_eq!(parse(r#"{"ev":"key","key":"Ctrl+F8","moved":false}"#), Some(Event::Key { key: "Ctrl+F8".into(), moved: false }));
        assert_eq!(parse(r#"{"ev":"stopped"}"#), None);
        assert_eq!(parse("nic"), None);
    }

    #[test]
    fn only_the_recording_itself_needs_a_restart() {
        let old = Recording::default();
        let with = |f: fn(&mut Recording)| {
            let mut r = old.clone();
            f(&mut r);
            live_changes(&old, &r)
        };
        assert_eq!(with(|r| r.len = 60), None);
        assert_eq!(with(|r| r.microphone = false), None);
        assert_eq!(with(|r| { r.send_len = None; r.game_only = true }), Some(vec![]));
        assert_eq!(with(|r| r.key = Some("Ctrl+F8".into())), Some(vec!["key Ctrl+F8".to_string()]));
        assert_eq!(with(|r| { r.sound = "cink".into(); r.volume = 40 }), Some(vec!["sound 40 cink".to_string()]));
    }

    #[test]
    fn arguments_follow_settings() {
        let mut r = Recording::default();
        let a = args(&r, Path::new("D:\\Klipy"));
        assert_eq!(a, ["--ipc", "--out", "D:\\Klipy", "--len", "30", "--prefer", "clip", "--sound", "ping", "--volume", "100"]);
        r.microphone = false;
        r.key = Some("Ctrl+F8".into());
        r.sound = "own".into();
        let a = args(&r, Path::new("D:\\Klipy"));
        assert!(a.contains(&"--no-mic".to_string()) && a.contains(&"Ctrl+F8".to_string()));
        assert_eq!(a[a.len() - 3], "ping", "own sound without a file falls back to the default");
    }
}
