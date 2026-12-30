//! The own recorder: `clipshare-capture.exe --ipc` next to this exe (docs/recorder.md part 15).
//! A separate process: a crash of the GPU driver or the encoder takes down only the recorder, and a pause gives
//! back all of its memory. It runs inside the same job as ffmpeg, so it ends with the daemon.
//! Talk is JSON lines on its stdout and plain commands on its stdin; a thread reads stdout and posts each line
//! to the window. End of stdout = the process ended (no polling, no timer).

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};

use crate::config::{self, Recording};
use crate::msg;
use crate::util;

/// As in the recorder (`sound::MAX_VOLUME`).
const MAX_VOLUME: u32 = 100;
/// As in the recorder (`audio::MAX_MIX`).
const MAX_MIX: u32 = 200;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What the recorder reported, with the number of the run it belongs to (older runs are ignored).
#[derive(Debug, PartialEq)]
pub enum Event {
    /// Recording runs. `moved` = the default F8 was taken, so `key` is F9 or F7.
    Ready { key: String, moved: bool, codec: String, fps: u64, bitrate: u64 },
    /// A key is set (`slot`: `clip`, `long`, `party`); `None` = the slot has no key.
    Key { slot: String, key: Option<String>, moved: bool },
    /// The key is taken. For `clip` the old one stays, the other two have none.
    KeyFailed { slot: String, code: String },
    /// A clip is saved and complete under its final name.
    Saved { slot: String, path: PathBuf, start_ms: i64, end_ms: i64 },
    /// A key press saved nothing (`too_soon`, `nothing_new`, `empty`, `write`). No sound played.
    Skipped { reason: String, detail: String },
    /// Is the microphone recorded? `false` = it should be, but there is none or Windows does not let programs use it.
    Microphone { ok: bool },
    /// Programs that have a sound open now. One of them may be the game, the recorder wants to know (`game <pid>`).
    Playing { pids: Vec<u32> },
    /// Another monitor should be recorded now: the chosen one was plugged in or out, or the primary one is another.
    MonitorChanged,
    /// The own sound cannot be used, the default one plays.
    SoundFailed,
    /// The recorder cannot run: `key_taken`, `keys_taken`, `key_unknown`, `no_encoder`, `no_monitor`, `media_foundation`...
    /// `detail` is only for the log.
    Error { code: String, detail: String },
    /// The process ended.
    Exited,
}

/// Errors after which starting again does not help until the user changes something.
pub fn is_final(code: &str) -> bool {
    matches!(code, "key_taken" | "keys_taken" | "key_unknown" | "no_encoder" | "media_foundation" | "options")
}

/// Seconds to wait before another try after `no_encoder` on a PC where recording has worked: the encoder is gone while
/// the graphics driver is being updated and comes back later. `tries` = how many there were. Then it waits for a
/// change of the monitors or the settings.
pub fn encoder_retry(tries: u32) -> Option<u32> {
    [10, 30, 60, 120, 300, 600].get(tries as usize).copied()
}

/// Party clips are not done yet: the server cannot ask the others for theirs. Until then their key is not taken, the
/// settings only keep it.
const PARTY_CLIP: bool = false;

fn party_key(r: &Recording) -> Option<String> {
    r.party_key.clone().filter(|_| PARTY_CLIP)
}

pub fn parse(line: &str) -> Option<Event> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let flag = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    let number = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
    Some(match v.get("ev")?.as_str()? {
        "ready" => Event::Ready { key: text("key"), moved: flag("moved"), codec: text("codec"), fps: number("fps"), bitrate: number("bitrate") },
        "key" => Event::Key { slot: text("slot"), key: v.get("key").and_then(|k| k.as_str()).map(String::from), moved: flag("moved") },
        "key_failed" => Event::KeyFailed { slot: text("slot"), code: text("code") },
        "saved" => Event::Saved {
            slot: text("slot"),
            path: PathBuf::from(text("path")),
            start_ms: v.get("start_ms")?.as_i64()?,
            end_ms: v.get("end_ms")?.as_i64()?,
        },
        "skipped" => Event::Skipped { reason: text("reason"), detail: text("detail") },
        "microphone" => Event::Microphone { ok: flag("ok") },
        "playing" => Event::Playing { pids: v.get("pids")?.as_array()?.iter().filter_map(|p| p.as_u64().map(|p| p as u32)).collect() },
        "monitor_changed" => Event::MonitorChanged,
        "sound_failed" => Event::SoundFailed,
        "error" => Event::Error { code: text("code"), detail: text("detail") },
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
    let mut want = |name: &str, value: u32| a.extend([name.to_string(), value.to_string()]);
    match r.prefer.as_str() {
        "game" => {
            want("--fps", 60);
            want("--height", 720);
            want("--bitrate", 7);
        }
        "custom" => {
            if r.fps > 0 {
                want("--fps", r.fps.clamp(24, 240));
            }
            if r.height > 0 {
                want("--height", r.height.clamp(360, 4320));
            }
            if r.bitrate > 0 {
                want("--bitrate", r.bitrate.clamp(2, 100));
            }
            if let Some(c) = r.codec.as_ref().filter(|c| matches!(c.as_str(), "av1" | "hevc" | "h264")) {
                a.extend(["--codec".into(), c.clone()]);
            }
        }
        // The size of the screen, the recorder picks the best codec and the bitrate for it. Never more than 60 FPS: a
        // 240 Hz monitor would make clips several times bigger that nobody sees the difference in.
        _ => want("--fps", 60),
    }
    if let Some(id) = &r.monitor {
        a.extend(["--monitor".into(), id.clone()]);
    }
    if let Some(k) = &r.key {
        a.extend(["--key".into(), k.clone()]);
    }
    if let Some(k) = &r.long_key {
        a.extend(["--long-key".into(), k.clone(), "--long-len".into(), r.long_len.clamp(5, 900).to_string()]);
    }
    if let Some(k) = party_key(r) {
        a.extend(["--party-key".into(), k]);
    }
    if !r.microphone {
        a.push("--no-mic".into());
    }
    if let Some(id) = &r.mic_device {
        a.extend(["--mic".into(), id.clone()]);
    }
    if r.tracks {
        a.push("--tracks".into());
    }
    a.extend(["--mix".into(), mix(r)]);
    let (sound, party) = sounds(r);
    a.extend(["--sound".into(), sound, "--party-sound".into(), party, "--volume".into(), r.volume.min(MAX_VOLUME).to_string()]);
    a
}

pub struct Recorder {
    stdin: Option<ChildStdin>,
}

impl Recorder {
    /// A command for the running recorder (`read_commands` in capture/src/main.rs).
    pub fn send(&mut self, line: &str) {
        if let Some(stdin) = &mut self.stdin {
            let _ = stdin.write_all(format!("{line}\n").as_bytes());
        }
    }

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

/// The sounds after a clip and a party clip as the recorder takes them: a built-in id, `mix-<seed>` or a path.
/// Without the file (somebody emptied the folder) it is the built-in one, not silence.
fn sounds(r: &Recording) -> (String, String) {
    let pick = |id: &str, default: &str| match id.strip_prefix("file:") {
        Some(_) => {
            let path = config::sound_file(id).map(|f| sounds_dir().join(f)).filter(|p| p.is_file());
            path.map_or(default.into(), |p| p.to_string_lossy().into_owned())
        }
        None => id.to_string(),
    };
    (pick(&r.sound, "clipshare"), pick(&r.party_sound, "party"))
}

fn mix(r: &Recording) -> String {
    [r.computer_volume, r.voice_volume, r.mic_volume].map(|v| v.min(MAX_MIX).to_string()).join(",")
}

/// How to bring a running recorder from `old` to `new`: lines for its stdin (the buffer stays), or `None` when it
/// has to start again. What only the upload uses (`send_len`, `game_only`) changes nothing.
pub fn live_changes(old: &Recording, new: &Recording) -> Option<Vec<String>> {
    // What a running recorder cannot change. A long clip needs a longer buffer, its key alone does not.
    let fixed = |r: &Recording| {
        let d = Recording::default();
        let long_key = r.long_key.as_ref().map(|_| String::new());
        let same = Recording { key: None, long_key, party_key: None, microphone: true, mic_device: None, ..r.clone() };
        let same = Recording { computer_volume: 100, voice_volume: 100, mic_volume: 100, tracks: false, sound: d.sound, party_sound: d.party_sound, volume: 0, ..same };
        args(&same, Path::new(""))
    };
    if fixed(old) != fixed(new) {
        return None;
    }
    let mut lines = Vec::new();
    for (before, now) in key_lines(old).into_iter().zip(key_lines(new)) {
        if before != now {
            lines.push(now);
        }
    }
    for (before, now) in sound_lines(old).into_iter().zip(sound_lines(new)) {
        if before != now {
            lines.push(now);
        }
    }
    if mix(old) != mix(new) {
        lines.push(format!("mix {}", mix(new)));
    }
    if old.tracks != new.tracks {
        lines.push(format!("tracks {}", if new.tracks { "on" } else { "off" }));
    }
    let mic = |r: &Recording| if r.microphone { format!("mic {}", r.mic_device.as_deref().unwrap_or("default")) } else { "mic off".into() };
    if mic(old) != mic(new) {
        lines.push(mic(new));
    }
    Some(lines)
}

/// Lines that set all three keys: the clip, the long clip, the party clip.
pub fn key_lines(r: &Recording) -> [String; 3] {
    let line = |slot: &str, key: &Option<String>| key.as_ref().map_or(format!("key {slot}"), |k| format!("key {slot} {k}"));
    [line("clip", &r.key), line("long", &r.long_key), line("party", &party_key(r))]
}

fn sound_lines(r: &Recording) -> [String; 2] {
    let (sound, party) = sounds(r);
    let volume = r.volume.min(MAX_VOLUME);
    [format!("sound clip {volume} {sound}"), format!("sound party {volume} {party}")]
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
        let saved = parse(r#"{"ev":"saved","slot":"long","path":"C:\\Videa\\Clipshare 1.mp4","start_ms":1000,"end_ms":31000,"size":5,"follows":false}"#);
        assert_eq!(saved, Some(Event::Saved { slot: "long".into(), path: "C:\\Videa\\Clipshare 1.mp4".into(), start_ms: 1000, end_ms: 31000 }));
        let ready = parse(r#"{"ev":"ready","key":"F9","moved":true,"codec":"HEVC","codec_id":"hevc","fps":75,"bitrate":18000000}"#);
        assert_eq!(ready, Some(Event::Ready { key: "F9".into(), moved: true, codec: "HEVC".into(), fps: 75, bitrate: 18_000_000 }));
        assert_eq!(parse(r#"{"ev":"error","code":"no_encoder","detail":"x"}"#), Some(Event::Error { code: "no_encoder".into(), detail: "x".into() }));
        let key = parse(r#"{"ev":"key","slot":"clip","key":"Ctrl+F8","moved":false}"#);
        assert_eq!(key, Some(Event::Key { slot: "clip".into(), key: Some("Ctrl+F8".into()), moved: false }));
        assert_eq!(parse(r#"{"ev":"key","slot":"long","key":null,"moved":false}"#), Some(Event::Key { slot: "long".into(), key: None, moved: false }));
        assert_eq!(parse(r#"{"ev":"playing","pids":[12,3456]}"#), Some(Event::Playing { pids: vec![12, 3456] }));
        assert_eq!(parse(r#"{"ev":"monitor_changed"}"#), Some(Event::MonitorChanged));
        let skipped = parse(r#"{"ev":"skipped","reason":"write","detail":"plno"}"#);
        assert_eq!(skipped, Some(Event::Skipped { reason: "write".into(), detail: "plno".into() }));
        assert_eq!(parse(r#"{"ev":"microphone","ok":false}"#), Some(Event::Microphone { ok: false }));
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
        assert_eq!(with(|r| r.long_len = 300), None);
        assert_eq!(with(|r| r.long_key = None), None, "no long clip, a shorter buffer");
        assert_eq!(with(|r| r.long_was = Some("Ctrl+F5".into())), Some(vec![]), "only remembered");
        assert_eq!(with(|r| r.prefer = "game".into()), None);
        assert_eq!(with(|r| r.monitor = Some("id".into())), None);
        assert_eq!(with(|r| { r.prefer = "custom".into(); r.height = 720 }), None);
        assert_eq!(with(|r| r.height = 720), Some(vec![]), "custom values wait until custom is on");
        assert_eq!(with(|r| { r.send_len = None; r.game_only = true }), Some(vec![]));
        let one = |line: &str| Some(vec![line.to_string()]);
        assert_eq!(with(|r| r.key = Some("Ctrl+F9".into())), one("key clip Ctrl+F9"));
        assert_eq!(with(|r| r.long_key = Some("F10".into())), one("key long F10"));
        assert_eq!(with(|r| r.party_key = None), Some(vec![]), "party clips are not done yet");
        assert_eq!(with(|r| r.sound = "mince".into()), one("sound clip 70 mince"));
        assert_eq!(with(|r| r.party_sound = "klakson".into()), one("sound party 70 klakson"));
        assert_eq!(with(|r| r.voice_volume = 40), one("mix 100,40,100"));
        assert_eq!(with(|r| r.tracks = true), one("tracks on"));
        assert_eq!(with(|r| r.microphone = false), one("mic off"));
        assert_eq!(with(|r| r.mic_device = Some("{id}".into())), one("mic {id}"));
    }

    #[test]
    fn arguments_follow_settings() {
        let r = Recording { long_key: None, party_key: None, ..Recording::default() };
        let folder = Path::new("D:\\Klipy");
        let start = ["--ipc", "--out", "D:\\Klipy", "--len", "30", "--fps", "60"];
        let end = ["--mix", "100,100,100", "--sound", "clipshare", "--party-sound", "party", "--volume", "70"];
        assert_eq!(args(&r, folder), [&start[..], &end].concat(), "quality: the size of the screen, 60 FPS");
        let game = Recording { prefer: "game".into(), ..r.clone() };
        assert_eq!(args(&game, folder)[5..11], ["--fps", "60", "--height", "720", "--bitrate", "7"]);
        let custom = Recording { prefer: "custom".into(), fps: 30, height: 480, bitrate: 20, codec: Some("hevc".into()), ..r.clone() };
        assert_eq!(args(&custom, folder)[5..13], ["--fps", "30", "--height", "480", "--bitrate", "20", "--codec", "hevc"]);
        let second = Recording { monitor: Some(r"\\?\DISPLAY#A#2".into()), ..r.clone() };
        assert_eq!(args(&second, folder)[7..9], ["--monitor", r"\\?\DISPLAY#A#2"]);
        let keys = args(&Recording { key: Some("F10".into()), microphone: false, sound: "file:gone.wav".into(), volume: 200, ..Recording::default() }, folder);
        let has = |list: &[&str]| keys.windows(list.len()).any(|w| w == list);
        assert!(has(&["--key", "F10", "--long-key", "Ctrl+F8", "--long-len", "120", "--no-mic"]));
        assert!(has(&["--sound", "clipshare"]), "own sound without a file falls back to the default");
        assert!(has(&["--volume", "100"]), "older settings went up to 200");
    }
}
