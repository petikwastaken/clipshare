//! Screen -> GPU colour conversion -> hardware encoder -> buffer. Pictures never leave GPU memory.

use crate::buffer::Buffer;
use crate::codec::{convert, Codec, VideoFormat};
use crate::encoder::{Encoder, Gpu, Step, FPS, KEY_INTERVAL};
use crate::util::{now, Event, SEC};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::core::{factory, IInspectable, Interface};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, SetThreadPriority, SetWaitableTimer, WaitForMultipleObjects, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE,
    THREAD_PRIORITY_HIGHEST, TIMER_ALL_ACCESS,
};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const FRAME: i64 = SEC / FPS as i64;
const KEY_SLOTS: i64 = KEY_INTERVAL / FRAME;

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
    /// A new picture was encoded `slots` after the previous one, `step` is the ideal.
    fn count(&self, slots: i64, step: i64, had_picture: bool) {
        // A longer pause is a still screen (menu, desktop), not a stutter.
        if slots > FPS as i64 / 4 {
            return;
        }
        let missing = (slots / step - 1).max(0) as u64;
        self.moving.fetch_add(missing + 1, Relaxed);
        if had_picture { &self.late } else { &self.not_sent }.fetch_add(missing, Relaxed);
    }
}

/// What matters more. A higher GPU priority for the recorder was measured too and changed nothing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Prefer {
    /// 60 FPS in the clip.
    Clip,
    /// 30 FPS in the clip, half the work.
    Game,
}

impl Prefer {
    /// Slots of the 60 FPS grid per picture.
    fn step(self) -> i64 {
        match self {
            Self::Clip => 1,
            Self::Game => 2,
        }
    }
}

pub struct Monitor {
    pub handle: HMONITOR,
    pub width: u32,
    pub height: u32,
}
unsafe impl Send for Monitor {}
unsafe impl Sync for Monitor {}

/// Primary monitor first.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(handle: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> windows::core::BOOL {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            if GetMonitorInfoW(handle, &mut info).as_bool() {
                let r = info.rcMonitor;
                let monitor = Monitor { handle, width: (r.right - r.left) as u32, height: (r.bottom - r.top) as u32 };
                let list = &mut *(list.0 as *mut Vec<Monitor>);
                let primary = r.left == 0 && r.top == 0;
                list.insert(if primary { 0 } else { list.len() }, monitor);
            }
        }
        true.into()
    }
    let mut list: Vec<Monitor> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut list as *mut _ as isize)) };
    list
}

/// Encoder and graphics card that passed a real test.
pub struct Choice {
    adapter: IDXGIAdapter1,
    pub codec: Codec,
    pub encoder: String,
    pub bitrate: u32,
}
unsafe impl Send for Choice {}
unsafe impl Sync for Choice {}

/// 15 Mbit/s up to 1920x1200, more for more pixels. H.264 needs about a third more for the same picture.
pub fn default_bitrate(codec: Codec, width: u32, height: u32) -> u32 {
    let mbit = match width * height {
        0..=2_304_000 => 15,
        2_304_001..=4_096_000 => 25,
        _ => 45,
    };
    mbit * if codec == Codec::H264 { 1_333_333 } else { 1_000_000 }
}

/// First codec any graphics card can encode, best codec first. The error lists why each one failed.
pub fn choose(monitor: &Monitor, only: Option<Codec>, bitrate: Option<u32>) -> Result<Choice, Vec<String>> {
    let mut adapters = Vec::new();
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| vec![e.message()])?;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            if adapter.GetDesc1().is_ok_and(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0) {
                adapters.push(adapter);
            }
        }
        // The card that drives the monitor first: other ones need a copy between cards.
        adapters.sort_by_key(|a| {
            !(0..).map_while(|i| a.EnumOutputs(i).ok()).any(|o| o.GetDesc().is_ok_and(|d| d.Monitor == monitor.handle))
        });
    }
    let mut reasons = Vec::new();
    for codec in Codec::ALL.into_iter().filter(|c| only.is_none_or(|o| o == *c)) {
        for adapter in &adapters {
            let bitrate = bitrate.unwrap_or_else(|| default_bitrate(codec, monitor.width, monitor.height));
            let result = Gpu::new(adapter).and_then(|gpu| Encoder::probe(&gpu, codec, monitor.width & !1, monitor.height & !1, bitrate));
            match result {
                Ok(encoder) => return Ok(Choice { adapter: adapter.clone(), codec, encoder, bitrate }),
                Err(e) => {
                    let card = unsafe { adapter.GetDesc1() }.map(|d| String::from_utf16_lossy(&d.Description)).unwrap_or_default();
                    reasons.push(format!("{}, {}: {}", card.trim_end_matches('\0'), codec.name(), e));
                }
            }
        }
    }
    Err(reasons)
}

/// Converts the BGRA screen to NV12 (BT.709, limited range) on the GPU.
struct Converter {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    list: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

impl Converter {
    fn new(gpu: &Gpu, width: u32, height: u32) -> windows::core::Result<Self> {
        unsafe {
            let device: ID3D11VideoDevice = gpu.device.cast()?;
            let context: ID3D11VideoContext = gpu.context.cast()?;
            let rate = DXGI_RATIONAL { Numerator: FPS, Denominator: 1 };
            let list = device.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: width,
                InputHeight: height,
                OutputFrameRate: rate,
                OutputWidth: width,
                OutputHeight: height,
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

/// Stops the screen capture when the pipeline ends for any reason.
struct Capture {
    pool: Direct3D11CaptureFramePool,
    session: windows::Graphics::Capture::GraphicsCaptureSession,
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

struct Timer(HANDLE);
impl Timer {
    /// Ordinary waits have 15 ms steps, that is a whole frame.
    fn new() -> windows::core::Result<Self> {
        Ok(Self(unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)? }))
    }
    fn set(&self, delay: i64) {
        let _ = unsafe { SetWaitableTimer(self.0, &-delay.max(1), 0, None, None, false) };
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

const BUFFERS: i32 = 3;

/// Windows copies a picture for us whenever it has a free buffer. A game with 300 FPS would mean 300 copies per second,
/// so used buffers go back one at a time: enough for the clip, and one is always free for the next picture.
struct Buffers {
    used: VecDeque<Direct3D11CaptureFrame>,
    timer: Timer,
    pause: i64,
    released: i64,
}

impl Buffers {
    fn new(prefer: Prefer) -> windows::core::Result<Self> {
        Ok(Self { used: VecDeque::new(), timer: Timer::new()?, pause: FRAME * prefer.step() / 2, released: 0 })
    }
    fn give_back(&mut self, frame: Direct3D11CaptureFrame) {
        self.used.push_back(frame);
        self.release();
    }
    fn release(&mut self) {
        let wait = self.released + self.pause - now();
        if wait > 0 {
            return self.timer.set(wait);
        }
        if let Some(frame) = self.used.pop_front() {
            let _ = frame.Close();
            self.released = now();
        }
        if !self.used.is_empty() {
            self.timer.set(self.pause);
        }
    }
}

/// Records until `stop` (Ok) or until something breaks or changes (Err): then it has to be started again.
/// `key_now` asks for a key frame: the next clip can then start right where the saved one ended.
pub fn record(choice: &Choice, prefer: Prefer, monitor: HMONITOR, buffer: &Buffer, key_now: &AtomicBool, stats: &Stats, stop: &Event) -> Res<()> {
    let _ = unsafe { SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let gpu = Gpu::new(&choice.adapter)?;
    let item: GraphicsCaptureItem = unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(monitor)? };
    let size = item.Size()?;
    let (width, height) = (size.Width as u32 & !1, size.Height as u32 & !1);
    let encoder = Encoder::open(&gpu, choice.codec, width, height, choice.bitrate)?;
    let converter = Converter::new(&gpu, width, height)?;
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
        let result = feed(&gpu, prefer, &item, &encoder, &converter, &credits, key_now, stats, stop, &broken);
        encoder.close();
        result
    })
    .and_then(|stopped| match stopped {
        true => Ok(()),
        false => Err(problem.lock().unwrap().take().unwrap_or_else(|| "zachytávání obrazovky skončilo".into())),
    })
}

/// Returns true after `stop`, false when the output side or the screen source broke.
#[allow(clippy::too_many_arguments)]
fn feed(
    gpu: &Gpu,
    prefer: Prefer,
    item: &GraphicsCaptureItem,
    encoder: &Encoder,
    converter: &Converter,
    credits: &(Mutex<u32>, Condvar),
    key_now: &AtomicBool,
    stats: &Stats,
    stop: &Event,
    broken: &Event,
) -> Res<bool> {
    let size = item.Size()?;
    let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&gpu.device.cast::<IDXGIDevice>()?)?.cast()? };
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, DirectXPixelFormat::B8G8R8A8UIntNormalized, BUFFERS, size)?;
    let capture = Capture { session: pool.CreateCaptureSession(item)?, pool };
    let _ = capture.session.SetIsBorderRequired(false); // Windows 11 only, older ones draw a yellow border
    // Windows can limit the rate by itself, but with anything above 1 ms it randomly falls to 50 pictures per second
    // (a game with 75 FPS on a 74 Hz monitor). So take everything and limit the copies with `Buffers`.
    // Older Windows do not know this and send at most one picture per 16.7 ms.
    let _ = capture.session.SetMinUpdateInterval(TimeSpan { Duration: 1 });
    let arrived = Arc::new(Event::new(false)?);
    let closed = Arc::new(Event::new(true)?);
    let signal = arrived.clone();
    capture.pool.FrameArrived(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
        signal.set();
        Ok(())
    }))?;
    let signal = closed.clone();
    item.Closed(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
        signal.set();
        Ok(())
    }))?;
    capture.session.StartCapture()?;

    let timer = Timer::new()?;
    let mut buffers = Buffers::new(prefer)?;
    // Pictures that came since the last encoded one and were not used.
    let mut replaced = 0;
    // The newest picture stays here: it repeats when nothing moves on the screen.
    let mut last: Option<Direct3D11CaptureFrame> = None;
    let mut fresh = false;
    let (mut slot, mut key_slot) = (0, 0);
    timer.set(5 * SEC);
    loop {
        let handles = [stop.0, broken.0, closed.0, arrived.0, timer.0, buffers.timer.0];
        let woke = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) }.0 - WAIT_OBJECT_0.0;
        match woke {
            0 => return Ok(true),
            1 | 2 => return Ok(false),
            5 => buffers.release(),
            _ => {}
        }
        while let Ok(frame) = capture.pool.TryGetNextFrame() {
            if frame.ContentSize()? != size {
                return Err("změnilo se rozlišení".into());
            }
            if let Some(old) = last.replace(frame) {
                buffers.give_back(old);
            }
            replaced += fresh as i64;
            fresh = true;
        }
        let Some(frame) = &last else {
            if woke == 4 {
                return Err("z obrazovky nepřišel žádný snímek".into());
            }
            continue;
        };
        // A still screen repeats once per second, so every second has its key frame.
        let next = if fresh {
            next_slot(slot, prefer.step(), frame.SystemRelativeTime()?.Duration, woke == 4)
        } else {
            Some(now() * FPS as i64 / SEC).filter(|n| *n >= slot + KEY_SLOTS)
        };
        let Some(next) = next else {
            timer.set(if fresh { FRAME } else { slot_time(slot + KEY_SLOTS + 1) - now() });
            continue;
        };

        let (count, changed) = credits;
        let (mut free, _) = changed.wait_timeout_while(count.lock().unwrap(), Duration::from_millis(FRAME as u64 / 10_000), |c| *c == 0).unwrap();
        if *free == 0 {
            timer.set(FRAME);
            continue;
        }
        *free -= 1;
        drop(free);

        let (sample, picture, slice) = encoder.picture()?;
        let screen: ID3D11Texture2D = unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
        converter.convert(&screen, &picture, slice)?;
        let key = key_now.swap(false, Relaxed) | (next - key_slot >= KEY_SLOTS);
        encoder.submit(&sample, slot_time(next), key)?;
        if key {
            key_slot = next;
        }
        if fresh {
            stats.count(next - slot, prefer.step(), replaced > 0);
        }
        slot = next;
        fresh = false;
        replaced = 0;
        timer.set(KEY_INTERVAL);
    }
}

fn slot_time(slot: i64) -> i64 {
    slot * SEC / FPS as i64
}

/// Pictures get times on an exact 60 FPS grid: ffmpeg and players guess a wrong rate from the times of a 74 Hz monitor.
/// Returns the slot for a picture shown at `time`, or None when its slot is taken. Such a picture waits one more
/// frame (`waited`) and is used only when no newer one replaces it.
/// `step` is 1 for 60 FPS, 2 for 30.
fn next_slot(last: i64, step: i64, time: i64, waited: bool) -> Option<i64> {
    // In tenths of a slot. Up to 0.7 off goes to the neighbour, so a small jitter never skips or doubles anything.
    let ahead = (time * (FPS as i64 * 10) / SEC) - (last + step) * 10;
    match ahead {
        ..-7 if !waited => None,
        ..=7 => Some(last + step),
        _ => Some(last + step + (ahead + 5) / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Slots used for `seconds` of pictures from a monitor with the given refresh rate and a bit of jitter.
    fn slots(hz: f64, seconds: f64, step: i64) -> Vec<i64> {
        let start = 1234.4917; // any phase
        let (mut used, mut last) = (Vec::new(), (start * 60.0) as i64);
        for i in 0..(hz * seconds) as i64 {
            let jitter = [0.0, 0.0004, -0.0004][i as usize % 3];
            let time = ((start + i as f64 / hz + jitter) * SEC as f64) as i64;
            if let Some(slot) = next_slot(last, step, time, false) {
                assert!(slot > last);
                assert!((slot_time(slot) - time).abs() <= FRAME * step, "{hz} Hz, picture {i}");
                used.push(slot);
                last = slot;
            }
        }
        used
    }

    #[test]
    fn every_monitor_gives_60_fps() {
        for hz in [59.94, 60.0, 74.0, 75.0, 120.0, 144.0, 240.0] {
            let count = slots(hz, 20.0, 1).len();
            assert!((1195..=1201).contains(&count), "{hz} Hz: {count}");
        }
        assert_eq!(slots(30.0, 20.0, 1).len(), 600);
        for hz in [60.0, 74.0, 144.0] {
            let count = slots(hz, 20.0, 2).len();
            assert!((590..=601).contains(&count), "{hz} Hz to 30: {count}");
        }
    }

    #[test]
    fn last_picture_before_a_still_screen_is_kept() {
        let time = slot_time(100);
        assert_eq!(next_slot(100, 1, time + SEC / 500, false), None);
        assert_eq!(next_slot(100, 1, time + SEC / 500, true), Some(101));
        assert_eq!(next_slot(100, 1, time + SEC, false), Some(160));
    }

    #[test]
    fn missing_pictures_have_the_right_reason() {
        let s = Stats::default();
        for (slots, step, had) in [(1, 1, true), (3, 1, false), (2, 1, true), (60, 1, false), (2, 2, true), (4, 2, true)] {
            s.count(slots, step, had);
        }
        let get = |n: &AtomicU64| n.load(Relaxed);
        assert_eq!((get(&s.moving), get(&s.not_sent), get(&s.late)), (1 + 3 + 2 + 1 + 2, 2, 2));
    }

    #[test]
    fn bitrate_follows_resolution_and_codec() {
        assert_eq!(default_bitrate(Codec::Hevc, 1920, 1080), 15_000_000);
        assert_eq!(default_bitrate(Codec::Av1, 1920, 1200), 15_000_000);
        assert_eq!(default_bitrate(Codec::Hevc, 2560, 1440), 25_000_000);
        assert_eq!(default_bitrate(Codec::Hevc, 3840, 2160), 45_000_000);
        assert!(default_bitrate(Codec::H264, 1920, 1080) > 19_000_000);
    }
}
