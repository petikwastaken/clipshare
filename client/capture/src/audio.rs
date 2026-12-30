//! What you hear + microphone, on the same clock as video. Every clip has the finished mix; next to it are the game,
//! Discord, the other programs and the microphone alone (`Track`), so the clip can be mixed again later.
//!
//! The mixer in the settings has three volumes: the computer, Discord and the microphone. The mix itself is one capture
//! of everything, so it is complete even when some program cannot be recorded apart. Discord is taken out of it only
//! while its volume differs. All of it is taken before the volume of Windows: how loud the headphones are does not
//! change the clip.

use crate::buffer::{Buffer, Track, AUDIO_FRAME, AUDIO_RATE};
use crate::mp4::AAC_BITRATE;
use crate::util::{now, Event, SEC};
use std::collections::{HashMap, VecDeque};
use std::mem::ManuallyDrop;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{implement, w, IUnknown, Interface, Ref, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, E_FAIL, PROPERTYKEY, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, BLOB, CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STGM_READ};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Variant::VT_BLOB;
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, GetCurrentThread, SetThreadPriority, WaitForMultipleObjects, INFINITE, THREAD_PRIORITY_HIGHEST};

/// Bit of `QueryHardwareSupport`: the device changes the volume by itself.
const ENDPOINT_HARDWARE_SUPPORT_VOLUME: u32 = 1;

type Frame = [f32; 2];

/// How often the device buffers (1 s long) are emptied. A silent output sends no events, so this is a timer.
const TICK_MS: u32 = 100;
/// Newest audio waits this long, so packets that come a bit later still fit in.
const LAG: i64 = AUDIO_RATE / 20;
/// Bigger shift than this is a gap, smaller is drift of the sound card clock.
const GAP: i64 = AUDIO_RATE / 50;
const DRIFT: f64 = AUDIO_RATE as f64 / 500.0;

fn to_samples(time: i64) -> i64 {
    (time as i128 * AUDIO_RATE as i128 / SEC as i128) as i64
}
fn to_time(samples: i64) -> i64 {
    (samples as i128 * SEC as i128 / AUDIO_RATE as i128) as i64
}

/// Volumes in percent (100 = as it is) and which microphone; `None` = the default one of Windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Mix {
    pub computer: u32,
    pub voice: u32,
    pub microphone: u32,
    pub use_microphone: bool,
    pub device: Option<String>,
    /// Record the game, Discord, other programs and the microphone also as tracks of their own. Off by default: each
    /// takes about 10 MB of memory.
    pub apart: bool,
}

impl Default for Mix {
    fn default() -> Self {
        Self { computer: 100, voice: 100, microphone: 100, use_microphone: true, device: None, apart: false }
    }
}

pub const MAX_MIX: u32 = 200;

impl Mix {
    fn split(&self) -> bool {
        self.computer != self.voice
    }
    fn volume(&self, track: Track) -> u32 {
        match track {
            Track::Mix => 100,
            Track::Game | Track::Other => self.computer,
            Track::Voice => self.voice,
            Track::Microphone => self.microphone,
        }
    }
    /// Do other devices have to be opened? A volume alone changes while recording.
    fn same_sources(&self, other: &Mix) -> bool {
        self.apart == other.apart && self.split() == other.split() && self.use_microphone == other.use_microphone && self.device == other.device
    }
}

struct Shared {
    mix: Mutex<Mix>,
    /// Process id of the game, said by the daemon (it has the list of games).
    game: Mutex<Option<u32>>,
    changed: Arc<Event>,
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| Shared { mix: Mutex::default(), game: Mutex::default(), changed: Arc::new(Event::new(false).expect("event")) })
}

/// Also while recording: the buffer stays.
pub fn set_mix(change: impl FnOnce(&mut Mix)) {
    let s = shared();
    change(&mut s.mix.lock().unwrap());
    s.changed.set();
}

/// Which program is the game.
pub fn set_game(pid: Option<u32>) {
    let s = shared();
    if std::mem::replace(&mut *s.game.lock().unwrap(), pid) != pid {
        s.changed.set();
    }
}

/// Volume a track has in the mix now, in percent.
pub fn volume(track: Track) -> u32 {
    shared().mix.lock().unwrap().volume(track)
}

/// What one source records.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// All that the default output plays.
    Everything,
    /// Only the program with this process id and its children.
    Only(u32),
    /// Everything but that program.
    Rest(u32),
    Microphone,
}

/// A source and where its sound goes: to the mix, and to a track of its own (`Track::Mix` = it has none).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Want {
    kind: Kind,
    track: Track,
    mix: bool,
}

/// What to record. `game` and `voice` (Discord) are process ids, `programs` the other ones that play something.
fn wanted(mix: &Mix, game: Option<u32>, voice: Option<u32>, programs: &[u32]) -> Vec<Want> {
    let want = |kind, track, mix| Want { kind, track, mix };
    // Only the mix: Discord is recorded alone just when it has another volume.
    let (game, voice, programs) = if mix.apart { (game, voice, programs) } else { (None, voice.filter(|_| mix.split()), &[][..]) };
    let split = voice.filter(|_| mix.split());
    // Without a game all programs but Discord are one track. With a game each of them has to be recorded alone,
    // because Windows can leave out only one program.
    let rest = if game.is_none() { Track::Other } else { Track::Mix };
    let mut out = Vec::new();
    match (split, voice) {
        (Some(v), _) => out.extend([want(Kind::Rest(v), rest, true), want(Kind::Only(v), Track::Voice, true)]),
        (None, Some(v)) => {
            out.extend([want(Kind::Everything, Track::Mix, true), want(Kind::Only(v), Track::Voice, false)]);
            if game.is_none() {
                out.push(want(Kind::Rest(v), rest, false));
            }
        }
        (None, None) => out.push(want(Kind::Everything, rest, true)),
    }
    if let Some(g) = game {
        out.push(want(Kind::Only(g), Track::Game, false));
        out.extend(programs.iter().map(|p| want(Kind::Only(*p), Track::Other, false)));
    }
    if mix.use_microphone {
        out.push(want(Kind::Microphone, Track::Microphone, true));
    }
    out
}

/// Sum of the sources of one track. Positions are sample numbers on the QPC clock, missing parts are silence.
struct Mixer {
    start: i64,
    frames: VecDeque<Frame>,
}

/// Where one source continues.
#[derive(Default)]
struct Cursor {
    next: Option<i64>,
    drift: f64,
}

impl Cursor {
    /// Where a packet of `count` samples recorded at `at` goes, and how many samples it should have there.
    fn place(&mut self, at: i64, count: usize) -> (i64, usize) {
        let mut next = self.next.unwrap_or(at);
        let shift = at - next;
        let mut len = count;
        if shift.abs() > GAP {
            next = at;
            self.drift = 0.0;
        } else {
            self.drift += (shift as f64 - self.drift) / 20.0;
            // One sample longer or shorter packet is not audible and keeps the sound with the picture for hours.
            if self.drift > DRIFT {
                len += 1;
            } else if self.drift < -DRIFT {
                len -= 1;
            }
        }
        self.next = Some(next + len as i64);
        (next, len)
    }
}

impl Mixer {
    fn add(&mut self, (from, len): (i64, usize), packet: &[Frame], gain: f32) {
        for i in 0..len {
            let Ok(at) = usize::try_from(from + i as i64 - self.start) else { continue };
            if at >= self.frames.len() {
                self.frames.resize(at + 1, [0.0; 2]);
            }
            let source = packet[if len == packet.len() { i } else { i * packet.len() / len }];
            self.frames[at][0] += source[0] * gain;
            self.frames[at][1] += source[1] * gain;
        }
    }

    fn take(&mut self) -> Vec<i16> {
        let mut out = Vec::with_capacity(AUDIO_FRAME as usize * 2);
        for _ in 0..AUDIO_FRAME {
            let frame = self.frames.pop_front().unwrap_or_default();
            out.extend(frame.map(|v| (soften(v) * 32767.0) as i16));
        }
        self.start += AUDIO_FRAME;
        out
    }
}

/// Loud game + loud voice go over the maximum. Bend the top instead of cutting it off.
fn soften(v: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let over = v.abs() - KNEE;
    if over <= 0.0 {
        return v;
    }
    (KNEE + (1.0 - KNEE) * (over / (1.0 - KNEE)).tanh()).copysign(v)
}

/// Programs whose sound is "Discord" in the mixer.
const VOICE_APPS: [&str; 4] = ["discord.exe", "discordptb.exe", "discordcanary.exe", "vesktop.exe"];

/// Running processes: id -> (the one that started it, name of its exe).
type Processes = HashMap<u32, (u32, String)>;

fn processes() -> Processes {
    let mut found = Processes::new();
    // SAFETY: `p` is a valid PROCESSENTRY32W with its size filled in. The snapshot handle is open until the CloseHandle
    // at the end.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut p).is_ok();
        while more {
            let len = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(p.szExeFile.len());
            found.insert(p.th32ProcessID, (p.th32ParentProcessID, String::from_utf16_lossy(&p.szExeFile[..len]).to_lowercase()));
            more = Process32NextW(list, &mut p).is_ok();
        }
        let _ = CloseHandle(list);
    }
    found
}

/// Process id of the running Discord: the one that started its other processes.
fn voice_app(all: &Processes) -> Option<u32> {
    let is = |id: &u32| all.get(id).is_some_and(|(_, exe)| VOICE_APPS.contains(&exe.as_str()));
    all.iter().find(|(id, (parent, _))| is(id) && !is(parent)).map(|(id, _)| *id)
}

/// Did `of` start `id`, or is it that process? (Windows records a program with all it started.)
fn belongs(all: &Processes, mut id: u32, of: u32) -> bool {
    for _ in 0..32 {
        if id == of {
            return true;
        }
        let Some((parent, _)) = all.get(&id) else { return false };
        id = *parent;
    }
    false
}

/// At most this many other programs are recorded alone at once.
const MAX_PROGRAMS: usize = 8;

/// The programs to record as "other": no two of them may share a process, or it would be there twice. One that started
/// the game (Steam) has to be left out, with the game inside it.
fn others(all: &Processes, playing: &[u32], apart: &[u32]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for &p in playing {
        let taken = |q: &u32| belongs(all, p, *q) || belongs(all, *q, p);
        if !apart.iter().any(taken) && !playing.iter().any(|q| *q != p && belongs(all, p, *q)) && !out.contains(&p) {
            out.push(p);
        }
    }
    out.truncate(MAX_PROGRAMS);
    out
}

/// Windows opens the sound of one program on another thread and calls back.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Opened(Arc<(Mutex<bool>, Condvar)>);

#[allow(non_snake_case)]
impl IActivateAudioInterfaceCompletionHandler_Impl for Opened_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        *self.0 .0.lock().unwrap() = true;
        self.0 .1.notify_all();
        Ok(())
    }
}

/// Sound of one program with its children, or of everything else (Windows 10 2004 and newer).
fn process_client(pid: u32, only: bool) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: if only { PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } else { PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE },
            },
        },
    };
    let blob = BLOB { cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32, pBlobData: &mut params as *mut _ as *mut u8 };
    // Never dropped: it would free `params` as if it came from COM memory.
    let options = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_BLOB, Anonymous: PROPVARIANT_0_0_0 { blob }, ..Default::default() }),
        },
    });
    let done = Arc::new((Mutex::new(false), Condvar::new()));
    let handler: IActivateAudioInterfaceCompletionHandler = Opened(done.clone()).into();
    // SAFETY: `options` and the `params` it points to live until the end of this function, which waits for the result.
    // The handler is kept alive by its own reference count.
    unsafe {
        let operation = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*options), &handler)?;
        let (ready, wait) = done.1.wait_timeout_while(done.0.lock().unwrap(), Duration::from_secs(2), |ready| !*ready).unwrap();
        drop(ready);
        if wait.timed_out() {
            return Err(E_FAIL.into());
        }
        let (mut result, mut client) = (E_FAIL, None::<IUnknown>);
        operation.GetActivateResult(&mut result, &mut client)?;
        result.ok()?;
        client.ok_or(E_FAIL)?.cast()
    }
}

type Packets = Mutex<VecDeque<(Option<i64>, Vec<Frame>)>>;

/// Sound of programs comes through a buffer of only 30 ms, whatever is asked for. One thread that does nothing else
/// takes it out in time, also when the disk or the game is slow. It sleeps while nothing is open.
struct Tap {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    packets: Arc<Packets>,
}
// SAFETY: made in the multithreaded apartment, so any of its threads can use it.
unsafe impl Send for Tap {}

struct Catcher {
    taps: Mutex<Vec<Tap>>,
    ready: Event,
}

/// Packets that wait to be mixed, at most (10 s): nobody takes them only when the recorder hangs.
const MAX_WAITING: usize = 1000;

fn catcher() -> Result<&'static Catcher> {
    static CATCHER: OnceLock<Option<Catcher>> = OnceLock::new();
    let found = CATCHER.get_or_init(|| {
        // SAFETY: COM is started on this thread before its first use. The catcher and its event live as long as the
        // loop, and `taps` keeps the devices alive while they are read.
        let work = || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut 0);
            let Ok(c) = catcher() else { return };
            while c.ready.wait(INFINITE) {
                for tap in c.taps.lock().unwrap().iter() {
                    // An ended program gives nothing more; its source is closed by `sync`.
                    let _ = read_packets(&tap.capture, |at, frames| {
                        let mut waiting = tap.packets.lock().unwrap();
                        if waiting.len() == MAX_WAITING {
                            waiting.pop_front();
                        }
                        waiting.push_back((at, frames.to_vec()));
                    });
                }
            }
        };
        let ready = Event::new(false).ok()?;
        std::thread::Builder::new().name("programs".into()).stack_size(128 * 1024).spawn(work).ok()?;
        Some(Catcher { taps: Mutex::default(), ready })
    });
    found.as_ref().ok_or_else(|| E_FAIL.into())
}

/// Takes all that waits in a device: the time of its first sample (when it is known) and the samples. Not silence.
fn read_packets(capture: &IAudioCaptureClient, mut packet: impl FnMut(Option<i64>, &[Frame])) -> Result<()> {
    // SAFETY: `GetBuffer` succeeded, so `data` points to `count` frames in the format of `start` (two f32, the same as
    // `Frame`). They stay valid until `ReleaseBuffer`, and the slice is not used after it.
    unsafe {
        while capture.GetNextPacketSize()? > 0 {
            let (mut data, mut count, mut flags, mut time) = (std::ptr::null_mut(), 0, 0, 0);
            capture.GetBuffer(&mut data, &mut count, &mut flags, None, Some(&mut time))?;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && count > 0 {
                let frames = std::slice::from_raw_parts(data as *const Frame, count as usize);
                // Programs send zeros as well.
                if frames.iter().any(|f| *f != [0.0; 2]) {
                    packet((flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0).then(|| to_samples(time as i64)), frames);
                }
            }
            capture.ReleaseBuffer(count)?;
        }
    }
    Ok(())
}

enum Input {
    /// With the volume of Windows when it is already in the sound.
    Device(IAudioClient, IAudioCaptureClient, Option<IAudioEndpointVolume>),
    Programs(Arc<Packets>),
}

struct Source {
    want: Want,
    input: Input,
    cursor: Cursor,
}

/// How much louder sound taken from an output has to be, so that the volume of Windows (`level` in dB) is not in the
/// clip. Almost silent ones stay quiet, there would be only noise.
fn without_volume(level: f32) -> f32 {
    10f32.powf((-level).clamp(0.0, 40.0) / 20.0)
}

impl Source {
    fn open(devices: &IMMDeviceEnumerator, want: Want, device: Option<&str>) -> Result<Self> {
        let input = match want.kind {
            Kind::Only(pid) => Self::programs(pid, true)?,
            Kind::Rest(pid) => Self::programs(pid, false)?,
            // All but this recorder, which plays only the sound after a clip. Older Windows (by the documentation all
            // Windows 10 at home) give only what goes to the default output, as loud as it is there.
            // SAFETY: COM is running on this thread (`record` or `levels` made `devices` here). Only calls on live COM
            // objects.
            Kind::Everything => Self::programs(std::process::id(), false).or_else(|_| unsafe {
                let output = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
                // Headphones that change the volume by themselves get the sound without it.
                let volume = output.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok();
                let volume = volume.filter(|v| v.QueryHardwareSupport().is_ok_and(|h| h & ENDPOINT_HARDWARE_SUPPORT_VOLUME == 0));
                Self::device(output.Activate(CLSCTX_ALL, None)?, AUDCLNT_STREAMFLAGS_LOOPBACK, volume)
            })?,
            // The chosen microphone may be unplugged: then the default one.
            // SAFETY: COM is running on this thread (`record` or `levels` made `devices` here). Only calls on live COM
            // objects.
            Kind::Microphone => unsafe {
                let client = device.and_then(|id| devices.GetDevice(&HSTRING::from(id)).and_then(|d| d.Activate(CLSCTX_ALL, None)).ok());
                Self::device(client.map_or_else(|| devices.GetDefaultAudioEndpoint(eCapture, eConsole)?.Activate(CLSCTX_ALL, None), Ok)?, 0, None)?
            },
        };
        Ok(Self { want, input, cursor: Cursor::default() })
    }

    fn start(client: &IAudioClient, flags: u32, ready: Option<&Event>) -> Result<IAudioCaptureClient> {
        let format = WAVEFORMATEX {
            wFormatTag: 3, // float
            nChannels: 2,
            nSamplesPerSec: AUDIO_RATE as u32,
            nAvgBytesPerSec: AUDIO_RATE as u32 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: `format` lives through `Initialize`, which copies it. The event, when there is one, belongs to the
        // catcher, which lives until the program ends.
        unsafe {
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, SEC, 0, &format, None)?;
            if let Some(ready) = ready {
                client.SetEventHandle(ready.0)?;
            }
            let capture = client.GetService()?;
            client.Start()?;
            Ok(capture)
        }
    }

    fn device(client: IAudioClient, flags: u32, volume: Option<IAudioEndpointVolume>) -> Result<Input> {
        let capture = Self::start(&client, flags, None)?;
        Ok(Input::Device(client, capture, volume))
    }

    fn programs(pid: u32, only: bool) -> Result<Input> {
        let catcher = catcher()?;
        let client = process_client(pid, only)?;
        let capture = Self::start(&client, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK, Some(&catcher.ready))?;
        let packets = Arc::new(Packets::default());
        catcher.taps.lock().unwrap().push(Tap { client, capture, packets: packets.clone() });
        Ok(Input::Programs(packets))
    }

    /// Gives every new packet with its position to `packet`.
    fn drain(&mut self, mut packet: impl FnMut(&mut Cursor, i64, &[Frame])) -> Result<()> {
        let cursor = &mut self.cursor;
        let mut give = |at: Option<i64>, frames: &[Frame]| {
            let at = at.or(cursor.next).unwrap_or_else(|| to_samples(now()) - frames.len() as i64);
            packet(cursor, at, frames);
        };
        match &self.input {
            Input::Device(_, capture, None) => read_packets(capture, give),
            Input::Device(_, capture, Some(volume)) => {
                // SAFETY: a call on a live COM object, without pointers.
                let gain = without_volume(unsafe { volume.GetMasterVolumeLevel() }.unwrap_or(0.0));
                read_packets(capture, |at, frames| give(at, &frames.iter().map(|f| f.map(|v| v * gain)).collect::<Vec<_>>()))
            }
            Input::Programs(packets) => {
                let waiting = std::mem::take(&mut *packets.lock().unwrap());
                waiting.iter().for_each(|(at, frames)| give(*at, frames));
                Ok(())
            }
        }
    }
}

/// Brings the open sources to what is wanted: the same ones go on without a gap. What cannot be opened is silent.
fn sync(devices: &IMMDeviceEnumerator, sources: &mut Vec<Source>, want: &[Want], device: Option<&str>) {
    let mut old = std::mem::take(sources);
    let mut open = |w: Want, sources: &mut Vec<Source>| -> bool {
        if let Some(i) = old.iter().position(|s| s.want.kind == w.kind) {
            let mut same = old.swap_remove(i);
            same.want = w;
            sources.push(same);
            return true;
        }
        match Source::open(devices, w, device) {
            Ok(source) => sources.push(source),
            Err(e) if matches!(w.kind, Kind::Microphone | Kind::Everything) => {
                let (what, name) = if w.kind == Kind::Microphone { ("microphone", "Mikrofon") } else { ("computer", "Zvuk počítače") };
                crate::say("audio_missing", &[("what", crate::q(what)), ("detail", crate::q(&e.message()))], || {
                    format!("{name} není dostupný, v klipu chybí: {}", e.message())
                });
            }
            // The program has just ended, or Windows is too old for it.
            Err(_) => return false,
        }
        true
    };
    let mut whole = true;
    for w in want {
        whole &= open(*w, sources) || !w.mix;
    }
    if !whole {
        // The mix has to be complete: everything together then.
        for s in sources.iter_mut().filter(|s| s.want.kind != Kind::Microphone) {
            s.want.mix = false;
        }
        open(Want { kind: Kind::Everything, track: Track::Mix, mix: true }, sources);
    }
    // Nothing of the computer has its own track: then all of it is one.
    if !sources.iter().any(|s| matches!(s.want.track, Track::Game | Track::Other)) {
        if let Some(s) = sources.iter_mut().find(|s| s.want.kind == Kind::Everything) {
            s.want.track = Track::Other;
        }
    }
}

/// A microphone as the window lists it.
pub struct Microphone {
    pub id: String,
    pub name: String,
    pub default: bool,
}

pub fn microphones() -> Result<Vec<Microphone>> {
    let name_key = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    // SAFETY: COM is started by the caller (`start_media`). `id` is a valid text from `GetId` and is freed once, after
    // it was copied.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let id_of = |d: &IMMDevice| -> Result<String> {
            let id: PWSTR = d.GetId()?;
            let text = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0 as _));
            Ok(text)
        };
        let default = devices.GetDefaultAudioEndpoint(eCapture, eConsole).and_then(|d| id_of(&d)).unwrap_or_default();
        let list = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let mut out = Vec::new();
        for i in 0..list.GetCount()? {
            let device = list.Item(i)?;
            let id = id_of(&device)?;
            let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&name_key)?.to_string();
            out.push(Microphone { default: id == default, id, name });
        }
        Ok(out)
    }
}

/// Loudest samples since the last call (0 to 1), before the volumes of the mixer. `None` = not there.
pub struct Levels {
    pub computer: Option<f32>,
    pub voice: Option<f32>,
    pub microphone: Option<f32>,
}

/// The moving bars of the mixer in the window: calls `show` until it returns false.
pub fn levels(device: Option<String>, mut show: impl FnMut(Levels) -> bool) -> Result<()> {
    // SAFETY: COM is started by the caller (`start_media`).
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    // Discord apart from the rest, as the mixer shows it.
    let want = wanted(&Mix { voice: 0, ..Mix::default() }, None, voice_app(&processes()), &[]);
    let mut sources = Vec::new();
    sync(&devices, &mut sources, &want, device.as_deref());
    loop {
        std::thread::sleep(Duration::from_millis(60));
        let mut now = Levels { computer: None, voice: None, microphone: None };
        sources.retain_mut(|s| {
            let mut peak = 0f32;
            let alive = s.drain(|_, _, packet| peak = packet.iter().flatten().fold(peak, |p, v| p.max(v.abs()))).is_ok();
            *match s.want.track {
                Track::Voice => &mut now.voice,
                Track::Microphone => &mut now.microphone,
                _ => &mut now.computer,
            } = alive.then_some(peak.min(1.0));
            alive
        });
        if !show(now) {
            return Ok(());
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let stop = |client: &IAudioClient| {
            // SAFETY: a call on a live COM object, without pointers.
            let _ = unsafe { client.Stop() };
        };
        match &self.input {
            Input::Device(client, ..) => stop(client),
            Input::Programs(packets) => {
                let Ok(catcher) = catcher() else { return };
                catcher.taps.lock().unwrap().retain(|t| {
                    let other = !Arc::ptr_eq(&t.packets, packets);
                    if !other {
                        stop(&t.client);
                    }
                    other
                });
            }
        }
    }
}

/// Windows' own AAC encoder.
struct Aac {
    mft: IMFTransform,
    /// Samples so far. Only for the encoder itself, the time in the clip is kept by `Lane`.
    input: i64,
}

impl Aac {
    fn new() -> Result<Self> {
        // SAFETY: COM and Media Foundation are started by the caller. Only calls on objects made here; the types live
        // through the calls.
        unsafe {
            let mft: IMFTransform = CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER)?;
            let kind = |subtype| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_RATE as u32)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                Ok(t)
            };
            mft.SetInputType(0, &kind(&MFAudioFormat_PCM)?, 0)?;
            let output = kind(&MFAudioFormat_AAC)?;
            output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AAC_BITRATE / 8)?;
            mft.SetOutputType(0, &output, 0)?;
            Ok(Self { mft, input: 0 })
        }
    }

    fn encode(&mut self, pcm: &[i16], mut packet: impl FnMut(&[u8])) -> Result<()> {
        // SAFETY: `Lock` gives at least `bytes` writable bytes, as many as `pcm` has, and the two do not overlap. `to`
        // is not used after `Unlock`.
        unsafe {
            let bytes = size_of_val(pcm) as u32;
            let buffer = MFCreateMemoryBuffer(bytes)?;
            let mut to = std::ptr::null_mut();
            buffer.Lock(&mut to, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, to, bytes as usize);
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(to_time(self.input))?;
            sample.SetSampleDuration(to_time(AUDIO_FRAME))?;
            self.input += AUDIO_FRAME;
            self.mft.ProcessInput(0, &sample, 0)?;
            loop {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&MFCreateMemoryBuffer(self.mft.GetOutputStreamInfo(0)?.cbSize.max(8192))?)?;
                let mut out = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(Some(sample)), ..Default::default() }];
                let result = self.mft.ProcessOutput(0, &mut out, &mut 0);
                let sample = ManuallyDrop::take(&mut out[0].pSample);
                drop(ManuallyDrop::take(&mut out[0].pEvents));
                match result {
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    other => other?,
                }
                let buffer = sample.ok_or(E_FAIL)?.ConvertToContiguousBuffer()?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut len))?;
                packet(std::slice::from_raw_parts(data, len as usize));
                buffer.Unlock()?;
            }
        }
    }
}

/// After this many silent blocks the encoder rests. It is more than it holds inside, so what is left there is silence.
const QUIET: u32 = 8;
/// After about 10 s of silence it goes away: each takes 10 MB, and a new one is ready in 2 ms.
const FORGET: u32 = 470;
/// Below this a block counts as "nothing to hear" (about -50 dB).
const HEARD: i32 = 100;

/// One track on its way to the buffer.
struct Lane {
    track: Track,
    mixer: Mixer,
    /// Only while there is a sound.
    aac: Option<Aac>,
    /// Silent blocks in a row.
    quiet: u32,
    /// Blocks inside the encoder: when they are and if there is something to hear. It adds no delay, packet n decodes to
    /// block n (measured with a click).
    inside: VecDeque<(i64, bool)>,
    /// Packets that will come out of the encoder, but their silence is already written.
    skip: usize,
}

impl Lane {
    fn new(track: Track, start: i64) -> Self {
        // Quiet from the start: the encoder comes with the first sound.
        Self { track, mixer: Mixer { start, frames: VecDeque::new() }, aac: None, quiet: QUIET, inside: VecDeque::new(), skip: 0 }
    }

    /// Writes the next block. A silent track costs nothing: the encoder does not run for it.
    fn step(&mut self, buffer: &Buffer, failed: &mut Option<std::io::Error>) -> Result<()> {
        let at = self.mixer.start;
        let pcm = self.mixer.take();
        let peak = pcm.iter().map(|v| (*v as i32).abs()).max().unwrap_or(0);
        let mut push = |at: i64, data: Option<&[u8]>, loud: bool| {
            if let Err(e) = buffer.push_audio(self.track, to_time(at), data, loud) {
                *failed = Some(e);
            }
        };
        self.quiet = if peak == 0 { self.quiet + 1 } else { 0 };
        if self.quiet > QUIET {
            self.skip += self.inside.len();
            self.inside.drain(..).for_each(|(at, _)| push(at, None, false));
            push(at, None, false);
            if self.quiet > FORGET {
                (self.aac, self.skip) = (None, 0);
            }
            return Ok(());
        }
        self.inside.push_back((at, peak > HEARD));
        let aac = match &mut self.aac {
            Some(aac) => aac,
            none => none.insert(Aac::new()?),
        };
        aac.encode(&pcm, |data| {
            if self.skip > 0 {
                self.skip -= 1;
            } else if let Some((at, loud)) = self.inside.pop_front() {
                push(at, Some(data), loud);
            }
        })
    }
}

/// Tells when the user switches to other headphones or microphone (`changed`: all is opened again), and when any device
/// comes or goes (`look`: only what is missing is opened).
#[windows_core::implement(IMMNotificationClient)]
struct DeviceWatch {
    changed: Arc<Event>,
    look: Arc<Event>,
}

#[allow(non_snake_case)]
impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> Result<()> {
        if state == DEVICE_STATE_ACTIVE {
            // The chosen microphone is back: until now the default one was recorded instead of it.
            let chosen = shared().mix.lock().unwrap().device.clone();
            // SAFETY: Windows passes a text ended by zero that is valid during this callback.
            let back = chosen.is_some_and(|c| unsafe { id.to_string() }.is_ok_and(|i| i == c));
            if back { &self.changed } else { &self.look }.set();
        }
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if role == eConsole {
            self.changed.set();
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Tells when a program starts to play: it may be the game, Discord or another one to record alone.
#[windows_core::implement(IAudioSessionNotification)]
struct SessionWatch(Arc<Event>);

#[allow(non_snake_case)]
impl IAudioSessionNotification_Impl for SessionWatch_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        self.0.set();
        Ok(())
    }
}

/// Watches the default output for new programs while it lives.
struct Sessions(IAudioSessionManager2, IAudioSessionNotification);

impl Sessions {
    /// Process ids of the programs that have a sound open.
    fn playing(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let read = |list: &IAudioSessionEnumerator, i: i32| -> Result<Option<u32>> {
            // SAFETY: calls on live COM objects, without pointers.
            unsafe {
                let session: IAudioSessionControl2 = list.GetSession(i)?.cast()?;
                let pid = session.GetProcessId()?;
                Ok((session.GetState() != Ok(AudioSessionStateExpired)).then_some(pid))
            }
        };
        // SAFETY: calls on live COM objects, without pointers.
        unsafe {
            let Ok(list) = self.0.GetSessionEnumerator() else { return out };
            for i in 0..list.GetCount().unwrap_or(0) {
                // Nothing of ours: the sound after a clip would only be in the way.
                if let Ok(Some(pid)) = read(&list, i) {
                    if pid != 0 && pid != std::process::id() && !out.contains(&pid) {
                        out.push(pid);
                    }
                }
            }
        }
        out
    }

    fn watch(devices: &IMMDeviceEnumerator, signal: &Arc<Event>) -> Result<Self> {
        // SAFETY: COM is running on this thread (`record` made `devices` here). `watch` is kept alive by its own
        // reference count until `drop`.
        unsafe {
            let manager: IAudioSessionManager2 = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
            let watch: IAudioSessionNotification = SessionWatch(signal.clone()).into();
            manager.RegisterSessionNotification(&watch)?;
            let _ = manager.GetSessionEnumerator()?.GetCount()?; // Windows reports new sessions only after this
            Ok(Self(manager, watch))
        }
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        // SAFETY: `self.1` is the same object that `watch` registered, and both are still alive.
        let _ = unsafe { self.0.UnregisterSessionNotification(&self.1) };
    }
}

/// Seconds to wait before a device that has stopped is opened again. `tries` = how many there were. Then it waits for a
/// change of the devices.
fn reopen(tries: usize) -> Option<Duration> {
    [1, 3, 10, 30, 60, 120].get(tries).map(|s| Duration::from_secs(*s))
}

/// Runs until `stop`. A missing device means silence, never an error. The mix is set with `set_mix`.
pub fn record(buffer: &Buffer, stop: &Event) -> Result<()> {
    // SAFETY: the pseudo handle of the current thread is always valid.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    // SAFETY: COM is started in `run` for the whole process (multithreaded apartment).
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let changed = Arc::new(Event::new(false)?);
    let played = Arc::new(Event::new(false)?);
    let watch: IMMNotificationClient = DeviceWatch { changed: changed.clone(), look: played.clone() }.into();
    // SAFETY: `watch` lives until it is unregistered at the end of this function.
    unsafe { devices.RegisterEndpointNotificationCallback(&watch)? };

    let mut mix = shared().mix.lock().unwrap().clone();
    let mut sources: Vec<Source> = Vec::new();
    let mut sessions: Option<Sessions> = None;
    let mut told: Option<Vec<u32>> = None;
    let lanes = |start: i64| Track::ALL.into_iter().rev().map(|t| Lane::new(t, start)).collect::<Vec<_>>();
    // The mix is the last one: the others are written when a clip waits for it.
    let mut tracks = lanes(to_samples(now()) - LAG);
    let mut reported = false;
    let mut look = true;
    // A device can stop without any other change: another format was set for it, or a program took it for itself.
    let (mut again, mut tries): (Option<Instant>, usize) = (None, 0);
    let mut opened = Instant::now();
    let mut heard = true;
    loop {
        if look {
            sessions = sessions.or_else(|| Sessions::watch(&devices, &played).ok());
            let playing = sessions.as_ref().map(Sessions::playing).unwrap_or_default();
            let all = processes();
            let voice = voice_app(&all);
            let game = shared().game.lock().unwrap().filter(|g| all.contains_key(g));
            let apart: Vec<u32> = voice.into_iter().chain(game).collect();
            sync(&devices, &mut sources, &wanted(&mix, game, voice, &others(&all, &playing, &apart)), mix.device.as_deref());
            let microphone = !mix.use_microphone || sources.iter().any(|s| s.want.kind == Kind::Microphone);
            if std::mem::replace(&mut heard, microphone) != microphone {
                crate::say_microphone(microphone);
            }
            if !mix.apart {
                told = None;
            } else if told.as_ref() != Some(&playing) {
                // The daemon finds the game among them and says it back (`set_game`).
                crate::say_playing(&playing);
                told = Some(playing);
            }
        }
        // SAFETY: all four events are open: they are owned by this function, its caller or `shared()`.
        let woke = unsafe { WaitForMultipleObjects(&[stop.0, changed.0, shared().changed.0, played.0], false, TICK_MS) };
        let mut close: fn(&Source) -> bool = |_| false;
        look = match woke.0 - WAIT_OBJECT_0.0 {
            0 => break,
            1 => {
                // Output and input often change together and the new device needs a moment.
                if stop.wait(300) {
                    break;
                }
                close = |_| true;
                sessions = None;
                true
            }
            2 => {
                let old = std::mem::replace(&mut mix, shared().mix.lock().unwrap().clone());
                if mix.device != old.device {
                    close = |s| s.want.kind == Kind::Microphone;
                }
                let game = shared().game.lock().unwrap().filter(|_| mix.apart);
                if mix.apart != old.apart {
                    // A clip across the change would have tracks only in one half.
                    buffer.reset();
                    tracks = lanes(to_samples(now()) - LAG);
                }
                !mix.same_sources(&old) || game.is_some_and(|g| !sources.iter().any(|s| s.want.kind == Kind::Only(g))) || (game.is_none() && sources.iter().any(|s| s.want.track == Track::Game))
            }
            3 => true,
            _ => again.is_some_and(|at| at <= Instant::now()),
        };
        if look {
            again = None;
        }
        // Also from those that will be closed now: what waits in them still belongs to the clip.
        let mut died = false;
        sources.retain_mut(|s| {
            let (want, volume) = (s.want, mix.volume(s.want.track));
            // Without a track of its own it is a part of the computer.
            let gain = if want.track == Track::Mix { mix.computer } else { volume } as f32 / 100.0;
            let alive = s.drain(|cursor, at, packet| {
                let place = cursor.place(at, packet.len());
                for lane in &mut tracks {
                    if lane.track == Track::Mix && want.mix {
                        lane.mixer.add(place, packet, gain);
                    } else if mix.apart && lane.track == want.track && want.track != Track::Mix {
                        lane.mixer.add(place, packet, 1.0);
                    }
                }
            });
            died |= alive.is_err();
            alive.is_ok() && !close(s)
        });
        if died {
            // Working for minutes before: a new problem, so all the tries again.
            tries = if opened.elapsed() > Duration::from_secs(300) { 0 } else { tries };
            again = reopen(tries).map(|wait| Instant::now() + wait);
            tries += 1;
            opened = Instant::now();
        }
        let ready = to_samples(now()) - LAG;
        if ready - tracks[0].mixer.start > 2 * AUDIO_RATE {
            // The computer slept. The buffer holds the time before it, start again.
            buffer.reset();
            tracks = lanes(ready);
        }
        while ready - tracks[0].mixer.start >= AUDIO_FRAME {
            let mut failed = None;
            for lane in &mut tracks {
                lane.step(buffer, &mut failed)?;
            }
            if let (Some(e), false) = (failed, reported) {
                crate::say("audio_not_stored", &[("detail", crate::q(&e.to_string()))], || format!("Zvuk se nepodařilo zapsat do bufferu: {e}"));
                reported = true;
            }
        }
    }
    drop(sessions);
    // SAFETY: `watch` is the same object that was registered above, and it is still alive.
    let _ = unsafe { devices.UnregisterEndpointNotificationCallback(&watch) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_of_windows_is_taken_out() {
        assert_eq!(without_volume(0.0), 1.0);
        assert!((without_volume(-20.0) - 10.0).abs() < 0.001);
        assert_eq!((without_volume(-90.0), without_volume(6.0)), (100.0, 1.0));
    }

    fn mixer() -> Mixer {
        Mixer { start: 1000, frames: VecDeque::new() }
    }

    fn add(m: &mut Mixer, c: &mut Cursor, at: i64, packet: &[Frame], gain: f32) {
        m.add(c.place(at, packet.len()), packet, gain);
    }

    #[test]
    fn sources_add_up_at_their_own_time() {
        let mut m = mixer();
        add(&mut m, &mut Cursor::default(), 1000, &[[0.1; 2]; 10], 1.0);
        add(&mut m, &mut Cursor::default(), 1005, &[[0.2; 2]; 10], 1.0);
        assert!((m.frames[4][0] - 0.1).abs() < 1e-6);
        assert!((m.frames[7][0] - 0.3).abs() < 1e-6);
        assert!((m.frames[12][0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn small_jitter_is_continuous_and_a_gap_is_silence() {
        let (mut m, mut c) = (mixer(), Cursor::default());
        add(&mut m, &mut c, 1000, &[[0.5; 2]; 480], 1.0);
        add(&mut m, &mut c, 1483, &[[0.5; 2]; 480], 1.0); // 3 samples late: still joined
        assert!(m.frames.iter().all(|f| f[0] == 0.5));
        assert_eq!(m.frames.len(), 960);
        add(&mut m, &mut c, 1000 + 48_000, &[[0.5; 2]; 480], 1.0);
        assert_eq!(m.frames[24_000], [0.0; 2]);
        assert_eq!(m.frames.len(), 48_480);
    }

    #[test]
    fn clock_drift_does_not_grow() {
        // Sound card is 0.01 % slow: after ten minutes it would be 60 ms off.
        let (mut m, mut c) = (mixer(), Cursor::default());
        for i in 0..60_000i64 {
            let at = 1000 + (i as f64 * 480.0 * 1.0001) as i64;
            add(&mut m, &mut c, at, &[[0.1; 2]; 480], 1.0);
            assert!((c.next.unwrap() - 480 - at).abs() < 200, "packet {i}");
            while m.frames.len() > 2048 {
                m.take();
            }
        }
    }

    #[test]
    fn late_audio_is_dropped_and_silence_filled() {
        let mut m = mixer();
        add(&mut m, &mut Cursor::default(), 900, &[[0.5; 2]; 200], 1.0);
        let pcm = m.take();
        assert_eq!(pcm.len(), 2048);
        assert!(pcm[0] > 16_000 && pcm[2 * 99] > 16_000 && pcm[2 * 100] == 0);
    }

    #[test]
    fn loud_mix_never_overflows() {
        assert_eq!(soften(0.5), 0.5);
        assert!(soften(2.0) <= 1.0 && soften(2.0) > 0.95);
        assert!(soften(-3.0) >= -1.0);
    }

    #[test]
    fn volumes_of_the_mixer() {
        let mut m = mixer();
        add(&mut m, &mut Cursor::default(), 1000, &[[0.4; 2]; 10], 0.5);
        assert!((m.frames[3][0] - 0.2).abs() < 1e-6);
        let same = Mix::default();
        assert!(!same.split() && Mix { voice: 50, ..same.clone() }.split());
        assert!(same.same_sources(&Mix { microphone: 150, ..same.clone() }), "a volume alone opens nothing again");
        assert!(!same.same_sources(&Mix { voice: 50, ..same.clone() }));
        assert!(!same.same_sources(&Mix { device: Some("x".into()), ..same.clone() }));
        assert_eq!(Mix { voice: 30, ..same }.volume(Track::Voice), 30);
    }

    #[test]
    fn every_sound_goes_to_the_mix_once_and_to_one_track() {
        let mix = Mix { apart: true, ..Mix::default() };
        let show = |w: Vec<Want>| w.into_iter().map(|w| format!("{:?} {:?}{}", w.kind, w.track, if w.mix { " +" } else { "" })).collect::<Vec<_>>();
        assert_eq!(show(wanted(&mix, None, None, &[7])), ["Everything Other +", "Microphone Microphone +"]);
        assert_eq!(show(wanted(&mix, None, Some(5), &[7])), ["Everything Mix +", "Only(5) Voice", "Rest(5) Other", "Microphone Microphone +"]);
        let all = ["Everything Mix +", "Only(5) Voice", "Only(3) Game", "Only(7) Other", "Only(8) Other", "Microphone Microphone +"];
        assert_eq!(show(wanted(&mix, Some(3), Some(5), &[7, 8])), all);
        let quieter = Mix { voice: 40, use_microphone: false, ..mix };
        assert_eq!(show(wanted(&quieter, None, Some(5), &[])), ["Rest(5) Other +", "Only(5) Voice +"]);
        assert_eq!(show(wanted(&quieter, Some(3), Some(5), &[])), ["Rest(5) Mix +", "Only(5) Voice +", "Only(3) Game"]);
        assert_eq!(show(wanted(&quieter, Some(3), None, &[])), ["Everything Mix +", "Only(3) Game"]);
        // Without tracks (the default) as few sources as the volumes need.
        let plain = Mix::default();
        assert_eq!(show(wanted(&plain, Some(3), Some(5), &[7, 8])), ["Everything Other +", "Microphone Microphone +"]);
        assert_eq!(show(wanted(&Mix { voice: 40, ..plain }, Some(3), Some(5), &[7])), ["Rest(5) Other +", "Only(5) Voice +", "Microphone Microphone +"]);
    }

    #[test]
    fn no_process_is_recorded_twice() {
        // 1 explorer, 2 steam -> 3 the game -> 4 its helper, 5 discord -> 6, 7 a browser -> 8 its sound
        let all: Processes = [(1, 0), (2, 1), (3, 2), (4, 3), (5, 1), (6, 5), (7, 1), (8, 7)].map(|(id, by)| (id, (by, format!("{id}.exe")))).into();
        assert_eq!(others(&all, &[2, 4, 6, 8], &[5, 3]), [8], "Steam has the game inside");
        assert_eq!(others(&all, &[7, 8, 2], &[5]), [7, 2]);
        assert!(others(&all, &[3, 6], &[5, 3]).is_empty());
    }

    /// The encoder rests in silence and comes back: every block has one packet, in order, and the sound is where it was.
    #[test]
    fn silence_costs_nothing_and_keeps_the_time() {
        // SAFETY: starting COM and Media Foundation has no conditions, and it is done once for this test.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap();
        }
        let buffer = crate::buffer::tests::empty("lane");
        let mut lane = Lane::new(Track::Mix, 0);
        // Beeps, then so long nothing that the encoder goes away, then a longer one.
        let tone = |n: i64| (n < 200 && n % 100 < 5) || n >= 790;
        let blocks = 840i64;
        for n in 0..blocks {
            if tone(n) {
                let packet: Vec<Frame> = (0..AUDIO_FRAME).map(|i| [(i as f32 * 0.06).sin() * 0.3; 2]).collect();
                lane.mixer.add((n * AUDIO_FRAME, packet.len()), &packet, 1.0);
            }
            let mut failed = None;
            lane.step(&buffer, &mut failed).unwrap();
            assert!(failed.is_none());
        }
        let got = buffer.packets(Track::Mix);
        assert!(got.len() as i64 >= blocks - 4 && got.len() as i64 <= blocks);
        let silent = got.iter().filter(|p| p.size == 9).count();
        assert!(silent > 750, "{silent}");
        for (n, p) in got.iter().enumerate() {
            assert!((p.pts - to_time(n as i64 * AUDIO_FRAME)).abs() < 1000, "packet {n}");
            assert!(p.key == tone(n as i64) && (!p.key || p.size > 9), "packet {n}: {} B, {}", p.size, p.key);
        }
    }

    /// Plays a quiet tone from another process: only "Discord" hears it, "the rest" does not. `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn one_program_apart_from_the_rest() {
        // SAFETY: starting COM has no conditions.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        let path = std::env::temp_dir().join("clipshare-tone.wav");
        let tone: Vec<i16> = (0..96_000).map(|i| ((i as f32 * 0.06).sin() * 1000.0) as i16).collect();
        std::fs::write(&path, crate::sound::wav(&tone, 48_000, 1)).unwrap();
        let play = format!("(New-Object Media.SoundPlayer '{}').PlaySync()", path.display());
        let mut player = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &play]).spawn().unwrap();
        // SAFETY: COM was started above on this thread.
        let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap() };
        let mut voice = Source::open(&devices, Want { kind: Kind::Only(player.id()), track: Track::Voice, mix: false }, None).unwrap();
        let mut rest = Source::open(&devices, Want { kind: Kind::Rest(player.id()), track: Track::Other, mix: false }, None).unwrap();
        let (mut in_voice, mut in_rest, mut at_ok, mut took) = (0f32, 0f32, true, Vec::new());
        while player.try_wait().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(TICK_MS as u64));
            let loud = |p: &[Frame]| p.iter().flatten().fold(0f32, |a, v| a.max(v.abs()));
            voice
                .drain(|_, at, p| {
                    took.push((at, p.len() as i64));
                    (in_voice, at_ok) = (in_voice.max(loud(p)), at_ok && (to_samples(now()) - at).abs() < AUDIO_RATE);
                })
                .unwrap();
            rest.drain(|_, _, p| in_rest = in_rest.max(loud(p))).unwrap();
        }
        let _ = std::fs::remove_file(path);
        println!("program {in_voice}, rest {in_rest}");
        let whole: i64 = took.iter().map(|p| p.1).sum();
        println!("{whole} samples of 96000, {} gaps", took.windows(2).filter(|w| w[1].0 - w[0].0 - w[0].1 > GAP / 4).count());
        assert!((90_000..=97_000).contains(&whole), "some of the sound is missing");
        assert!(in_voice > 0.02 && at_ok);
        assert!(in_rest < in_voice / 4.0, "the rest must not have it (unless something else plays now)");
    }
}
