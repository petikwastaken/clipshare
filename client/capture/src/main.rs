//! Recorder (docs/recorder.md): the whole screen goes to a short buffer all the time, a key press saves the
//! last seconds as MP4. No window, no network.
//! Two ways to run it:
//! - by hand from a console, to try and to measure it: Czech texts printed for a person,
//! - `--ipc` from the Clipshare daemon (docs/recorder.md, part 15): JSON lines on stdout with codes instead of
//!   texts (the window has them in `lang/`), commands on stdin (`read_commands`; closed stdin = quit).

mod audio;
mod buffer;
mod codec;
mod dda;
mod encoder;
mod mp4;
mod screen;
mod sound;
mod util;
mod video;

use buffer::Buffer;
use codec::Codec;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use util::{now, Event, SEC};
use video::{Choice, Monitor, Stats, Want};
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_LITE, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_APP, WM_HOTKEY, WM_QUIT};

const HELP: &str = "Clipshare Capture, nahrávání obrazovky pro Clipshare Client

Nahrává celou obrazovku do krátkého bufferu. Klávesa uloží posledních 30 sekund jako MP4.

  --key F8          klávesa, jde i Ctrl+F8, Alt+F10, Shift+F9 (bez volby F8, když je obsazená, F9 nebo F7)
  --len 30          délka klipu v sekundách
  --long-key <klávesa>   druhá klávesa, uloží delší klip
  --long-len 120    délka delšího klipu v sekundách
  --party-key <klávesa>  klávesa pro party clip (zatím uloží jen tenhle počítač)
  --out <složka>    kam ukládat (výchozí Videa\\Clipshare)
  --fps 60          snímková frekvence klipu, 24 až 240 (výchozí stejně jako monitor)
  --codec hevc      vynutit av1, hevc nebo h264 (výchozí první, který grafika umí)
  --bitrate 15      datový tok v Mbit/s (výchozí podle rozlišení, kodeku a FPS)
  --height 1080     nejvýš tolik řádků v klipu (výchozí stejně jako obrazovka)
  --monitor 1       číslo monitoru, 1 je hlavní, nebo jeho id (vypíše --probe)
  --no-mic          bez mikrofonu
  --mic <id>        jiný než výchozí mikrofon (id vypíše --probe)
  --tracks          hra, Discord, ostatní programy a mikrofon i jako samostatné stopy
  --mix 100,100,100 hlasitost v klipu v procentech: počítač, Discord, mikrofon (nejvýš 200)
  --sound clipshare zvuk po uložení: clipshare, cvak, ticho, zpet, sklo, medaile, garmin, party, mix-<číslo>
                    (zamíchaný), off, nebo cesta k vlastnímu (nejvýš 5 s)
  --party-sound party    zvuk party clipu
  --volume 100      hlasitost zvuku v procentech
  --ipc             řízení z Clipshare Client (příkazy na stdin, JSON řádky na stdout)
  --capture dda     jak brát obraz: dda (Windows 10) nebo wgc (Windows 11), jinak se vybere samo
  --probe           vypsat kodeky, které grafika opravdu umí, obrazovku a mikrofony, a skončit
  --levels          průběžně vypisovat, jak hlasitý je počítač, Discord a mikrofon (konec: zavřený stdin)
  --probe-sound <cesta>  jen zkontrolovat vlastní zvuk a skončit
  --play-sound <zvuk>    jen přehrát zvuk (jméno nebo cesta, s --volume) a skončit
  --sound-length <cesta>  jen vypsat, kolik ms zvuku soubor má (i video)
  --cut-sound <cesta> --from <ms> --for <ms> --to <soubor.wav>  jen vystřihnout kus zvuku (nejvýš 5 s)";

/// NVIDIA and Medal users often have F8 for the same thing, then the next one is used.
const DEFAULT_KEYS: [&str; 3] = ["F8", "F9", "F7"];
/// Posted by the stdin thread in `--ipc` mode: save a clip as if the key (`Keys::id` in WPARAM) was pressed.
const WM_SAVE: u32 = WM_APP + 1;
/// Look at `KEY_REQUESTS`.
const WM_KEY: u32 = WM_APP + 2;
const WM_SCREENS: u32 = WM_APP + 3;

/// What a key saves. The number is the id of its hotkey.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Slot {
    Clip = 1,
    Long = 2,
    Party = 3,
}

impl Slot {
    const ALL: [Slot; 3] = [Slot::Clip, Slot::Long, Slot::Party];
    fn name(self) -> &'static str {
        match self {
            Slot::Clip => "clip",
            Slot::Long => "long",
            Slot::Party => "party",
        }
    }
    fn from_name(name: &str) -> Option<Slot> {
        Slot::ALL.into_iter().find(|s| s.name() == name)
    }
}

enum KeyRequest {
    /// Another key. `None` = automatic for a clip (`DEFAULT_KEYS`), no key for the other two.
    Use(Slot, Option<String>),
    /// The window picks a key: give all of them up, otherwise it would never see them pressed.
    Release,
}

static KEY_REQUESTS: Mutex<Vec<KeyRequest>> = Mutex::new(Vec::new());

struct Options {
    key: Option<String>,
    len: i64,
    long_key: Option<String>,
    long_len: i64,
    party_key: Option<String>,
    out: PathBuf,
    want: Want,
    /// Number from 1 or an id, see `video::pick`.
    monitor: String,
    mix: audio::Mix,
    sound: String,
    party_sound: String,
    volume: u32,
    ipc: bool,
    /// Take the screen by desktop duplication. `None` = only where Windows draws a border otherwise.
    dda: Option<bool>,
}

/// Why the recorder stopped. `code` is for the daemon, `text` for a person at the console.
#[derive(Debug)]
struct Fail {
    code: &'static str,
    text: String,
}

fn fail(code: &'static str, text: impl Into<String>) -> Fail {
    Fail { code, text: text.into() }
}

fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let videos = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Videos").join("Clipshare");
    let mut o = Options {
        key: None,
        len: 30,
        long_key: None,
        long_len: 120,
        party_key: None,
        out: videos,
        want: Want::default(),
        monitor: "1".into(),
        mix: audio::Mix::default(),
        sound: "clipshare".into(),
        party_sound: "party".into(),
        volume: 100,
        ipc: false,
        dda: None,
    };
    let mut args = args.into_iter();
    while let Some(name) = args.next() {
        match name.as_str() {
            "--no-mic" => o.mix.use_microphone = false,
            "--tracks" => o.mix.apart = true,
            "--ipc" => o.ipc = true,
            _ => {
                let value = args.next().ok_or(format!("Chybí hodnota pro {name}."))?;
                let number = |min: u32, max: u32| {
                    value.parse().ok().filter(|n| (min..=max).contains(n)).ok_or(format!("{name} musí být číslo od {min} do {max}."))
                };
                match name.as_str() {
                    "--key" => o.key = Some(value),
                    "--len" => o.len = number(5, 900)? as i64,
                    "--out" => o.out = value.into(),
                    "--long-key" => o.long_key = Some(value),
                    "--long-len" => o.long_len = number(5, 900)? as i64,
                    "--party-key" => o.party_key = Some(value),
                    "--fps" => o.want.fps = Some(number(24, video::MAX_FPS)?),
                    "--codec" => {
                        let codec = Codec::ALL.into_iter().find(|c| codec_id(*c).eq_ignore_ascii_case(&value));
                        o.want.codec = Some(codec.ok_or("--codec umí av1, hevc nebo h264.")?);
                    }
                    "--bitrate" => o.want.bitrate = Some(number(2, 100)? * 1_000_000),
                    "--height" => o.want.height = Some(number(360, 4320)?),
                    "--mic" => o.mix.device = Some(value),
                    "--mix" => set_volumes(&mut o.mix, &value).ok_or("--mix má být třeba 100,80,120 (počítač, Discord, mikrofon).")?,
                    "--monitor" => o.monitor = value,
                    "--capture" => {
                        o.dda = Some(match value.as_str() {
                            "dda" => true,
                            "wgc" => false,
                            _ => return Err("--capture umí dda nebo wgc.".into()),
                        })
                    }
                    "--sound" => o.sound = value,
                    "--party-sound" => o.party_sound = value,
                    "--volume" => o.volume = number(0, sound::MAX_VOLUME)?,
                    _ => return Err(format!("Neznámá volba {name}.")),
                }
            }
        }
    }
    Ok(o)
}

/// `av1`, `hevc`, `h264`: as in the options and for the daemon.
fn codec_id(codec: Codec) -> String {
    codec.name().replace('.', "").to_lowercase()
}

/// "100,80,120" = computer, Discord, microphone in percent.
fn set_volumes(mix: &mut audio::Mix, text: &str) -> Option<()> {
    let v: Vec<u32> = text.split(',').map(|n| n.trim().parse().ok().filter(|n| *n <= audio::MAX_MIX)).collect::<Option<_>>()?;
    let [computer, voice, microphone] = v[..] else { return None };
    (mix.computer, mix.voice, mix.microphone) = (computer, voice, microphone);
    Some(())
}

/// Keys that have a name instead of one character (the window's key picker uses the same names).
const NAMED_KEYS: [(&str, u32); 29] = [
    ("SPACE", 0x20), ("PAGEUP", 0x21), ("PAGEDOWN", 0x22), ("END", 0x23), ("HOME", 0x24), ("LEFT", 0x25), ("UP", 0x26), ("RIGHT", 0x27),
    ("DOWN", 0x28), ("PRINTSCREEN", 0x2C), ("INSERT", 0x2D), ("DELETE", 0x2E), ("PAUSE", 0x13), ("SCROLLLOCK", 0x91), ("NUM0", 0x60),
    ("NUM1", 0x61), ("NUM2", 0x62), ("NUM3", 0x63), ("NUM4", 0x64), ("NUM5", 0x65), ("NUM6", 0x66), ("NUM7", 0x67), ("NUM8", 0x68),
    ("NUM9", 0x69), ("NUMSTAR", 0x6A), ("NUMPLUS", 0x6B), ("NUMMINUS", 0x6D), ("NUMDOT", 0x6E), ("NUMSLASH", 0x6F),
];

/// "Ctrl+F8" -> modifiers and virtual key. F1-F24, letters, digits and `NAMED_KEYS`.
fn parse_key(text: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut parts: Vec<String> = text.split('+').map(|p| p.trim().to_uppercase()).collect();
    let key = parts.pop()?;
    let mut modifiers = MOD_NOREPEAT;
    for part in parts {
        modifiers |= match part.as_str() {
            "CTRL" => MOD_CONTROL,
            "ALT" => MOD_ALT,
            "SHIFT" => MOD_SHIFT,
            _ => return None,
        };
    }
    if let Some((_, code)) = NAMED_KEYS.iter().find(|(name, _)| *name == key) {
        return Some((modifiers, *code));
    }
    let code = match key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        Some(n @ 1..=24) => 0x6F + n,
        Some(_) => return None,
        None if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => key.as_bytes()[0] as u32,
        None => return None,
    };
    Some((modifiers, code))
}

fn register(slot: Slot, text: &str) -> Result<String, Fail> {
    let (modifiers, key) = parse_key(text).ok_or(fail("key_unknown", format!("Klávesu {text} neznám. Zkus třeba F8 nebo Ctrl+F8.")))?;
    // SAFETY: no pointers. Called only from the main thread, which gets the messages of the key.
    unsafe { RegisterHotKey(None, slot as i32, modifiers, key) }
        .map_err(|_| fail("key_taken", format!("Klávesu {text} už používá jiný program. Vyber jinou, třeba --key F9.")))?;
    Ok(text.to_string())
}

fn unregister(slot: Slot) {
    // SAFETY: no pointers. Called only from the main thread, the one that registered the key.
    let _ = unsafe { UnregisterHotKey(None, slot as i32) };
}

/// The chosen key, or the first free one of `DEFAULT_KEYS`.
fn register_key(wanted: Option<&str>) -> Result<String, Fail> {
    match wanted {
        Some(key) => register(Slot::Clip, key),
        None => DEFAULT_KEYS.iter().find_map(|k| register(Slot::Clip, k).ok()).ok_or_else(|| {
            fail("keys_taken", "F8, F9 i F7 už používají jiné programy. Vyber jinou klávesu, třeba --key Ctrl+F8.")
        }),
    }
}

/// The key of a long or party clip. Without it recording goes on, so a failure is only told.
fn register_extra(slot: Slot, wanted: Option<&str>) {
    unregister(slot);
    let Some(key) = wanted else {
        return say("key", &[("slot", q(slot.name())), ("key", "null".into()), ("moved", "false".into())], String::new);
    };
    match register(slot, key) {
        Ok(key) => say("key", &[("slot", q(slot.name())), ("key", q(&key)), ("moved", "false".into())], || {
            format!("{key} uloží {}.", if slot == Slot::Long { "delší klip" } else { "party clip" })
        }),
        Err(e) => say("key_failed", &[("slot", q(slot.name())), ("code", q(e.code))], || e.text.clone()),
    }
}

/// Did the automatic choice have to skip F8?
fn moved(wanted: Option<&str>, key: &str) -> bool {
    wanted.is_none() && key != DEFAULT_KEYS[0]
}

// ---------- output: text for a person, or JSON lines for the daemon ----------

static IPC: AtomicBool = AtomicBool::new(false);

/// JSON string with the escapes JSON needs.
fn q(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One JSON line for the daemon: `ev` and fields whose values are already JSON.
fn line(ev: &str, fields: &[(&str, String)]) -> String {
    let mut out = format!("{{\"ev\":{}", q(ev));
    for (name, value) in fields {
        out.push_str(&format!(",{}:{value}", q(name)));
    }
    out.push('}');
    out
}

/// In `--ipc` mode sends the line, otherwise prints the text.
fn say(ev: &str, fields: &[(&str, String)], text: impl FnOnce() -> String) {
    let mut out = std::io::stdout().lock();
    let _ = if IPC.load(Relaxed) { writeln!(out, "{}", line(ev, fields)) } else { writeln!(out, "{}", text()) };
    let _ = out.flush();
}

/// Programs that have a sound open, for the daemon: it knows which one is a game and answers with `game <pid>`.
fn say_playing(pids: &[u32]) {
    if IPC.load(Relaxed) {
        let list: Vec<String> = pids.iter().map(u32::to_string).collect();
        say("playing", &[("pids", format!("[{}]", list.join(",")))], String::new);
    }
}

/// A chosen microphone that cannot be recorded (none is there, or Windows does not let programs use it).
fn say_microphone(there: bool) {
    say("microphone", &[("ok", there.to_string())], || if there { "Mikrofon se nahrává." } else { "Mikrofon se nenahrává, v klipu chybí." }.into());
}

fn comma(value: f64, digits: usize) -> String {
    format!("{value:.digits$}").replace('.', ",")
}

fn unix_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `--probe`: what the settings can offer on this PC. One JSON line. `rates` are the automatic bitrates in Mbit/s by
/// "<codec>/<height>/<fps>" (0 = as the screen), so the window can say how big a clip will be.
/// `monitor` is the one from the settings; all but `monitors` is about it, or about the primary one without it.
fn probe(monitor: &str) -> String {
    let monitors = video::monitors();
    let main = video::pick(&monitors, monitor).or(monitors.first());
    let codecs: Vec<String> = main.map(video::working_codecs).unwrap_or_default().into_iter().map(|c| q(&codec_id(c))).collect();
    let mut rates = Vec::new();
    for codec in Codec::ALL {
        for (height, fps) in [0, 1440, 1080, 720, 480].into_iter().flat_map(|h| [0, 120, 60, 30].map(|f| (h, f))) {
            let some = |n: u32| Some(n).filter(|n| *n > 0);
            let want = Want { height: some(height), fps: some(fps), ..Want::default() };
            if let Some(m) = main {
                rates.push(format!("\"{}/{height}/{fps}\":{}", codec_id(codec), want.shape(m, codec, video::MAX_FPS).bitrate / 1_000_000));
            }
        }
    }
    let microphones: Vec<String> = audio::microphones()
        .unwrap_or_default()
        .into_iter()
        .map(|m| format!("{{\"id\":{},\"name\":{},\"default\":{}}}", q(&m.id), q(&m.name), m.default))
        .collect();
    let screens: Vec<String> = monitors
        .iter()
        .map(|m| format!("{{\"id\":{},\"name\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{},\"hz\":{}}}", q(&m.id), q(&m.name), m.x, m.y, m.width, m.height, m.hz))
        .collect();
    let (width, height, hz) = main.map_or((0, 0, 0), |m| (m.width, m.height, m.hz));
    format!("{{\"codecs\":[{}],\"width\":{width},\"height\":{height},\"hz\":{hz},\"rates\":{{{}}},\"microphones\":[{}],\"monitors\":[{}]}}", codecs.join(","), rates.join(","), microphones.join(","), screens.join(","))
}

/// `--levels`: JSON lines for the moving bars in the settings, until stdin closes.
fn show_levels(device: Option<String>) {
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        std::process::exit(0);
    });
    let number = |v: Option<f32>| v.map_or("null".into(), |v| format!("{v:.3}"));
    let _ = audio::levels(device, |l| {
        let mut out = std::io::stdout().lock();
        let line = format!("{{\"computer\":{},\"voice\":{},\"microphone\":{}}}", number(l.computer), number(l.voice), number(l.microphone));
        writeln!(out, "{line}").and_then(|_| out.flush()).is_ok()
    });
}

/// `--probe-sound`: can this file be the sound after a clip? One JSON line, also at a console.
fn probe_sound(path: &str) -> bool {
    let result = sound::load(path, 100);
    let text = match &result {
        Ok(wav) => format!("{{\"ok\":true,\"ms\":{}}}", sound::length_ms(wav)),
        Err(sound::Problem::TooLong(ms)) => format!("{{\"ok\":false,\"code\":\"too_long\",\"ms\":{}}}", ms.map_or("null".into(), |m| m.to_string())),
        Err(sound::Problem::Unreadable(e)) => format!("{{\"ok\":false,\"code\":\"unreadable\",\"detail\":{}}}", q(e)),
    };
    println!("{text}");
    result.is_ok()
}

/// The sound chosen in the options; a bad own file falls back to the default one and says so.
fn pick_sound(slot: sound::Slot, name: &str, volume: u32) -> Option<Vec<u8>> {
    if name == "off" || volume == 0 {
        return None;
    }
    if let Some(wav) = sound::built_in(name, volume) {
        return Some(wav);
    }
    match sound::load(name, volume) {
        Ok(wav) => Some(wav),
        Err(problem) => {
            let code = if matches!(problem, sound::Problem::TooLong(_)) { "too_long" } else { "unreadable" };
            say("sound_failed", &[("code", q(code))], || format!("Vlastní zvuk nejde použít ({problem:?}), hraje výchozí."));
            sound::built_in(if slot == sound::Slot::Party { "party" } else { "clipshare" }, volume)
        }
    }
}

struct Saved {
    path: PathBuf,
    seconds: f64,
    size: u64,
    follows: bool,
}

/// Saves the clip that ended at `end`. The file appears under its final name only when it is complete.
fn save(buffer: &Buffer, dir: &Path, name: &str, end: i64, len: i64, after: i64) -> Result<Saved, (&'static str, String)> {
    let mut clip = buffer.clip(end, len, after, Duration::from_secs(3)).ok_or_else(|| if after > 0 && !buffer.stalled(end) {
        ("nothing_new", "od minulého klipu nepřibylo nic nového".to_string())
    } else {
        ("empty", "v bufferu zatím nic není".to_string())
    })?;
    clip.audio.iter_mut().for_each(|s| s.volume = audio::volume(s.track));
    let follows = clip.start - after < buffer::OVERLAP + SEC / 10 && after > 0;
    let created = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) + 2_082_844_800;
    let (part, path) = (dir.join(format!("{name}.part")), dir.join(format!("{name}.mp4")));
    let write = || -> std::io::Result<u64> {
        std::fs::create_dir_all(dir)?;
        let mut out = BufWriter::with_capacity(256 * 1024, std::fs::File::create(&part)?);
        let size = mp4::write(&mut out, &clip, created)?;
        out.flush()?;
        drop(out);
        std::fs::rename(&part, &path)?;
        Ok(size)
    };
    let size = write().map_err(|e| {
        let _ = std::fs::remove_file(&part);
        ("write", e.to_string())
    })?;
    Ok(Saved { path, seconds: (clip.end - clip.start) as f64 / SEC as f64, size, follows })
}

/// What is left of clips whose saving was cut (the PC was turned off): they cannot be played.
fn remove_unfinished(dir: &Path) {
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = file.file_name();
        let ours = name.to_str().is_some_and(|n| n.starts_with("Clipshare ") && n.ends_with(".part"));
        let old = || file.metadata().ok()?.modified().ok()?.elapsed().ok().filter(|e| e.as_secs() > 600);
        if ours && old().is_some() {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

fn record_video(choice: &Choice, wanted: &str, dda: bool, buffer: &Buffer, key_now: &AtomicBool, stats: &Stats, stop: &Event) {
    let mut failures = 0u32;
    loop {
        let started = Instant::now();
        // Handles change when a monitor is unplugged and plugged back.
        let monitors = video::monitors();
        let result = match video::pick(&monitors, wanted).or(monitors.first()) {
            Some(m) => video::record(choice, m.handle, dda, buffer, key_now, stats, stop),
            None => Err("není připojený žádný monitor".into()),
        };
        let Err(e) = result else { return };
        buffer.reset();
        failures = if started.elapsed() > Duration::from_secs(60) { 0 } else { failures + 1 };
        say("restart", &[("detail", q(&e.to_string()))], || format!("Nahrávání se přerušilo ({e}), spouštím ho znovu."));
        // A driver reset or a resolution change takes a moment. Repeated failures wait longer.
        if stop.wait((500 * failures.clamp(1, 20)).min(10_000)) {
            return;
        }
    }
}

static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);

fn post(message: u32, value: usize) {
    // SAFETY: no pointers in the message. When the thread is gone, the call only fails.
    let _ = unsafe { PostThreadMessageW(MAIN_THREAD.load(Relaxed), message, WPARAM(value), LPARAM(0)) };
}

unsafe extern "system" fn on_console_event(_: u32) -> BOOL {
    post(WM_QUIT, 0);
    true.into()
}

/// `--ipc`: commands from the daemon, one per line. A closed stdin (the daemon is gone) ends the recorder.
/// All but `quit` change or save something while the buffer stays:
/// `save [slot]`, `release`, `key <slot> [key]`, `sound <clip|party> <volume> <name>`, `mix 100,100,100`,
/// `mic off`, `mic default`, `mic <device id>`, `tracks on|off`, `game <pid>`, `game` (none runs), `screens` (a monitor
/// was added, removed or changed: answered by `monitor_changed` when another one should be recorded now).
fn read_commands() {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let (command, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        match command {
            "quit" => break,
            "save" => post(WM_SAVE, Slot::from_name(rest).unwrap_or(Slot::Clip) as usize),
            "screens" => post(WM_SCREENS, 0),
            "release" => request_key(KeyRequest::Release),
            "key" => {
                let (slot, key) = rest.split_once(' ').unwrap_or((rest, ""));
                if let Some(slot) = Slot::from_name(slot) {
                    request_key(KeyRequest::Use(slot, Some(key.to_string()).filter(|k| !k.is_empty())));
                }
            }
            "sound" => {
                let mut parts = rest.splitn(3, ' ');
                if let (Some(slot), Some(volume), Some(name)) = (parts.next(), parts.next(), parts.next()) {
                    let slot = if slot == "party" { sound::Slot::Party } else { sound::Slot::Clip };
                    sound::set(slot, pick_sound(slot, name, volume.parse().unwrap_or(100)));
                }
            }
            "mix" => audio::set_mix(|m| {
                let _ = set_volumes(m, rest);
            }),
            "tracks" => audio::set_mix(|m| m.apart = rest == "on"),
            "game" => audio::set_game(rest.parse().ok()),
            "mic" => audio::set_mix(|m| {
                m.use_microphone = rest != "off";
                m.device = Some(rest.to_string()).filter(|id| !matches!(id.as_str(), "" | "off" | "default"));
            }),
            _ => {}
        }
    }
    post(WM_QUIT, 0);
}

fn request_key(request: KeyRequest) {
    KEY_REQUESTS.lock().unwrap().push(request);
    post(WM_KEY, 0);
}

/// It records: how, and which key saves a clip.
fn say_ready(options: &Options, monitor: &Monitor, choice: &Choice, key: &str) {
    say(
        "ready",
        &[
            ("key", q(key)),
            ("moved", moved(options.key.as_deref(), key).to_string()),
            ("codec", q(choice.codec.name())),
            ("codec_id", q(&codec_id(choice.codec))),
            ("fps", choice.fps.to_string()),
            ("encoder", q(&choice.encoder)),
            ("width", monitor.width.to_string()),
            ("height", monitor.height.to_string()),
            ("bitrate", choice.bitrate.to_string()),
            ("microphone", options.mix.use_microphone.to_string()),
        ],
        || {
            let moved = if moved(options.key.as_deref(), key) {
                format!("{} už používá jiný program, klip proto uložíš klávesou {key}.\n", DEFAULT_KEYS[0])
            } else {
                String::new()
            };
            format!(
                "{moved}Nahrávám obrazovku {}×{}, {} FPS, {}, {} Mbit/s ({}).\nZvuk: počítač{}.\n{} uloží posledních {} s do {}. Konec: Ctrl+C.",
                monitor.width,
                monitor.height,
                choice.fps,
                choice.codec.name(),
                choice.bitrate / 1_000_000,
                choice.encoder,
                if options.mix.use_microphone { " a mikrofon" } else { ", bez mikrofonu" },
                key,
                options.len,
                options.out.display()
            )
        },
    );
}

/// How it went: how many frames of a moving picture are in the clips.
fn say_stopped(choice: &Choice, stats: &Stats, seconds: f64) {
    let get = |n: &std::sync::atomic::AtomicU64| n.load(Relaxed) as f64;
    let (moving, not_sent, late) = (get(&stats.moving).max(1.0), get(&stats.not_sent), get(&stats.late));
    let fps = choice.fps as f64;
    let missing = (not_sent + late) / moving;
    say(
        "stopped",
        &[("seconds", (seconds as u64).to_string()), ("fps", format!("{:.1}", fps * (1.0 - missing))), ("of", fps.to_string())],
        || {
            format!(
                "Konec. Nahrávalo se {} s, průměr {} Mbit/s.\nKdyž se obraz hýbal, měl klip {} FPS z {fps}. Chybělo {} % snímků: {} nedodala hra nebo Windows, {} nestihl recorder.",
                seconds as u64,
                comma(get(&stats.bytes) * 8.0 / seconds / 1e6, 1),
                comma(fps * (1.0 - missing), 1),
                comma(missing * 100.0, 1),
                not_sent,
                late,
            )
        },
    );
}

fn run(options: Options) -> Result<(), Fail> {
    // SAFETY: called once on the main thread. `on_console_event` is a function, so it never goes away.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(|e| fail("com", e.message()))?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)
            .map_err(|e| fail("media_foundation", format!("Chybí Media Foundation (Windows N bez Media Feature Pack): {}", e.message())))?;
        MAIN_THREAD.store(GetCurrentThreadId(), Relaxed);
        if !options.ipc {
            let _ = SetConsoleCtrlHandler(None, false); // a parent process may have turned Ctrl+C off
            let _ = SetConsoleCtrlHandler(Some(on_console_event), true);
        }
    }
    let mut wanted_key = options.key.clone();
    let key = register_key(wanted_key.as_deref())?;
    let monitors = video::monitors();
    let monitor: &Monitor = video::pick(&monitors, &options.monitor).or(if options.ipc { monitors.first() } else { None }).ok_or(fail(
        "no_monitor",
        format!("Monitor {} tu není.", options.monitor),
    ))?;
    let mut choice = video::choose(monitor, options.want);
    if choice.is_err() && options.ipc && options.want.codec.is_some() {
        // The format from the settings does not work here (another graphics card): the best one that does.
        choice = video::choose(monitor, Want { codec: None, ..options.want });
    }
    let choice = choice.map_err(|reasons| {
        fail(
            "no_encoder",
            format!(
                "Nahrávání se nespustilo: grafika neumí hardwarově kódovat video a kódování na procesoru by zpomalilo hru.\nZkoušel jsem:\n  {}",
                if reasons.is_empty() { "žádná grafika s hardwarovým kódováním".into() } else { reasons.join("\n  ") }
            ),
        )
    })?;
    sound::set(sound::Slot::Clip, pick_sound(sound::Slot::Clip, &options.sound, options.volume));
    sound::set(sound::Slot::Party, pick_sound(sound::Slot::Party, &options.party_sound, options.volume));
    audio::set_mix(|m| *m = options.mix.clone());
    // The buffer holds the longest clip any key can ask for.
    let long = options.long_len.max(options.len);
    let len = if options.long_key.is_some() { long } else { options.len } * SEC;
    let buffer = Buffer::new(std::env::temp_dir().join("clipshare-capture"), len).map_err(|e| fail("buffer", format!("Buffer nejde vytvořit: {e}")))?;
    let stats = Stats::default();
    let stop = Event::new(true).map_err(|e| fail("event", e.message()))?;
    let started = Instant::now();
    let key_now = AtomicBool::new(false);
    // End of the last saved clip: the next short one does not repeat it. And when each key was last used.
    let (last_end, mut last_press) = (AtomicI64::new(0), [0i64; 4]);
    let broken = AtomicBool::new(false);
    remove_unfinished(&options.out);

    say_ready(&options, monitor, &choice, &key);
    for (slot, key) in [(Slot::Long, &options.long_key), (Slot::Party, &options.party_key)] {
        if key.is_some() {
            register_extra(slot, key.as_deref());
        }
    }

    let dda = options.dda.unwrap_or_else(|| !screen::borderless());
    if dda {
        dda::watch_desktop();
    }
    let mut lost_key = None;
    std::thread::scope(|scope| {
        scope.spawn(|| record_video(&choice, &options.monitor, dda, &buffer, &key_now, &stats, &stop));
        scope.spawn(|| {
            if let Err(e) = audio::record(&buffer, &stop) {
                say("audio_stopped", &[("detail", q(&e.message()))], || {
                    format!("Zvuk se zastavil: {}. Ukonči recorder a spusť ho znovu.", e.message())
                });
                // Without it no clip can be saved. The daemon starts the recorder again.
                if options.ipc {
                    broken.store(true, Relaxed);
                    post(WM_QUIT, 0);
                }
            }
        });
        if options.ipc {
            // Not scoped: a blocking read of stdin cannot be interrupted, and the process ends anyway.
            std::thread::spawn(read_commands);
        }
        let mut message = MSG::default();
        // SAFETY: `message` is a valid place for the result.
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            if message.message == WM_KEY {
                for request in std::mem::take(&mut *KEY_REQUESTS.lock().unwrap()) {
                    let wanted = match request {
                        KeyRequest::Release => {
                            Slot::ALL.into_iter().for_each(unregister);
                            continue;
                        }
                        KeyRequest::Use(Slot::Clip, wanted) => wanted,
                        KeyRequest::Use(slot, wanted) => {
                            register_extra(slot, wanted.as_deref());
                            continue;
                        }
                    };
                    unregister(Slot::Clip);
                    match register_key(wanted.as_deref()) {
                        Ok(key) => {
                            wanted_key = wanted;
                            let moved = moved(wanted_key.as_deref(), &key).to_string();
                            say("key", &[("slot", q("clip")), ("key", q(&key)), ("moved", moved)], String::new);
                        }
                        // Back to the key before; when that one is gone too, recording without a key makes no sense.
                        Err(e) => match register_key(wanted_key.as_deref()) {
                            Ok(_) => say("key_failed", &[("slot", q("clip")), ("code", q(e.code))], String::new),
                            Err(e) => lost_key = Some(e),
                        },
                    }
                }
                if lost_key.is_some() {
                    break;
                }
                continue;
            }
            if message.message == WM_SCREENS {
                let now = video::monitors();
                if video::pick(&now, &options.monitor).or(now.first()).is_some_and(|m| m.id != monitor.id) {
                    say("monitor_changed", &[], String::new);
                }
                continue;
            }
            if message.message != WM_HOTKEY && message.message != WM_SAVE {
                continue;
            }
            let Some(slot) = Slot::ALL.into_iter().find(|s| *s as usize == message.wParam.0) else { continue };
            let (end, pressed) = (now(), SystemTime::now());
            // A double press would save a fraction of a second. No sound: only a saved clip has one.
            let before = if slot == Slot::Clip { last_end.load(Relaxed) } else { last_press[slot as usize] };
            if before > 0 && end - before < SEC {
                say("skipped", &[("reason", q("too_soon"))], || "Klip se neuložil: od minulého uplynula necelá sekunda.".into());
                continue;
            }
            last_press[slot as usize] = end;
            key_now.store(true, Relaxed);
            let before = last_end.swap(end, Relaxed);
            // A long or party clip is the whole moment, also when a part of it is already saved.
            let (after, len) = match slot {
                Slot::Clip => (before, options.len),
                Slot::Long => (0, long),
                Slot::Party => (0, options.len),
            };
            let len = len * SEC;
            // SAFETY: no conditions, the time comes back by value.
            let t = unsafe { GetLocalTime() };
            let name = format!(
                "Clipshare {:04}.{:02}.{:02} - {:02}.{:02}.{:02}.{:03}",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
            );
            let (buffer, dir, last_end, ipc) = (&buffer, &options.out, &last_end, options.ipc);
            scope.spawn(move || {
                let started = Instant::now();
                match save(buffer, dir, &name, end, len, after) {
                    Ok(saved) => {
                        sound::play(if slot == Slot::Party { sound::Slot::Party } else { sound::Slot::Clip });
                        let end_ms = unix_ms(pressed);
                        say(
                            "saved",
                            &[
                                ("slot", q(slot.name())),
                                ("path", q(&saved.path.to_string_lossy())),
                                ("start_ms", (end_ms - (saved.seconds * 1000.0).round() as i64).to_string()),
                                ("end_ms", end_ms.to_string()),
                                ("size", saved.size.to_string()),
                                ("follows", saved.follows.to_string()),
                            ],
                            || {
                                format!(
                                    "Uloženo {} ({} s{}, {} MB, hotovo za {} s)",
                                    saved.path.display(),
                                    comma(saved.seconds, 1),
                                    if saved.follows { ", navazuje na minulý klip" } else { "" },
                                    comma(saved.size as f64 / 1e6, 1),
                                    comma(started.elapsed().as_secs_f64(), 1),
                                )
                            },
                        );
                    }
                    Err((reason, text)) => {
                        // Nothing was saved, so the next clip has this moment too.
                        let _ = last_end.compare_exchange(end, before, Relaxed, Relaxed);
                        say("skipped", &[("reason", q(reason)), ("detail", q(&text))], || format!("Klip se neuložil: {text}"));
                        if ipc && buffer.stalled(end) {
                            // A thread is stuck in a driver, so it cannot be ended from here. The daemon starts the
                            // recorder again.
                            say("stuck", &[], String::new);
                            std::process::exit(1);
                        }
                    }
                }
            });
        }
        stop.set();
    });
    if let Some(e) = lost_key {
        return Err(e);
    }
    if broken.load(Relaxed) {
        return Err(fail("audio", "zvuk se zastavil"));
    }

    say_stopped(&choice, &stats, started.elapsed().as_secs_f64());
    Ok(())
}

/// COM and Media Foundation for the small tasks in `main` (`run` says exactly what is missing).
fn start_media() -> bool {
    // SAFETY: starting COM and Media Foundation has no conditions.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() && MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() }
}

/// Ends a small task: the exit code says whether it worked.
fn finish(worked: bool) -> ! {
    std::process::exit(if worked { 0 } else { 1 })
}

fn main() {
    // Otherwise Windows gives smaller sizes of monitors that are scaled (a 4K one at 150 % as 2560x1440).
    // SAFETY: no pointers, and no window exists yet.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let after = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let number = |name: &str| after(name).and_then(|n| n.parse::<u64>().ok());

    if has("--help") || has("-h") {
        println!("{HELP}");
        return;
    }
    // Small tasks for the window, each in a process of its own: it does one thing and ends.
    if has("--probe") {
        let monitor = after("--monitor").unwrap_or("1".into());
        println!("{}", if start_media() { probe(&monitor) } else { "{}".into() });
        return;
    }
    if has("--levels") {
        IPC.store(true, Relaxed);
        start_media();
        show_levels(after("--mic"));
        return;
    }
    if has("--probe-sound") {
        finish(start_media() && probe_sound(&after("--probe-sound").unwrap_or_default()));
    }
    if let Some(path) = after("--sound-length") {
        let length = if start_media() { sound::length(&path).ok() } else { None };
        if let Some(ms) = length {
            println!("{{\"ms\":{ms}}}");
        }
        finish(length.is_some());
    }
    if let Some(path) = after("--cut-sound") {
        let part = || sound::cut(&path, number("--from").unwrap_or(0), number("--for").unwrap_or(0)).ok();
        let wav = if start_media() { part() } else { None };
        finish(wav.zip(after("--to")).is_some_and(|(wav, to)| std::fs::write(to, wav).is_ok()));
    }
    if has("--play-sound") {
        // Playing a sound in the settings: the same as after a saved clip.
        let name = after("--play-sound").unwrap_or_default();
        let volume = number("--volume").map_or(100, |v| v.min(sound::MAX_VOLUME as u64) as u32);
        let own = || if start_media() { sound::load(&name, volume).ok() } else { None };
        finish(sound::built_in(&name, volume).or_else(own).is_some_and(|wav| sound::play_now(&wav)));
    }

    let ipc = has("--ipc");
    IPC.store(ipc, Relaxed);
    let result = parse(args).map_err(|text| fail("options", text)).and_then(run);
    if let Err(e) = result {
        if ipc {
            say("error", &[("code", q(e.code)), ("detail", q(&e.text))], String::new);
        } else {
            eprintln!("{}", e.text);
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Result<Options, String> {
        parse(text.split_whitespace().map(String::from))
    }

    #[test]
    fn options_have_defaults_and_limits() {
        let o = args("").ok().unwrap();
        assert_eq!((o.key, o.len, o.sound.as_str(), o.volume, o.ipc), (None, 30, "clipshare", 100, false));
        assert_eq!((o.want, &o.mix), (Want::default(), &audio::Mix::default()));
        let o = args("--len 60 --codec h264 --bitrate 20 --no-mic --ipc --sound mince --volume 40").ok().unwrap();
        assert_eq!((o.len, o.want.codec, o.want.bitrate, o.mix.use_microphone, o.ipc), (60, Some(Codec::H264), Some(20_000_000), false, true));
        assert_eq!((o.sound.as_str(), o.volume), ("mince", 40));
        assert_eq!(args(r"--monitor \\?\DISPLAY#A#1").ok().unwrap().monitor, r"\\?\DISPLAY#A#1");
        assert!(args("--len 2").is_err());
        assert!(args("--len").is_err());
        assert!(args("--volume 101").is_err());
        assert!(args("--nic 1").is_err() && args("--capture gdi").is_err());
        assert_eq!((args("").ok().unwrap().dda, args("--capture dda").ok().unwrap().dda), (None, Some(true)));
        assert_eq!(args("--fps 144 --height 480").ok().unwrap().want, Want { fps: Some(144), height: Some(480), ..Want::default() });
        let o = args("--long-key Ctrl+F8 --long-len 300 --party-key Alt+F8 --party-sound klakson").ok().unwrap();
        assert_eq!((o.long_key.as_deref(), o.long_len, o.party_key.as_deref()), (Some("Ctrl+F8"), 300, Some("Alt+F8")));
        let o = args("--mix 100,30,150 --mic {id}").ok().unwrap();
        assert_eq!((o.mix.computer, o.mix.voice, o.mix.microphone, o.mix.device.as_deref()), (100, 30, 150, Some("{id}")));
        assert!(args("--mix 100,30").is_err() && args("--mix 100,30,201").is_err());
    }

    #[test]
    fn keys() {
        assert_eq!(parse_key("F8"), Some((MOD_NOREPEAT, 0x77)));
        assert_eq!(parse_key("ctrl+alt+S"), Some((MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, b'S' as u32)));
        assert_eq!(parse_key("F99"), None);
        assert_eq!(parse_key("Ctrl+Insert"), Some((MOD_NOREPEAT | MOD_CONTROL, 0x2D)));
        assert_eq!(parse_key("Num5"), Some((MOD_NOREPEAT, 0x65)));
        assert_eq!(parse_key("F"), Some((MOD_NOREPEAT, 0x46)));
        assert_eq!(parse_key("Win+F8"), None);
        assert_eq!(parse_key(""), None);
    }

    #[test]
    fn json_lines_escape_paths() {
        let l = line("saved", &[("path", q("C:\\Videa\\\"klip\"\n.mp4")), ("size", "5".into())]);
        assert_eq!(l, r#"{"ev":"saved","path":"C:\\Videa\\\"klip\"\n.mp4","size":5}"#);
        assert_eq!(q("\u{1}"), "\"\\u0001\"");
    }
}
