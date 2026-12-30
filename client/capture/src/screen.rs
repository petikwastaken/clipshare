//! Where the pictures of the screen come from. Two ways, both without touching the game:
//! - Windows.Graphics.Capture (WGC) on Windows 11,
//! - desktop duplication (`dda.rs`) on Windows 10, where WGC draws a yellow border around the screen that cannot be
//!   turned off. When it cannot be used there, WGC with the border is still better than nothing.

use crate::dda::Dda;
use crate::encoder::Gpu;
use crate::util::{now, Event, SEC};
use crate::video::Res;
use std::collections::VecDeque;
use std::sync::Arc;
use windows::core::{factory, h, IInspectable, Interface};
use windows::Foundation::Metadata::ApiInformation;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::Threading::{CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

pub trait Screen {
    /// Size of the screen in pixels.
    fn size(&self) -> (u32, u32);
    fn start(&mut self) -> Res<()>;
    /// Wait for these: a new picture is here, the source has ended, `tick` should be called.
    fn events(&self) -> [HANDLE; 3];
    fn tick(&mut self) {}
    /// Called about once per second while the screen is still. True = there is a picture nobody announced.
    fn watch(&mut self) -> Res<bool> {
        Ok(false)
    }
    /// Moves to the next picture. `Some` = how many were skipped before it, `None` = no newer one yet.
    fn next(&mut self) -> Res<Option<i64>>;
    /// The newest picture and when it was shown. It stays until `next` finds a newer one.
    fn picture(&self) -> Res<Option<(ID3D11Texture2D, i64)>>;
    /// Why the source has ended.
    fn problem(&self) -> Option<String> {
        None
    }
}

/// Can this Windows record the screen without the yellow border?
pub fn borderless() -> bool {
    ApiInformation::IsPropertyPresent(h!("Windows.Graphics.Capture.GraphicsCaptureSession"), h!("IsBorderRequired")).unwrap_or(false)
}

/// `frame` is the time of one picture in the clip.
pub fn open(gpu: &Gpu, monitor: HMONITOR, frame: i64, dda: bool) -> Res<Box<dyn Screen>> {
    let mut why = None;
    if dda {
        match Dda::open(gpu, monitor, frame) {
            Ok(screen) => {
                crate::say("capture", &[("way", crate::q("dda"))], || "Obraz: Desktop Duplication.".into());
                return Ok(Box::new(screen));
            }
            // The PC is locked or asks for admin rights. Windows gives nothing to anybody now, so try again later.
            Err(e) if e.later => return Err(e.text.into()),
            Err(e) => why = Some(e.text),
        }
    }
    let screen = Wgc::open(gpu, monitor, frame)?;
    let detail = why.as_deref().map_or("null".into(), crate::q);
    crate::say("capture", &[("way", crate::q("wgc")), ("detail", detail)], || match &why {
        Some(why) => format!("Obraz: Windows.Graphics.Capture, protože Desktop Duplication nejde použít ({why})."),
        None => "Obraz: Windows.Graphics.Capture.".into(),
    });
    Ok(Box::new(screen))
}

pub struct Timer(pub HANDLE);
// SAFETY: a handle is only a number for Windows, any thread may use it.
unsafe impl Send for Timer {}

impl Timer {
    /// Ordinary waits have 15 ms steps, that is a whole frame.
    pub fn new() -> windows::core::Result<Self> {
        // SAFETY: no pointers are passed.
        Ok(Self(unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)? }))
    }
    pub fn set(&self, delay: i64) {
        // SAFETY: the handle is open as long as `self`, and the time lives through the call.
        let _ = unsafe { SetWaitableTimer(self.0, &-delay.max(1), 0, None, None, false) };
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        // SAFETY: the handle is ours, open, and nobody uses it after this.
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
    fn new(frame: i64) -> windows::core::Result<Self> {
        Ok(Self { used: VecDeque::new(), timer: Timer::new()?, pause: frame / 2, released: 0 })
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

/// One capture session. Windows never says that it has died, see `Wgc::watch`.
struct Session {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    arrived: Arc<Event>,
}

impl Session {
    fn new(device: &IDirect3DDevice, item: &GraphicsCaptureItem, size: SizeInt32) -> Res<Self> {
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(device, DirectXPixelFormat::B8G8R8A8UIntNormalized, BUFFERS, size)?;
        let session = pool.CreateCaptureSession(item)?;
        Ok(Self { pool, session, arrived: Arc::new(Event::new(false)?) })
    }

    fn start(&self) -> Res<()> {
        let _ = self.session.SetIsBorderRequired(false); // Windows 11 only
        // Windows can limit the rate by itself, but with anything above 1 ms it randomly falls to 50 pictures per second
        // (a game with 75 FPS on a 74 Hz monitor). So take everything and limit the copies with `Buffers`.
        // Older Windows do not know this and send at most one picture per 16.7 ms.
        let _ = self.session.SetMinUpdateInterval(TimeSpan { Duration: 1 });
        let signal = self.arrived.clone();
        self.pool.FrameArrived(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
            signal.set();
            Ok(())
        }))?;
        self.session.StartCapture()?;
        Ok(())
    }
}

/// Stops the screen capture when the pipeline ends for any reason.
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// When to try a new session because the one we have is silent.
struct Patience {
    /// The last picture, or the last try.
    since: i64,
    wait: i64,
    /// Pictures since the last try. The first one says nothing: every new session starts with one.
    pictures: u32,
    /// When the last try was and how long it had been silent before it, until it is clear whether that helped.
    tried: Option<(i64, i64)>,
}

impl Patience {
    const FIRST: i64 = 2 * SEC;
    /// A screen where nothing moves is silent too, so the tries get rarer. Never by much: this is how much of a game is
    /// lost at most.
    const MOST: i64 = 10 * SEC;

    fn new(now: i64) -> Self {
        Self { since: now, wait: Self::FIRST, pictures: 0, tried: None }
    }
    /// `Some` = the last try brought the picture back after so long: pictures flow right since then. When they come
    /// later, somebody has only moved something on a still screen.
    fn picture(&mut self, now: i64) -> Option<i64> {
        let soon = now - self.since < SEC;
        self.since = now;
        self.pictures = if soon { self.pictures + 1 } else { 1 };
        if self.pictures < 10 {
            return None;
        }
        self.wait = Self::FIRST;
        self.tried.take().filter(|(at, _)| now - at < SEC / 2).map(|(_, silent)| silent)
    }
    fn is_over(&self, now: i64) -> bool {
        now - self.since >= self.wait
    }
    fn tried(&mut self, now: i64) {
        self.tried = Some((now, self.tried.map_or(0, |(_, silent)| silent) + now - self.since));
        self.since = now;
        self.wait = (self.wait * 2).min(Self::MOST);
        self.pictures = 0;
    }
}

struct Wgc {
    device: IDirect3DDevice,
    monitor: HMONITOR,
    item: GraphicsCaptureItem,
    size: SizeInt32,
    now: Session,
    closed: Arc<Event>,
    buffers: Buffers,
    patience: Patience,
    /// The newest picture stays here: it repeats when nothing moves on the screen.
    last: Option<Direct3D11CaptureFrame>,
}

fn item_for(monitor: HMONITOR) -> Res<GraphicsCaptureItem> {
    // SAFETY: `monitor` comes from Windows; when it was unplugged meanwhile, the call only fails.
    Ok(unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(monitor)? })
}

impl Wgc {
    fn open(gpu: &Gpu, monitor: HMONITOR, frame: i64) -> Res<Self> {
        let item = item_for(monitor)?;
        let size = item.Size()?;
        // SAFETY: the device is alive and the call takes its own reference to it.
        let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&gpu.device.cast::<IDXGIDevice>()?)?.cast()? };
        let session = Session::new(&device, &item, size)?;
        Ok(Self { device, monitor, item, size, now: session, closed: Arc::new(Event::new(true)?), buffers: Buffers::new(frame)?, patience: Patience::new(now()), last: None })
    }

    fn watch_closed(&self) -> Res<()> {
        let signal = self.closed.clone();
        self.item.Closed(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
            signal.set();
            Ok(())
        }))?;
        Ok(())
    }

    /// A new session next to the silent one. It takes its place only once it has a picture: there is none while the
    /// monitor sleeps.
    fn renew(&mut self) -> Res<bool> {
        let item = item_for(self.monitor)?;
        let session = Session::new(&self.device, &item, self.size)?;
        session.start()?;
        if !session.arrived.wait(300) {
            return Ok(false);
        }
        let Ok(frame) = session.pool.TryGetNextFrame() else { return Ok(false) };
        if frame.ContentSize()? != self.size {
            return Err("změnilo se rozlišení".into());
        }
        // The pictures of the old session go before it does.
        self.buffers.used.drain(..).chain(self.last.take()).for_each(|f| drop(f.Close()));
        self.last = Some(frame);
        self.now = session;
        self.item = item;
        self.watch_closed()?;
        Ok(true)
    }
}

impl Screen for Wgc {
    fn size(&self) -> (u32, u32) {
        (self.size.Width as u32, self.size.Height as u32)
    }

    fn start(&mut self) -> Res<()> {
        self.watch_closed()?;
        self.patience = Patience::new(now());
        self.now.start()
    }

    fn events(&self) -> [HANDLE; 3] {
        [self.now.arrived.0, self.closed.0, self.buffers.timer.0]
    }

    fn tick(&mut self) {
        self.buffers.release();
    }

    /// A session can stop sending pictures without a word: after Windows started, one gave the desktop from before a
    /// game for the whole evening. A still screen looks the same from here, but a new session always starts with
    /// what is on the screen now.
    fn watch(&mut self) -> Res<bool> {
        if self.last.is_none() || !self.patience.is_over(now()) {
            return Ok(false);
        }
        let renewed = self.renew()?;
        self.patience.tried(now());
        Ok(renewed)
    }

    fn next(&mut self) -> Res<Option<i64>> {
        let Ok(frame) = self.now.pool.TryGetNextFrame() else { return Ok(None) };
        if frame.ContentSize()? != self.size {
            return Err("změnilo se rozlišení".into());
        }
        if let Some(silent) = self.patience.picture(now()) {
            crate::say("renewed", &[("silent", (silent / SEC).to_string())], || "Záznam obrazovky umlkl, spustil jsem ho znovu.".into());
        }
        if let Some(old) = self.last.replace(frame) {
            self.buffers.give_back(old);
        }
        Ok(Some(0))
    }

    fn picture(&self) -> Res<Option<(ID3D11Texture2D, i64)>> {
        let Some(frame) = &self.last else { return Ok(None) };
        // SAFETY: calls on live COM objects; the surface of a captured frame always is a D3D11 texture, otherwise the
        // call fails.
        let texture = unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
        Ok(Some((texture, frame.SystemRelativeTime()?.Duration)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_screen_is_tried_again_but_not_all_the_time() {
        let mut p = Patience::new(0);
        assert!(!p.is_over(SEC) && p.is_over(2 * SEC));
        // Nothing moves: 2, 4, 8, 10, 10... seconds between the tries.
        let (mut now, mut waits) = (0, Vec::new());
        for _ in 0..5 {
            let from = now;
            while !p.is_over(now) {
                now += SEC;
            }
            p.tried(now);
            waits.push((now - from) / SEC);
        }
        assert_eq!(waits, [2, 4, 8, 10, 10]);
        // A clock that moves once per second is not a game, that a session works is clear only when pictures flow.
        for _ in 0..20 {
            now += SEC;
            assert_eq!(p.picture(now), None);
        }
        let flow = |p: &mut Patience, from: i64| -> Vec<i64> { (1..=60).filter_map(|i| p.picture(from + i * SEC / 60)).collect() };
        // Somebody came back to a still screen: nothing was broken.
        assert_eq!(flow(&mut p, now), []);
        now += SEC;
        assert!(!p.is_over(now + SEC) && p.is_over(now + 2 * SEC));
        // The new session has pictures at once: the old one was dead.
        now += 3 * SEC;
        p.tried(now);
        assert_eq!(flow(&mut p, now), [3 * SEC]);
    }

    /// Needs a screen where something moves all the time: `cargo test -p clipshare-capture --release -- --ignored dead`
    #[test]
    #[ignore]
    fn a_dead_session_is_replaced() {
        // SAFETY: starting COM and Media Foundation has no conditions; the rest are calls on live COM objects.
        unsafe {
            use windows::Win32::{Media::MediaFoundation::*, System::Com::*};
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap();
        }
        let monitors = crate::video::monitors();
        let choice = crate::video::choose(&monitors[0], crate::video::Want::default()).ok().unwrap();
        let gpu = Gpu::new(&choice.adapter).unwrap();
        let mut screen = Wgc::open(&gpu, monitors[0].handle, SEC / 60).unwrap();
        screen.start().unwrap();
        let count = |screen: &mut Wgc, ms: i64| {
            let (until, mut n) = (now() + ms * SEC / 1000, 0);
            while now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
                screen.tick();
                n += screen.next().unwrap().is_some() as u32;
            }
            n
        };
        let before = count(&mut screen, 1500);
        // Nobody is told about this, the same as when it happened for real.
        screen.now.session.Close().unwrap();
        count(&mut screen, 100);
        let dead = count(&mut screen, 1000);
        assert!(!screen.closed.wait(0) && !screen.watch().unwrap());
        count(&mut screen, 1200);
        let from = now();
        let renewed = screen.watch().unwrap();
        let took = (now() - from) / (SEC / 1000);
        let after = count(&mut screen, 1500);
        println!("before {before}, dead {dead}, renewed {renewed} in {took} ms, after {after}");
        assert!(before > 30 && dead == 0 && renewed && after > 30);
    }
}
