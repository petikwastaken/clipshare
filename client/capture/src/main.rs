//! Recorder (docs/recorder.md): the whole screen goes to a short buffer all the time, a key press saves the
//! last seconds as MP4. No window, no network.
//! Two ways to run it:
//! - by hand from a console (trial recorder): Czech texts printed for a person,
//! - `--ipc` from the Clipshare Next daemon (docs/recorder.md, part 15): JSON lines on stdout with codes instead of
//!   texts (the daemon has them in `lang/`), commands on stdin (`save`, `quit`; closed stdin = quit).

mod audio;
mod buffer;
mod codec;
mod encoder;
mod mp4;
mod sound;
mod util;
mod video;

use buffer::Buffer;
use codec::Codec;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use util::{now, Event, SEC};
use video::{Choice, Monitor, Prefer, Stats};
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_LITE, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_APP, WM_HOTKEY, WM_QUIT};

const HELP: &str = "Clipshare Capture, zkušební recorder

Nahrává celou obrazovku do krátkého bufferu. Klávesa uloží posledních 30 sekund jako MP4.

  --key F8          klávesa, jde i Ctrl+F8, Alt+F10, Shift+F9 (bez volby F8, když je obsazená, F9 nebo F7)
  --len 30          délka klipu v sekundách
  --out <složka>    kam ukládat (výchozí Videa\\Clipshare)
  --prefer clip     clip = plynulých 60 FPS v klipu (výchozí), game = víc FPS ve hře, klip má 30 FPS
  --codec hevc      vynutit av1, hevc nebo h264 (výchozí první, který grafika umí)
  --bitrate 15      datový tok v Mbit/s (výchozí podle rozlišení)
  --monitor 1       číslo monitoru, 1 je hlavní
  --no-mic          bez mikrofonu
  --sound ping      zvuk po uložení: ping, cink, bubl, klap, party, off, nebo cesta k vlastnímu (nejvýš 5 s)
  --volume 100      hlasitost zvuku v procentech
  --ipc             řízení z Clipshare Next (JSON řádky na stdin a stdout)
  --probe-sound <cesta>  jen zkontrolovat vlastní zvuk a skončit
  --play-sound <zvuk>    jen přehrát zvuk (jméno nebo cesta, s --volume) a skončit";

/// NVIDIA and Medal users often have F8 for the same thing, then the next one is used.
const DEFAULT_KEYS: [&str; 3] = ["F8", "F9", "F7"];
/// Posted by the stdin thread in `--ipc` mode: save a clip as if the key was pressed.
const WM_SAVE: u32 = WM_APP + 1;
/// Look at `KEY_REQUEST`: another clip key, or none while the user picks one in the window.
const WM_KEY: u32 = WM_APP + 2;

enum KeyRequest {
    /// `None` = automatic (`DEFAULT_KEYS`).
    Use(Option<String>),
    Release,
}

static KEY_REQUEST: std::sync::Mutex<Option<KeyRequest>> = std::sync::Mutex::new(None);

struct Options {
    key: Option<String>,
    len: i64,
    out: PathBuf,
    codec: Option<Codec>,
    bitrate: Option<u32>,
    monitor: usize,
    microphone: bool,
    prefer: Prefer,
    sound: String,
    volume: u32,
    ipc: bool,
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
        out: videos,
        codec: None,
        bitrate: None,
        monitor: 1,
        microphone: true,
        prefer: Prefer::Clip,
        sound: "ping".into(),
        volume: 100,
        ipc: false,
    };
    let mut args = args.into_iter();
    while let Some(name) = args.next() {
        match name.as_str() {
            "--no-mic" => o.microphone = false,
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
                    "--prefer" => {
                        o.prefer = match value.as_str() {
                            "clip" => Prefer::Clip,
                            "game" => Prefer::Game,
                            _ => return Err("--prefer umí clip nebo game.".into()),
                        }
                    }
                    "--codec" => {
                        let codec = Codec::ALL.into_iter().find(|c| c.name().replace('.', "").eq_ignore_ascii_case(&value));
                        o.codec = Some(codec.ok_or("--codec umí av1, hevc nebo h264.")?);
                    }
                    "--bitrate" => o.bitrate = Some(number(2, 100)? * 1_000_000),
                    "--monitor" => o.monitor = number(1, 16)? as usize,
                    "--sound" => o.sound = value,
                    "--volume" => o.volume = number(0, 100)?,
                    _ => return Err(format!("Neznámá volba {name}.")),
                }
            }
        }
    }
    Ok(o)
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

fn register(text: &str) -> Result<String, Fail> {
    let (modifiers, key) = parse_key(text).ok_or(fail("key_unknown", format!("Klávesu {text} neznám. Zkus třeba F8 nebo Ctrl+F8.")))?;
    unsafe { RegisterHotKey(None, 1, modifiers, key) }
        .map_err(|_| fail("key_taken", format!("Klávesu {text} už používá jiný program. Vyber jinou, třeba --key F9.")))?;
    Ok(text.to_string())
}

/// The chosen key, or the first free one of `DEFAULT_KEYS`.
fn register_key(wanted: Option<&str>) -> Result<String, Fail> {
    match wanted {
        Some(key) => register(key),
        None => DEFAULT_KEYS.iter().find_map(|k| register(k).ok()).ok_or_else(|| {
            fail("keys_taken", "F8, F9 i F7 už používají jiné programy. Vyber jinou klávesu, třeba --key Ctrl+F8.")
        }),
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

fn comma(value: f64, digits: usize) -> String {
    format!("{value:.digits$}").replace('.', ",")
}

fn unix_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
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
fn pick_sound(name: &str, volume: u32) -> Option<Vec<u8>> {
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
            sound::built_in("ping", volume)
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
    let clip = buffer.clip(end, len, after, Duration::from_secs(3)).ok_or(if after > 0 {
        ("nothing_new", "od minulého klipu nepřibylo nic nového".to_string())
    } else {
        ("empty", "v bufferu zatím nic není".to_string())
    })?;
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

fn record_video(choice: &Choice, prefer: Prefer, index: usize, buffer: &Buffer, key_now: &AtomicBool, stats: &Stats, stop: &Event) {
    let mut failures = 0u32;
    loop {
        let started = Instant::now();
        // Handles change when a monitor is unplugged and plugged back.
        let monitors = video::monitors();
        let result = match monitors.get(index).or(monitors.first()) {
            Some(m) => video::record(choice, prefer, m.handle, buffer, key_now, stats, stop),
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

fn post(message: u32) {
    let _ = unsafe { PostThreadMessageW(MAIN_THREAD.load(Relaxed), message, WPARAM(0), LPARAM(0)) };
}

unsafe extern "system" fn on_console_event(_: u32) -> BOOL {
    post(WM_QUIT);
    true.into()
}

/// `--ipc`: commands from the daemon, one per line. A closed stdin (the daemon is gone) ends the recorder.
fn read_commands() {
    for command in std::io::stdin().lock().lines() {
        match command.as_deref().map(str::trim) {
            Ok("save") => post(WM_SAVE),
            Ok("quit") | Err(_) => break,
            // Changes that need no restart, so the buffer stays.
            Ok("release") => request_key(KeyRequest::Release),
            Ok("key") => request_key(KeyRequest::Use(None)),
            Ok(other) => {
                if let Some(key) = other.strip_prefix("key ") {
                    request_key(KeyRequest::Use(Some(key.to_string())));
                } else if let Some((volume, name)) = other.strip_prefix("sound ").and_then(|s| s.split_once(' ')) {
                    sound::set(pick_sound(name, volume.parse().unwrap_or(100)));
                }
            }
        }
    }
    post(WM_QUIT);
}

fn request_key(request: KeyRequest) {
    *KEY_REQUEST.lock().unwrap() = Some(request);
    post(WM_KEY);
}

fn run(options: Options) -> Result<(), Fail> {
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
    let monitor: &Monitor = monitors.get(options.monitor - 1).or(if options.ipc { monitors.first() } else { None }).ok_or(fail(
        "no_monitor",
        format!("Monitor {} tu není.", options.monitor),
    ))?;
    let choice = video::choose(monitor, options.codec, options.bitrate).map_err(|reasons| {
        fail(
            "no_encoder",
            format!(
                "Nahrávání se nespustilo: grafika neumí hardwarově kódovat video a kódování na procesoru by zpomalilo hru.\nZkoušel jsem:\n  {}",
                if reasons.is_empty() { "žádná grafika s hardwarovým kódováním".into() } else { reasons.join("\n  ") }
            ),
        )
    })?;
    sound::set(pick_sound(&options.sound, options.volume));
    let len = options.len * SEC;
    let buffer = Buffer::new(std::env::temp_dir().join("clipshare-capture"), len).map_err(|e| fail("buffer", format!("Buffer nejde vytvořit: {e}")))?;
    let stats = Stats::default();
    let stop = Event::new(true).map_err(|e| fail("event", e.message()))?;
    let started = Instant::now();
    let key_now = AtomicBool::new(false);
    // End of the last saved clip: the next one does not repeat it.
    let mut last_end = 0;

    say(
        "ready",
        &[
            ("key", q(&key)),
            ("moved", moved(options.key.as_deref(), &key).to_string()),
            ("codec", q(choice.codec.name())),
            ("encoder", q(&choice.encoder)),
            ("width", monitor.width.to_string()),
            ("height", monitor.height.to_string()),
            ("bitrate", choice.bitrate.to_string()),
            ("microphone", options.microphone.to_string()),
        ],
        || {
            let moved = if moved(options.key.as_deref(), &key) {
                format!("{} už používá jiný program, klip proto uložíš klávesou {key}.\n", DEFAULT_KEYS[0])
            } else {
                String::new()
            };
            format!(
                "{moved}Nahrávám obrazovku {}×{}, {}, {} Mbit/s ({}).\nZvuk: počítač{}.\n{} uloží posledních {} s do {}. Konec: Ctrl+C.",
                monitor.width,
                monitor.height,
                choice.codec.name(),
                choice.bitrate / 1_000_000,
                choice.encoder,
                if options.microphone { " a mikrofon" } else { ", bez mikrofonu" },
                key,
                options.len,
                options.out.display()
            )
        },
    );

    let mut lost_key = None;
    std::thread::scope(|scope| {
        scope.spawn(|| record_video(&choice, options.prefer, options.monitor - 1, &buffer, &key_now, &stats, &stop));
        scope.spawn(|| {
            if let Err(e) = audio::record(&buffer, options.microphone, &stop) {
                say("audio_stopped", &[("detail", q(&e.message()))], || {
                    format!("Zvuk se zastavil: {}. Ukonči recorder a spusť ho znovu.", e.message())
                });
            }
        });
        if options.ipc {
            // Not scoped: a blocking read of stdin cannot be interrupted, and the process ends anyway.
            std::thread::spawn(read_commands);
        }
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            if message.message == WM_KEY {
                let request = KEY_REQUEST.lock().unwrap().take();
                let Some(request) = request else { continue };
                let _ = unsafe { UnregisterHotKey(None, 1) };
                let KeyRequest::Use(wanted) = request else { continue };
                match register_key(wanted.as_deref()) {
                    Ok(key) => {
                        wanted_key = wanted;
                        say("key", &[("key", q(&key)), ("moved", moved(wanted_key.as_deref(), &key).to_string())], String::new);
                    }
                    // Back to the key before; when that one is gone too, recording without a key makes no sense.
                    Err(e) => match register_key(wanted_key.as_deref()) {
                        Ok(_) => say("key_failed", &[("code", q(e.code))], String::new),
                        Err(e) => {
                            lost_key = Some(e);
                            break;
                        }
                    },
                }
                continue;
            }
            if message.message != WM_HOTKEY && message.message != WM_SAVE {
                continue;
            }
            let (end, pressed) = (now(), SystemTime::now());
            // A double press would save a fraction of a second. No sound: only a saved clip has one.
            if last_end > 0 && end - last_end < SEC {
                say("skipped", &[("reason", q("too_soon"))], || "Klip se neuložil: od minulého uplynula necelá sekunda.".into());
                continue;
            }
            key_now.store(true, Relaxed);
            let after = std::mem::replace(&mut last_end, end);
            let t = unsafe { GetLocalTime() };
            let name = format!(
                "Clipshare {:04}.{:02}.{:02} - {:02}.{:02}.{:02}.{:03}",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
            );
            let (buffer, dir) = (&buffer, &options.out);
            scope.spawn(move || {
                let started = Instant::now();
                match save(buffer, dir, &name, end, len, after) {
                    Ok(saved) => {
                        sound::play();
                        let end_ms = unix_ms(pressed);
                        say(
                            "saved",
                            &[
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
                    Err((reason, text)) => say("skipped", &[("reason", q(reason)), ("detail", q(&text))], || format!("Klip se neuložil: {text}")),
                }
            });
        }
        stop.set();
    });
    if let Some(e) = lost_key {
        return Err(e);
    }

    let seconds = started.elapsed().as_secs_f64();
    let get = |n: &std::sync::atomic::AtomicU64| n.load(Relaxed) as f64;
    let (moving, not_sent, late) = (get(&stats.moving).max(1.0), get(&stats.not_sent), get(&stats.late));
    let fps = if options.prefer == Prefer::Clip { 60.0 } else { 30.0 };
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
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--probe-sound") {
        let path = args.get(i + 1).cloned().unwrap_or_default();
        let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() && MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() } && probe_sound(&path);
        std::process::exit(if ok { 0 } else { 1 });
    }
    if let Some(i) = args.iter().position(|a| a == "--play-sound") {
        // The window's "Přehrát": the same sound as after a saved clip.
        let name = args.get(i + 1).cloned().unwrap_or_default();
        let volume = args.iter().position(|a| a == "--volume").and_then(|j| args.get(j + 1)?.parse().ok()).unwrap_or(100u32).min(100);
        let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() && MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() };
        let wav = sound::built_in(&name, volume).or_else(|| ok.then(|| sound::load(&name, volume).ok()).flatten());
        std::process::exit(if wav.is_some_and(|w| sound::play_now(&w)) { 0 } else { 1 });
    }
    let ipc = args.iter().any(|a| a == "--ipc");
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
        assert_eq!((o.key, o.len, o.microphone, o.sound.as_str(), o.volume, o.ipc), (None, 30, true, "ping", 100, false));
        let o = args("--len 60 --codec h264 --bitrate 20 --no-mic --ipc --sound cink --volume 40").ok().unwrap();
        assert_eq!((o.len, o.codec, o.bitrate, o.microphone, o.ipc), (60, Some(Codec::H264), Some(20_000_000), false, true));
        assert_eq!((o.sound.as_str(), o.volume), ("cink", 40));
        assert!(args("--len 2").is_err());
        assert!(args("--len").is_err());
        assert!(args("--volume 101").is_err());
        assert!(args("--nic 1").is_err());
        assert!(args("--prefer game").ok().unwrap().prefer == Prefer::Game);
        assert!(args("--prefer nic").is_err());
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
