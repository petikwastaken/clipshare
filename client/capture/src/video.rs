//! Screen -> GPU colour conversion -> hardware encoder -> buffer. Pictures never leave GPU memory.

use crate::buffer::Buffer;
use crate::codec::{convert, Codec, VideoFormat};
use crate::encoder::{Encoder, Gpu, Shape, Step, KEY_INTERVAL};
use crate::screen::{Screen, Timer};
use crate::util::{now, Event, SEC};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{LPARAM, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW, ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::System::Threading::{SetThreadPriority, WaitForMultipleObjects, INFINITE, THREAD_PRIORITY_HIGHEST};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Highest rate a clip can have (a faster monitor gives every second picture or fewer).
pub const MAX_FPS: u32 = 240;

#[derive(Default)]
pub struct Stats {
    pub bytes: AtomicU64,
    /// Pictures that a moving screen should have had, and how many of them are missing
    /// because the game or Windows sent none, or because the recorder was late.
    pub moving: AtomicU64,
    pub not_sent: AtomicU64,
    pub late: AtomicU64,
}

impl Stats {
    /// A new picture was encoded `slots` after the previous one.
    fn count(&self, slots: i64, fps: u32, had_picture: bool) {
        // A longer pause is a still screen (menu, desktop), not a stutter.
        if slots > fps as i64 / 4 {
            return;
        }
        let missing = (slots - 1).max(0) as u64;
        self.moving.fetch_add(missing + 1, Relaxed);
        if had_picture { &self.late } else { &self.not_sent }.fetch_add(missing, Relaxed);
    }
}

pub struct Monitor {
    pub handle: HMONITOR,
    /// Path of the device in Windows: the same after a restart and on replugging to the same connector.
    pub id: String,
    /// As the maker calls it, empty when Windows does not know (the built-in one of a notebook).
    pub name: String,
    /// Place on the desktop, the primary one is at 0, 0.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Refresh rate.
    pub hz: u32,
}
// SAFETY: the handle of a monitor is only a number for Windows, any thread may use it.
unsafe impl Send for Monitor {}
// SAFETY: as above, and nothing changes in it.
unsafe impl Sync for Monitor {}

/// Windows cuts 59.94 and 143.86 Hz to 59 and 143. 0 and 1 mean "the default one of the card".
fn whole_hz(hz: u32) -> u32 {
    match hz {
        0 | 1 => 60,
        23 | 29 | 47 | 59 | 71 | 89 | 99 | 119 | 143 | 164 | 179 | 199 | 239 => hz + 1,
        n => n,
    }
}

fn text(wide: &[u16]) -> String {
    String::from_utf16_lossy(wide.split(|c| *c == 0).next().unwrap_or_default())
}

/// (`\\\\.\\DISPLAY1`, id, name) of what is on. Only the first one when two show the same picture.
fn names() -> Vec<(String, String, String)> {
    let header = |kind, size: usize, adapter, id| DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id };
    // SAFETY: both lists have the lengths that are passed with them. The headers say the real size of the structures
    // they start, and all live through the calls.
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).is_err() {
            return Vec::new();
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None).is_err() {
            return Vec::new();
        }
        path.truncate(paths as usize);
        path.iter()
            .filter_map(|p| {
                let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                source.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size_of_val(&source), p.sourceInfo.adapterId, p.sourceInfo.id);
                let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
                target.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of_val(&target), p.targetInfo.adapterId, p.targetInfo.id);
                let ok = DisplayConfigGetDeviceInfo(&mut source.header) == 0 && DisplayConfigGetDeviceInfo(&mut target.header) == 0;
                ok.then(|| (text(&source.viewGdiDeviceName), text(&target.monitorDevicePath), text(&target.monitorFriendlyDeviceName)))
            })
            .collect()
    }
}

/// The monitor from the settings: its id, or a number from 1 (1 = the primary one). `None` = it is not connected.
pub fn pick<'a>(monitors: &'a [Monitor], wanted: &str) -> Option<&'a Monitor> {
    match wanted.parse::<usize>() {
        Ok(n) => monitors.get(n.checked_sub(1)?),
        Err(_) => monitors.iter().find(|m| m.id == wanted),
    }
}

/// Primary monitor first.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(handle: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> windows::core::BOOL {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: Windows passes a valid monitor. The structures have their sizes filled in. `list` is the `Vec` that
        // `monitors` passes below, and nobody else uses it during the call.
        unsafe {
            if GetMonitorInfoW(handle, &mut info as *mut _ as *mut MONITORINFO).as_bool() {
                let r = info.monitorInfo.rcMonitor;
                let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                let known = EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool();
                let hz = whole_hz(if known { mode.dmDisplayFrequency } else { 0 });
                let (width, height) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
                let monitor = Monitor { handle, id: text(&info.szDevice), name: String::new(), x: r.left, y: r.top, width, height, hz };
                let list = &mut *(list.0 as *mut Vec<Monitor>);
                let primary = r.left == 0 && r.top == 0;
                list.insert(if primary { 0 } else { list.len() }, monitor);
            }
        }
        true.into()
    }
    let mut list: Vec<Monitor> = Vec::new();
    // SAFETY: `EnumDisplayMonitors` calls `add` only before it returns, so `list` is alive all the time.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut list as *mut _ as isize)) };
    let names = names();
    for m in &mut list {
        if let Some((_, id, name)) = names.iter().find(|(screen, id, _)| *screen == m.id && !id.is_empty()) {
            (m.id, m.name) = (id.clone(), name.clone());
        }
    }
    list
}

/// Encoder and graphics card that passed a real test.
pub struct Choice {
    pub adapter: IDXGIAdapter1,
    pub codec: Codec,
    pub encoder: String,
    pub bitrate: u32,
    pub fps: u32,
    max_height: Option<u32>,
}
// SAFETY: the graphics adapter in it is free-threaded (DXGI).
unsafe impl Send for Choice {}
// SAFETY: as above, and nothing changes in it.
unsafe impl Sync for Choice {}

/// Size of the picture in the clip: the screen, or smaller when the user chose fewer lines. Encoders need even numbers.
fn clip_size(width: u32, height: u32, max_height: Option<u32>) -> (u32, u32) {
    match max_height.filter(|h| *h < height) {
        Some(h) => ((width as u64 * h as u64 / height as u64) as u32 & !1, h & !1),
        None => (width & !1, height & !1),
    }
}

/// Mbit/s for HEVC at 60 FPS by the number of pixels, then by codec (AV1 needs less for the same picture, H.264 about
/// a third more) and by FPS. So a clip with automatic bitrate is as big as its codec needs.
pub fn default_bitrate(Shape { codec, width, height, fps, .. }: Shape) -> u32 {
    let mbit = match width * height {
        0..=500_000 => 4.0,
        500_001..=1_100_000 => 8.0,
        1_100_001..=2_304_000 => 18.0,
        2_304_001..=4_096_000 => 28.0,
        _ => 50.0,
    };
    let codec = match codec {
        Codec::Av1 => 0.8,
        Codec::Hevc => 1.0,
        Codec::H264 => 4.0 / 3.0,
    };
    let fps = match fps {
        0..=30 => 0.65,
        31..=75 => 1.0,
        n => 0.5 + n as f64 / 120.0,
    };
    (mbit * codec * fps).round() as u32 * 1_000_000
}

/// What the clip should be; `None` = decided here.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Want {
    pub codec: Option<Codec>,
    pub bitrate: Option<u32>,
    /// At most this many lines, otherwise as the screen.
    pub height: Option<u32>,
    /// Otherwise the refresh rate of the monitor.
    pub fps: Option<u32>,
}

impl Want {
    /// What the encoder would have to make on this monitor.
    pub fn shape(&self, monitor: &Monitor, codec: Codec, max_fps: u32) -> Shape {
        let (width, height) = clip_size(monitor.width, monitor.height, self.height);
        let mut shape = Shape { codec, width, height, fps: self.fps.unwrap_or(monitor.hz).clamp(24, max_fps), bitrate: 0 };
        shape.bitrate = self.bitrate.unwrap_or_else(|| default_bitrate(shape));
        shape
    }
}

/// Graphics cards, the one that drives the monitor first: other ones need a copy between cards.
fn adapters(monitor: &Monitor) -> windows::core::Result<Vec<IDXGIAdapter1>> {
    let mut adapters = Vec::new();
    // SAFETY: calls on live COM objects; the descriptions come back by value.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            if adapter.GetDesc1().is_ok_and(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0) {
                adapters.push(adapter);
            }
        }
        adapters.sort_by_key(|a| {
            !(0..).map_while(|i| a.EnumOutputs(i).ok()).any(|o| o.GetDesc().is_ok_and(|d| d.Monitor == monitor.handle))
        });
    }
    Ok(adapters)
}

/// Best codec first, but one this PC cannot play only when nothing else works.
fn by_worth(playable: impl Fn(Codec) -> bool) -> [Codec; 3] {
    let mut all = Codec::ALL;
    all.sort_by_key(|c| !playable(*c));
    all
}

/// First codec any graphics card can encode, best codec first. The error lists why each one failed.
pub fn choose(monitor: &Monitor, want: Want) -> Result<Choice, Vec<String>> {
    let adapters = adapters(monitor).map_err(|e| vec![e.message()])?;
    let mut reasons = Vec::new();
    let codecs = by_worth(crate::encoder::playable);
    // A card may not manage the size at the rate of a fast monitor: then 60 FPS is better than nothing.
    for max_fps in [MAX_FPS, 60] {
        if want.shape(monitor, Codec::Hevc, MAX_FPS).fps <= 60 && max_fps == 60 {
            break;
        }
        for codec in codecs.into_iter().filter(|c| want.codec.is_none_or(|o| o == *c)) {
            let shape = want.shape(monitor, codec, max_fps);
            for adapter in &adapters {
                match Gpu::new(adapter).and_then(|gpu| Encoder::probe(&gpu, shape)) {
                    Ok(encoder) => {
                        return Ok(Choice { adapter: adapter.clone(), codec, encoder, bitrate: shape.bitrate, fps: shape.fps, max_height: want.height })
                    }
                    Err(e) => {
                        // SAFETY: a call on a live COM object; the description comes back by value.
                        let card = unsafe { adapter.GetDesc1() }.map(|d| String::from_utf16_lossy(&d.Description)).unwrap_or_default();
                        reasons.push(format!("{}, {}: {}", card.trim_end_matches('\0'), codec.name(), e));
                    }
                }
            }
        }
    }
    Err(reasons)
}

/// Codecs this PC really encodes on the graphics card, each tried on one frame. The first one is the automatic choice.
pub fn working_codecs(monitor: &Monitor) -> Vec<Codec> {
    by_worth(crate::encoder::playable).into_iter().filter(|c| choose(monitor, Want { codec: Some(*c), ..Want::default() }).is_ok()).collect()
}

/// Converts the BGRA screen to NV12 (BT.709, limited range) on the GPU, smaller when the clip is.
struct Converter {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    list: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

impl Converter {
    fn new(gpu: &Gpu, (width, height): (u32, u32), out: Shape) -> windows::core::Result<Self> {
        // SAFETY: calls on live COM objects; the descriptions live through the calls and the places for results are
        // valid.
        unsafe {
            let device: ID3D11VideoDevice = gpu.device.cast()?;
            let context: ID3D11VideoContext = gpu.context.cast()?;
            let rate = DXGI_RATIONAL { Numerator: out.fps, Denominator: 1 };
            let list = device.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: width,
                InputHeight: height,
                OutputFrameRate: rate,
                OutputWidth: out.width,
                OutputHeight: out.height,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            })?;
            let processor = device.CreateVideoProcessor(&list, 0)?;
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            context.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            let whole = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&whole));
            // Bits: 0 usage, 1 RGB range (0 = full), 2 matrix (1 = BT.709), 3 xvYCC, 4-5 nominal range (1 = 16-235).
            context.VideoProcessorSetStreamColorSpace(&processor, 0, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 });
            context.VideoProcessorSetOutputColorSpace(&processor, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 2 | 1 << 4 });
            Ok(Self { device, context, list, processor })
        }
    }

    fn convert(&self, from: &ID3D11Texture2D, to: &ID3D11Texture2D, slice: u32) -> windows::core::Result<()> {
        let (mut input, mut output) = (None, None);
        let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
        let mut out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
        if slice > 0 {
            out_desc.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2DARRAY;
            out_desc.Anonymous.Texture2DArray = D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: slice, ArraySize: 1 };
        }
        // SAFETY: both textures belong to this device. The view in `stream` is released exactly once, after the call
        // that uses it.
        unsafe {
            self.device.CreateVideoProcessorInputView(from, &self.list, &in_desc, Some(&mut input))?;
            self.device.CreateVideoProcessorOutputView(to, &self.list, &out_desc, Some(&mut output))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(input), ..Default::default() };
            let result = self.context.VideoProcessorBlt(&self.processor, output.as_ref(), 0, std::slice::from_ref(&stream));
            ManuallyDrop::drop(&mut stream.pInputSurface);
            result
        }
    }
}

/// Records until `stop` (Ok) or until something breaks or changes (Err): then it has to be started again.
/// `key_now` asks for a key frame: the next clip can then start right where the saved one ended.
/// `dda`: which way to take the screen, see `screen.rs`.
pub fn record(choice: &Choice, monitor: HMONITOR, dda: bool, buffer: &Buffer, key_now: &AtomicBool, stats: &Stats, stop: &Event) -> Res<()> {
    // SAFETY: the pseudo handle of the current thread is always valid.
    let _ = unsafe { SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let gpu = Gpu::new(&choice.adapter)?;
    let mut screen = crate::screen::open(&gpu, monitor, SEC / choice.fps as i64, dda)?;
    let size = screen.size();
    let (width, height) = clip_size(size.0, size.1, choice.max_height);
    let shape = Shape { codec: choice.codec, width, height, fps: choice.fps, bitrate: choice.bitrate };
    let encoder = Encoder::open(&gpu, shape)?;
    let converter = Converter::new(&gpu, (size.0 & !1, size.1 & !1), shape)?;
    let credits = (Mutex::new(0u32), Condvar::new());
    let broken = Event::new(true)?;
    let problem = Mutex::new(None);

    std::thread::scope(|scope| {
        scope.spawn(|| {
            let run = || -> Res<()> {
                loop {
                    match encoder.step()? {
                        Step::NeedInput => {
                            *credits.0.lock().unwrap() += 1;
                            credits.1.notify_one();
                        }
                        Step::Frame { pts, key, data } => {
                            let (data, private) = convert(choice.codec, &data);
                            let format = private.filter(|_| key).map(|private| VideoFormat { codec: choice.codec, width, height, private });
                            stats.bytes.fetch_add(data.len() as u64, Relaxed);
                            buffer.push_video(pts, key, &data, format)?;
                        }
                        Step::Other => {}
                    }
                }
            };
            *problem.lock().unwrap() = run().err();
            broken.set();
        });
        let result = feed(choice.fps, &mut *screen, &encoder, &converter, &credits, key_now, stats, stop, &broken);
        encoder.close();
        result
    })
    .and_then(|stopped| match stopped {
        true => Ok(()),
        false => Err(screen.problem().map(Into::into).or_else(|| problem.lock().unwrap().take()).unwrap_or_else(|| "zachytávání obrazovky skončilo".into())),
    })
}

/// The loop below wakes up at least every 5 s. A longer pause means that the computer slept.
const SLEPT: i64 = 10 * SEC;
/// An encoder that takes no picture for so long will not take any more.
const STUCK: i64 = 5 * SEC;

/// Returns true after `stop`, false when the output side or the screen source broke.
#[allow(clippy::too_many_arguments)]
fn feed(
    fps: u32,
    screen: &mut dyn Screen,
    encoder: &Encoder,
    converter: &Converter,
    credits: &(Mutex<u32>, Condvar),
    key_now: &AtomicBool,
    stats: &Stats,
    stop: &Event,
    broken: &Event,
) -> Res<bool> {
    // Slots of the time grid: one picture each, a key frame once per second.
    let (frame_time, key_slots) = (SEC / fps as i64, KEY_INTERVAL * fps as i64 / SEC);
    screen.start()?;
    let timer = Timer::new()?;
    // Pictures that came since the last encoded one and were not used.
    let mut replaced = 0;
    let mut fresh = false;
    let (mut slot, mut key_slot) = (0, 0);
    let (mut awake, mut taken) = (now(), now());
    let stuck = |taken: i64| if now() - taken > STUCK { Err("enkodér přestal brát snímky") } else { Ok(()) };
    timer.set(5 * SEC);
    loop {
        let [arrived, closed, tick] = screen.events();
        let handles = [stop.0, broken.0, closed, arrived, timer.0, tick];
        // SAFETY: all handles are open: their owners live longer than this loop.
        let woke = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) }.0 - WAIT_OBJECT_0.0;
        if woke == 0 {
            return Ok(true);
        }
        if now() - std::mem::replace(&mut awake, now()) > SLEPT {
            return Err("počítač spal".into());
        }
        match woke {
            1 | 2 => return Ok(false),
            5 => screen.tick(),
            4 => fresh |= screen.watch()?,
            _ => {}
        }
        while let Some(skipped) = screen.next()? {
            replaced += fresh as i64 + skipped;
            fresh = true;
        }
        let Some((shown, time)) = screen.picture()? else {
            if woke == 4 {
                return Err("z obrazovky nepřišel žádný snímek".into());
            }
            continue;
        };
        // A still screen repeats once per second, so every second has its key frame.
        let next = if fresh {
            next_slot(fps, slot, time, woke == 4)
        } else {
            Some(now() * fps as i64 / SEC).filter(|n| *n >= slot + key_slots)
        };
        let Some(next) = next else {
            timer.set(if fresh { frame_time } else { slot_time(fps, slot + key_slots + 1) - now() });
            continue;
        };

        let (count, changed) = credits;
        let (mut free, _) = changed.wait_timeout_while(count.lock().unwrap(), Duration::from_micros(frame_time as u64 / 10), |c| *c == 0).unwrap();
        if *free == 0 {
            stuck(taken)?;
            timer.set(frame_time);
            continue;
        }
        // The encoder may ask for a picture sooner than it gives the last ones back: one frame later then.
        let Some((sample, picture, slice)) = encoder.free_picture()? else {
            drop(free);
            stuck(taken)?;
            timer.set(frame_time);
            continue;
        };
        *free -= 1;
        drop(free);
        taken = now();

        converter.convert(&shown, &picture, slice)?;
        let key = key_now.swap(false, Relaxed) | (next - key_slot >= key_slots);
        encoder.submit(&sample, slot_time(fps, next), key)?;
        if key {
            key_slot = next;
        }
        if fresh {
            stats.count(next - slot, fps, replaced > 0);
        }
        slot = next;
        fresh = false;
        replaced = 0;
        timer.set(KEY_INTERVAL);
    }
}

fn slot_time(fps: u32, slot: i64) -> i64 {
    slot * SEC / fps as i64
}

/// Pictures get times on an exact grid of `fps`: ffmpeg and players guess a wrong rate from the times of a 74 Hz monitor.
/// Returns the slot for a picture shown at `time`, or None when its slot is taken. Such a picture waits one more
/// frame (`waited`) and is used only when no newer one replaces it.
fn next_slot(fps: u32, last: i64, time: i64, waited: bool) -> Option<i64> {
    // In tenths of a slot. Up to 0.7 off goes to the neighbour, so a small jitter never skips or doubles anything.
    let ahead = (time * (fps as i64 * 10) / SEC) - (last + 1) * 10;
    match ahead {
        ..-7 if !waited => None,
        ..=7 => Some(last + 1),
        _ => Some(last + 1 + (ahead + 5) / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec_this_pc_cannot_play_comes_last() {
        use Codec::*;
        assert_eq!(by_worth(|_| true), [Av1, Hevc, H264]);
        assert_eq!(by_worth(|c| c == H264), [H264, Av1, Hevc]);
        assert_eq!(by_worth(|c| c != Hevc), [Av1, H264, Hevc]);
    }

    /// Slots used for `seconds` of pictures from a monitor with the given refresh rate and a bit of jitter.
    fn slots(hz: f64, seconds: f64, fps: u32) -> Vec<i64> {
        let start = 1234.4917; // any phase
        let (mut used, mut last) = (Vec::new(), (start * fps as f64) as i64);
        for i in 0..(hz * seconds) as i64 {
            let jitter = [0.0, 0.0004, -0.0004][i as usize % 3];
            let time = ((start + i as f64 / hz + jitter) * SEC as f64) as i64;
            if let Some(slot) = next_slot(fps, last, time, false) {
                assert!(slot > last);
                assert!((slot_time(fps, slot) - time).abs() <= SEC / fps as i64, "{hz} Hz, picture {i}");
                used.push(slot);
                last = slot;
            }
        }
        used
    }

    #[test]
    fn picks_the_monitor_by_number_or_id() {
        let one = |id: &str| Monitor { handle: HMONITOR::default(), id: id.into(), name: String::new(), x: 0, y: 0, width: 1920, height: 1080, hz: 60 };
        let list = [one(r"\\?\DISPLAY#A#1"), one(r"\\?\DISPLAY#A#2")];
        let found = |wanted: &str| pick(&list, wanted).map(|m| m.id.as_str());
        assert_eq!(found("1"), Some(r"\\?\DISPLAY#A#1"));
        assert_eq!(found(r"\\?\DISPLAY#A#2"), Some(r"\\?\DISPLAY#A#2"));
        assert_eq!((found("0"), found("3"), found(r"\\?\DISPLAY#B#1")), (None, None, None));
    }

    #[test]
    fn every_monitor_gives_60_fps() {
        for hz in [59.94, 60.0, 74.0, 75.0, 120.0, 144.0, 240.0] {
            let count = slots(hz, 20.0, 60).len();
            assert!((1195..=1201).contains(&count), "{hz} Hz: {count}");
        }
        assert_eq!(slots(30.0, 20.0, 60).len(), 600);
        for hz in [60.0, 74.0, 144.0] {
            let count = slots(hz, 20.0, 30).len();
            assert!((590..=601).contains(&count), "{hz} Hz to 30: {count}");
        }
    }

    #[test]
    fn a_clip_can_have_every_picture_of_the_monitor() {
        // The real rate is never exactly the one Windows tells.
        for (hz, fps) in [(59.94, 60), (73.97, 74), (74.0, 74), (119.88, 120), (143.86, 144), (164.9, 165), (240.0, 240)] {
            let count = slots(hz, 20.0, fps).len() as f64;
            assert!(count > hz * 20.0 * 0.995, "{hz} Hz: {count}");
        }
    }

    #[test]
    fn refresh_rates_are_whole() {
        for (told, hz) in [(59, 60), (60, 60), (74, 74), (75, 75), (119, 120), (143, 144), (144, 144), (164, 165), (239, 240), (1, 60)] {
            assert_eq!(whole_hz(told), hz, "{told}");
        }
    }

    #[test]
    fn last_picture_before_a_still_screen_is_kept() {
        let time = slot_time(60, 100);
        assert_eq!(next_slot(60, 100, time + SEC / 500, false), None);
        assert_eq!(next_slot(60, 100, time + SEC / 500, true), Some(101));
        assert_eq!(next_slot(60, 100, time + SEC, false), Some(160));
    }

    #[test]
    fn missing_pictures_have_the_right_reason() {
        let s = Stats::default();
        for (slots, had) in [(1, true), (3, false), (2, true), (60, false)] {
            s.count(slots, 60, had);
        }
        let get = |n: &AtomicU64| n.load(Relaxed);
        assert_eq!((get(&s.moving), get(&s.not_sent), get(&s.late)), (1 + 3 + 2, 2, 1));
    }

    #[test]
    fn smaller_clips_keep_the_shape() {
        assert_eq!(clip_size(1920, 1200, None), (1920, 1200));
        assert_eq!(clip_size(2560, 1440, Some(1080)), (1920, 1080));
        assert_eq!(clip_size(1920, 1200, Some(720)), (1152, 720));
        assert_eq!(clip_size(1920, 1080, Some(480)), (852, 480));
        assert_eq!(clip_size(1920, 1080, Some(1440)), (1920, 1080));
        assert_eq!(clip_size(1367, 769, None), (1366, 768));
    }

    #[test]
    fn bitrate_follows_resolution_codec_and_fps() {
        let mbit = |codec, width, height, fps| default_bitrate(Shape { codec, width, height, fps, bitrate: 0 }) / 1_000_000;
        assert_eq!(mbit(Codec::Hevc, 1920, 1080, 60), 18);
        assert_eq!(mbit(Codec::Hevc, 1920, 1200, 74), 18);
        assert_eq!(mbit(Codec::Av1, 1920, 1080, 60), 14);
        assert_eq!(mbit(Codec::H264, 1920, 1080, 60), 24);
        assert_eq!(mbit(Codec::Hevc, 1920, 1080, 144), 31);
        assert_eq!(mbit(Codec::Hevc, 852, 480, 60), 4);
        assert_eq!(mbit(Codec::Hevc, 3840, 2160, 60), 50);
    }
}
