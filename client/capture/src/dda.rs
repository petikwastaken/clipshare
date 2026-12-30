//! Pictures of the screen by desktop duplication (DXGI), for Windows 10: no yellow border.
//!
//! Windows tells about a new picture only to a thread that waits for it, so there is one (`Grabber`). It copies the
//! picture on the graphics card, draws the mouse cursor into the copy (Windows gives it apart) and hands it over.
//! A fullscreen game, the lock screen and the question for admin rights take the screen away for a moment. The grabber
//! then opens it again by itself, so the buffer with the last minutes stays.

use crate::encoder::Gpu;
use crate::screen::{Screen, Timer};
use crate::util::{from_qpc, now, Event};
use crate::video::Res;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use windows::core::{s, w, Interface, PCSTR};
use windows::Win32::Foundation::{FreeLibrary, E_ACCESSDENIED, E_FAIL, HANDLE, HMODULE, POINT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, WaitForMultipleObjects, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_DESKTOPSWITCH, WINEVENT_OUTOFCONTEXT};

/// Why duplication cannot be used. `later`: only now (the PC is locked), otherwise never for this screen.
pub struct Refused {
    pub later: bool,
    pub text: String,
}

impl From<windows::core::Error> for Refused {
    fn from(e: windows::core::Error) -> Self {
        let later = [E_ACCESSDENIED, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_SESSION_DISCONNECTED].contains(&e.code());
        Self { later, text: format!("{} ({:08X})", e.message(), e.code().0) }
    }
}

fn never(text: &str) -> Refused {
    Refused { later: false, text: text.into() }
}

/// Set when Windows goes to another desktop: the lock screen and the question for admin rights, and back.
fn desktop_switch() -> &'static Event {
    static SWITCH: OnceLock<Event> = OnceLock::new();
    SWITCH.get_or_init(|| Event::new(false).expect("event"))
}

unsafe extern "system" fn on_desktop_switch(_: HWINEVENTHOOK, _: u32, _: windows::Win32::Foundation::HWND, _: i32, _: i32, _: u32, _: u32) {
    desktop_switch().set();
}

/// Only from a thread that handles window messages.
pub fn watch_desktop() {
    // SAFETY: `on_desktop_switch` has the signature Windows wants and is a function, so it never goes away.
    let _ = unsafe { SetWinEventHook(EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH, None, Some(on_desktop_switch), 0, 0, WINEVENT_OUTOFCONTEXT) };
}

/// Duplication of the monitor. Everything is asked again each time: the old answers are wrong after a change of the
/// resolution.
fn duplicate(gpu: &Gpu, monitor: HMONITOR) -> Result<(IDXGIOutputDuplication, (u32, u32)), Refused> {
    // SAFETY: only calls on live COM objects; the descriptions come back by value.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let adapter = (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .find(|a| a.GetDesc1().is_ok_and(|d| d.AdapterLuid == gpu.luid))
            .ok_or_else(|| never("grafika zmizela"))?;
        // In a notebook the encoder may be on the other graphics card; only the one with the screen can duplicate it.
        let output = (0..)
            .map_while(|i| adapter.EnumOutputs(i).ok())
            .find(|o| o.GetDesc().is_ok_and(|d| d.Monitor == monitor))
            .ok_or_else(|| never("monitor je připojený k jiné grafice"))?;
        let found = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&gpu.device)?;
        let desc = found.GetDesc();
        if ![DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED].contains(&desc.Rotation) {
            return Err(never("otočený monitor"));
        }
        Ok((found, (desc.ModeDesc.Width, desc.ModeDesc.Height)))
    }
}

/// A copy of the screen with the cursor in it.
struct Copy {
    texture: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    time: i64,
}

impl Copy {
    fn new(device: &ID3D11Device, (width, height): (u32, u32)) -> windows::core::Result<Self> {
        let texture = texture(device, width, height, D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0, None)?;
        let mut target = None;
        // SAFETY: `texture` belongs to `device`, and `target` is a valid place for the result.
        unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut target))? };
        Ok(Self { texture, target: target.ok_or(E_FAIL)?, time: 0 })
    }
}

/// BGRA texture, with `pixels` or empty.
fn texture(device: &ID3D11Device, width: u32, height: u32, bind: i32, pixels: Option<&[u8]>) -> windows::core::Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind as u32,
        ..Default::default()
    };
    let data = pixels.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr() as *const c_void, SysMemPitch: width * 4, SysMemSlicePitch: 0 });
    let mut made = None;
    // SAFETY: `data` points to `pixels`, at least `width * height * 4` bytes, and both live through the call. `made` is
    // a valid place for the result.
    unsafe { device.CreateTexture2D(&desc, data.as_ref().map(|d| d as *const _), Some(&mut made))? };
    Ok(made.ok_or(E_FAIL)?)
}

/// What the grabber and the recorder share: three copies go round, one is being written, one is the newest, one is in use.
#[derive(Default)]
struct Round {
    free: Vec<Copy>,
    newest: Option<Copy>,
    skipped: i64,
    problem: Option<String>,
}

struct Shared {
    round: Mutex<Round>,
    arrived: Event,
    closed: Event,
    quit: Event,
}
// SAFETY: the device is protected for more threads (`Gpu::new`), so its textures may be used from any of them.
unsafe impl Send for Shared {}
// SAFETY: as above; what changes is behind a lock.
unsafe impl Sync for Shared {}

pub struct Dda {
    size: (u32, u32),
    shared: Arc<Shared>,
    never: Timer,
    grabber: Option<Grabber>,
    thread: Option<JoinHandle<()>>,
    last: Option<Copy>,
}

impl Dda {
    pub fn open(gpu: &Gpu, monitor: HMONITOR, frame: i64) -> Result<Self, Refused> {
        let (source, size) = duplicate(gpu, monitor)?;
        let free = (0..3).map(|_| Copy::new(&gpu.device, size)).collect::<windows::core::Result<_>>()?;
        let shared = Arc::new(Shared {
            round: Mutex::new(Round { free, ..Default::default() }),
            arrived: Event::new(false)?,
            closed: Event::new(true)?,
            quit: Event::new(true)?,
        });
        let grabber = Grabber {
            gpu: gpu.clone(),
            monitor,
            size,
            frame,
            source: Some(source),
            cursor: Cursor::new(&gpu.device)?,
            timer: Timer::new()?,
            shared: shared.clone(),
        };
        Ok(Self { size, shared, never: Timer::new()?, grabber: Some(grabber), thread: None, last: None })
    }
}

impl Screen for Dda {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn start(&mut self) -> Res<()> {
        let Some(mut grabber) = self.grabber.take() else { return Ok(()) };
        let work = move || {
            // SAFETY: the pseudo handle of the current thread is always valid.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
            if let Err(e) = grabber.run() {
                grabber.shared.round.lock().unwrap().problem = Some(e.to_string());
                grabber.shared.closed.set();
            }
        };
        self.thread = Some(std::thread::Builder::new().name("screen".into()).stack_size(256 * 1024).spawn(work)?);
        Ok(())
    }

    fn events(&self) -> [HANDLE; 3] {
        [self.shared.arrived.0, self.shared.closed.0, self.never.0]
    }

    fn next(&mut self) -> Res<Option<i64>> {
        let mut round = self.shared.round.lock().unwrap();
        let Some(copy) = round.newest.take() else { return Ok(None) };
        if let Some(old) = self.last.replace(copy) {
            round.free.push(old);
        }
        Ok(Some(std::mem::take(&mut round.skipped)))
    }

    fn picture(&self) -> Res<Option<(ID3D11Texture2D, i64)>> {
        Ok(self.last.as_ref().map(|c| (c.texture.clone(), c.time)))
    }

    fn problem(&self) -> Option<String> {
        self.shared.round.lock().unwrap().problem.take()
    }
}

impl Drop for Dda {
    fn drop(&mut self) {
        self.shared.quit.set();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// How long one wait for a picture is: after it the grabber looks whether it should end.
const WAIT_MS: u32 = 250;

struct Grabber {
    gpu: Gpu,
    monitor: HMONITOR,
    size: (u32, u32),
    frame: i64,
    source: Option<IDXGIOutputDuplication>,
    cursor: Cursor,
    timer: Timer,
    shared: Arc<Shared>,
}
// SAFETY: it is moved to its thread once, before it starts, and the COM objects in it are free-threaded.
unsafe impl Send for Grabber {}

impl Grabber {
    /// Until `quit` (Ok) or until something breaks (Err).
    fn run(&mut self) -> Res<()> {
        let mut first = true;
        // How many times in a row the screen was opened and gave no picture.
        let lost = Cell::new(0);
        let lose = |source: &mut Option<IDXGIOutputDuplication>, e: windows::core::Error| -> Res<()> {
            lost.set(lost.get() + 1);
            // The graphics card itself is gone, or this never works: everything has to start over.
            if lost.get() > 5 || [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG].contains(&e.code()) {
                return Err(format!("obrazovka: {} ({:08X})", e.message(), e.code().0).into());
            }
            *source = None;
            Ok(())
        };
        while !self.shared.quit.wait(0) {
            let Some(source) = self.source.clone() else {
                if !self.open_again()? {
                    return Ok(());
                }
                continue;
            };
            let (mut info, mut picture) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            // SAFETY: `info` and `picture` are valid places for the result and live through the call.
            match unsafe { source.AcquireNextFrame(WAIT_MS, &mut info, &mut picture) } {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                // Another desktop gives more errors than DXGI_ERROR_ACCESS_LOST, so any of them means "open it again".
                Err(e) => {
                    lose(&mut self.source, e)?;
                    continue;
                }
            }
            let taken = now();
            let cursor_changed = match self.cursor.update(&self.gpu.device, &source, &info) {
                Ok(changed) => changed,
                Err(e) => {
                    lose(&mut self.source, e)?;
                    continue;
                }
            };
            if info.LastPresentTime != 0 || cursor_changed || first {
                first = false;
                let time = match info.LastPresentTime.max(info.LastMouseUpdateTime) {
                    0 => taken,
                    t => from_qpc(t).min(taken),
                };
                let screen: ID3D11Texture2D = picture.ok_or(windows::core::Error::from(E_FAIL))?.cast()?;
                self.hand_over(&screen, time, info.AccumulatedFrames.saturating_sub(1) as i64)?;
                lost.set(0);
            }
            // Windows does not copy anything for us while the picture is held. A game with 300 FPS would otherwise mean
            // 300 copies per second.
            self.timer.set(taken + self.frame / 2 - now());
            // SAFETY: both handles are open: `shared` and `timer` own them.
            unsafe { WaitForMultipleObjects(&[self.shared.quit.0, self.timer.0], false, 1000) };
            // A lost screen shows in the next `AcquireNextFrame`.
            // SAFETY: a call on a live COM object. The picture is not used after this.
            let _ = unsafe { source.ReleaseFrame() };
        }
        Ok(())
    }

    fn hand_over(&mut self, screen: &ID3D11Texture2D, time: i64, missed: i64) -> Res<()> {
        let copy = {
            let mut round = self.shared.round.lock().unwrap();
            let free = round.free.pop();
            free.or_else(|| {
                round.skipped += 1;
                round.newest.take()
            })
        };
        let Some(mut copy) = copy else { return Err("došly kopie obrazu".into()) };
        copy.time = time;
        // SAFETY: both textures are alive and belong to the device of this context. When their sizes differ, Direct3D
        // only ignores the call.
        unsafe { self.gpu.context.CopyResource(&copy.texture, screen) };
        self.cursor.draw(&self.gpu.context, &copy.target);
        let mut round = self.shared.round.lock().unwrap();
        round.skipped += missed;
        if let Some(old) = round.newest.replace(copy) {
            round.skipped += 1;
            round.free.push(old);
        }
        drop(round);
        self.shared.arrived.set();
        Ok(())
    }

    /// After a fullscreen switch it works at once. A locked PC refuses until Windows tells that the desktop is back.
    /// False = quit.
    fn open_again(&mut self) -> Res<bool> {
        for attempt in 0.. {
            match duplicate(&self.gpu, self.monitor) {
                Ok((_, size)) if size != self.size => return Err("změnilo se rozlišení".into()),
                Ok((source, _)) => {
                    self.source = Some(source);
                    break;
                }
                // Not possible for this screen any more: start over, `screen::open` finds another way.
                Err(e) if !e.later && attempt > 5 => return Err(e.text.into()),
                Err(_) => {}
            }
            let pause = if attempt < 6 { 25 << attempt } else { 10_000 };
            // SAFETY: both handles are open: `shared` owns one, the other is never closed.
            let woke = unsafe { WaitForMultipleObjects(&[self.shared.quit.0, desktop_switch().0], false, pause) };
            if woke == WAIT_OBJECT_0 {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// The mouse cursor as pictures: one is laid over the screen, the other inverts the colours under it (the text cursor
/// is mostly that).
struct Cursor {
    visible: bool,
    at: POINT,
    size: (u32, u32),
    over: Option<ID3D11ShaderResourceView>,
    invert: Option<ID3D11ShaderResourceView>,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    over_blend: ID3D11BlendState,
    invert_blend: ID3D11BlendState,
}

/// A rectangle over the whole viewport with the texture on it.
const SHADERS: &str = "
Texture2D t; SamplerState s;
float4 vs(uint i : SV_VertexID, out float2 at : TEXCOORD) : SV_Position { at = float2(i & 1, i >> 1); return float4(at.x * 2 - 1, 1 - at.y * 2, 0, 1); }
float4 ps(float4 p : SV_Position, float2 at : TEXCOORD) : SV_Target { return t.Sample(s, at); }
";

impl Cursor {
    fn new(device: &ID3D11Device) -> windows::core::Result<Self> {
        let [vs, ps] = compile(SHADERS, [(s!("vs"), s!("vs_4_0")), (s!("ps"), s!("ps_4_0"))])?;
        let (mut vertex, mut pixel) = (None, None);
        // SAFETY: the shaders are whole compiled programs from `compile`; `vertex` and `pixel` are valid places for the
        // results.
        unsafe {
            device.CreateVertexShader(&vs, None, Some(&mut vertex))?;
            device.CreatePixelShader(&ps, None, Some(&mut pixel))?;
        }
        Ok(Self {
            visible: false,
            at: POINT::default(),
            size: (0, 0),
            over: None,
            invert: None,
            vertex: vertex.ok_or(E_FAIL)?,
            pixel: pixel.ok_or(E_FAIL)?,
            over_blend: blend(device, D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA)?,
            invert_blend: blend(device, D3D11_BLEND_INV_DEST_COLOR, D3D11_BLEND_INV_SRC_COLOR)?,
        })
    }

    /// True when the picture changes with it.
    fn update(&mut self, device: &ID3D11Device, source: &IDXGIOutputDuplication, info: &DXGI_OUTDUPL_FRAME_INFO) -> windows::core::Result<bool> {
        let mut changed = false;
        if info.LastMouseUpdateTime != 0 {
            let visible = info.PointerPosition.Visible.as_bool();
            changed = visible || self.visible;
            self.visible = visible;
            if visible {
                self.at = info.PointerPosition.Position;
            }
        }
        if info.PointerShapeBufferSize > 0 {
            let mut bytes = vec![0u8; info.PointerShapeBufferSize as usize];
            let (mut needed, mut shape) = (0, DXGI_OUTDUPL_POINTER_SHAPE_INFO::default());
            // SAFETY: `bytes` has exactly the size that is passed, and `needed` and `shape` are valid places for the
            // results.
            unsafe { source.GetFramePointerShape(bytes.len() as u32, bytes.as_mut_ptr() as *mut c_void, &mut needed, &mut shape)? };
            let layers = layers(&shape, &bytes);
            self.size = layers.size;
            (self.over, self.invert) = (layer(device, layers.size, layers.over)?, layer(device, layers.size, layers.invert)?);
            changed |= self.visible;
        }
        Ok(changed)
    }

    fn draw(&self, context: &ID3D11DeviceContext, target: &ID3D11RenderTargetView) {
        if !self.visible || self.size.0 == 0 {
            return;
        }
        let place = D3D11_VIEWPORT {
            TopLeftX: self.at.x as f32,
            TopLeftY: self.at.y as f32,
            Width: self.size.0 as f32,
            Height: self.size.1 as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        // SAFETY: all objects belong to the device of `context`, and only this thread uses it now. The slices live
        // through the calls.
        unsafe {
            context.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            context.RSSetViewports(Some(&[place]));
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.VSSetShader(&self.vertex, None);
            context.PSSetShader(&self.pixel, None);
            for (layer, blend) in [(&self.over, &self.over_blend), (&self.invert, &self.invert_blend)] {
                if layer.is_some() {
                    context.PSSetShaderResources(0, Some(std::slice::from_ref(layer)));
                    context.OMSetBlendState(blend, None, u32::MAX);
                    context.Draw(4, 0);
                }
            }
            // The colour conversion reads the texture next, it must not be a target any more.
            context.OMSetRenderTargets(None, None);
        }
    }
}

fn layer(device: &ID3D11Device, (width, height): (u32, u32), pixels: Option<Vec<u8>>) -> windows::core::Result<Option<ID3D11ShaderResourceView>> {
    let Some(pixels) = pixels else { return Ok(None) };
    let texture = texture(device, width, height, D3D11_BIND_SHADER_RESOURCE.0, Some(&pixels))?;
    let mut view = None;
    // SAFETY: `texture` belongs to `device`, and `view` is a valid place for the result.
    unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut view))? };
    Ok(view)
}

fn blend(device: &ID3D11Device, source: D3D11_BLEND, target: D3D11_BLEND) -> windows::core::Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: source,
        DestBlend: target,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ZERO,
        DestBlendAlpha: D3D11_BLEND_ONE,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let mut made = None;
    // SAFETY: `desc` lives through the call, and `made` is a valid place for the result.
    unsafe { device.CreateBlendState(&desc, Some(&mut made))? };
    made.ok_or_else(|| E_FAIL.into())
}

/// The compiler is a part of Windows 10. It goes away again after use, it has 4 MB.
fn compile<const N: usize>(text: &str, parts: [(PCSTR, PCSTR); N]) -> windows::core::Result<[Vec<u8>; N]> {
    type D3DCompile = unsafe extern "system" fn(
        *const c_void, usize, PCSTR, *const c_void, *mut c_void, PCSTR, PCSTR, u32, u32, *mut Option<ID3DBlob>, *mut Option<ID3DBlob>,
    ) -> windows::core::HRESULT;
    struct Library(HMODULE);
    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: the library was loaded once by `LoadLibraryExW`, and nothing from it is used after this.
            let _ = unsafe { FreeLibrary(self.0) };
        }
    }
    // SAFETY: `D3DCompile` has the signature of the documentation of d3dcompiler_47.dll. The library outlives `run`,
    // which is dropped first. The compiled program is copied before its blob is released.
    unsafe {
        let library = Library(LoadLibraryExW(w!("d3dcompiler_47.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?);
        let run: D3DCompile = std::mem::transmute(GetProcAddress(library.0, s!("D3DCompile")).ok_or(E_FAIL)?);
        let mut out = [const { Vec::new() }; N];
        for (code, (name, target)) in out.iter_mut().zip(parts) {
            let (mut blob, mut errors) = (None, None);
            run(text.as_ptr() as *const c_void, text.len(), PCSTR::null(), std::ptr::null(), std::ptr::null_mut(), name, target, 0, 0, &mut blob, &mut errors).ok()?;
            let blob = blob.ok_or(E_FAIL)?;
            *code = std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()).to_vec();
        }
        Ok(out)
    }
}

struct Layers {
    size: (u32, u32),
    over: Option<Vec<u8>>,
    invert: Option<Vec<u8>>,
}

/// The three kinds of cursors Windows has, as BGRA pictures.
fn layers(shape: &DXGI_OUTDUPL_POINTER_SHAPE_INFO, bytes: &[u8]) -> Layers {
    let (width, pitch) = (shape.Width as usize, shape.Pitch as usize);
    let mono = shape.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32;
    // A black and white one has two masks below each other.
    let height = if mono { shape.Height / 2 } else { shape.Height } as usize;
    let (mut over, mut invert) = (vec![0u8; width * height * 4], vec![0u8; width * height * 4]);
    let byte = |at: usize| bytes.get(at).copied().unwrap_or(0);
    for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
        let to = (y * width + x) * 4..(y * width + x) * 4 + 4;
        if mono {
            let bit = |row: usize| byte(row * pitch + x / 8) >> (7 - x % 8) & 1 == 1;
            match (bit(y), bit(y + height)) {
                (false, false) => over[to].copy_from_slice(&[0, 0, 0, 255]),
                (false, true) => over[to].copy_from_slice(&[255; 4]),
                (true, false) => {}
                (true, true) => invert[to].copy_from_slice(&[255; 4]),
            }
            continue;
        }
        let from = y * pitch + x * 4;
        let [b, g, r, a] = [0, 1, 2, 3].map(|i| byte(from + i));
        if shape.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32 {
            match a {
                0 => over[to].copy_from_slice(&[b, g, r, 255]),
                _ => invert[to].copy_from_slice(&[b, g, r, 255]),
            }
        } else {
            over[to].copy_from_slice(&[b, g, r, a]);
        }
    }
    let some = |p: Vec<u8>, used: &dyn Fn(&[u8]) -> bool| p.chunks(4).any(used).then_some(p);
    Layers {
        size: (width as u32, height as u32),
        over: some(over, &|p| p[3] > 0),
        invert: some(invert, &|p| p[..3] != [0; 3]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(kind: DXGI_OUTDUPL_POINTER_SHAPE_TYPE, width: u32, height: u32, pitch: u32) -> DXGI_OUTDUPL_POINTER_SHAPE_INFO {
        DXGI_OUTDUPL_POINTER_SHAPE_INFO { Type: kind.0 as u32, Width: width, Height: height, Pitch: pitch, HotSpot: POINT::default() }
    }

    #[test]
    fn black_and_white_cursor() {
        // Four pixels: black, white, nothing, inverted.
        let l = layers(&shape(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME, 4, 2, 1), &[0b0011_0000, 0b0101_0000]);
        assert_eq!(l.size, (4, 1));
        assert_eq!(l.over.unwrap(), [[0, 0, 0, 255], [255; 4], [0; 4], [0; 4]].concat());
        assert_eq!(l.invert.unwrap(), [[0; 4], [0; 4], [0; 4], [255; 4]].concat());
    }

    #[test]
    fn coloured_cursor_has_its_alpha_and_rows() {
        // Rows can be longer than the picture.
        let l = layers(&shape(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 1, 2, 8), &[1, 2, 3, 128, 9, 9, 9, 9, 4, 5, 6, 255, 9, 9, 9, 9]);
        assert_eq!((l.size, l.over.unwrap(), l.invert), ((1, 2), vec![1, 2, 3, 128, 4, 5, 6, 255], None));
    }

    #[test]
    fn masked_cursor_replaces_or_inverts() {
        let l = layers(&shape(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR, 3, 1, 12), &[1, 2, 3, 0, 255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(l.over.unwrap(), [[1, 2, 3, 255], [0; 4], [0; 4]].concat());
        assert_eq!(l.invert.unwrap()[4..8], [255; 4]);
    }

    #[test]
    fn a_broken_cursor_does_not_crash() {
        let l = layers(&shape(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 32, 32, 128), &[255; 10]);
        assert_eq!(l.size, (32, 32));
    }

    /// Really drawn, by the software graphics card of Windows: black, white, nothing and inverted over one colour.
    #[test]
    fn cursor_is_drawn_into_the_picture() {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        const SCREEN: [u8; 4] = [10, 100, 200, 255];
        let (mut device, mut context) = (None, None);
        // SAFETY: `device` and `context` are valid places for the results.
        unsafe {
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).unwrap();
        }
        let (device, context) = (device.unwrap(), context.unwrap());
        let mut cursor = Cursor::new(&device).unwrap();
        let made = layers(&shape(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME, 4, 2, 1), &[0b0011_0000, 0b0101_0000]);
        cursor.over = layer(&device, made.size, made.over).unwrap();
        cursor.invert = layer(&device, made.size, made.invert).unwrap();
        (cursor.size, cursor.visible) = (made.size, true);
        let draw = |cursor: &Cursor| -> Vec<[u8; 4]> {
            let copy = Copy::new(&device, (6, 3)).unwrap();
            let screen = texture(&device, 6, 3, D3D11_BIND_SHADER_RESOURCE.0, Some(&SCREEN.repeat(18))).unwrap();
            let desc = D3D11_TEXTURE2D_DESC {
                Width: 6, Height: 3, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default()
            };
            let (mut back, mut map) = (None, D3D11_MAPPED_SUBRESOURCE::default());
            // SAFETY: `Map` succeeded, so `pData` points to three rows of `RowPitch` bytes, at least 24 each. They are
            // copied before the texture is released.
            unsafe {
                context.CopyResource(&copy.texture, &screen);
                cursor.draw(&context, &copy.target);
                device.CreateTexture2D(&desc, None, Some(&mut back)).unwrap();
                let back = back.unwrap();
                context.CopyResource(&back, &copy.texture);
                context.Map(&back, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
                let row = |y: usize| std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), 24);
                (0..3).flat_map(|y| row(y).chunks(4).map(|p| p.try_into().unwrap()).collect::<Vec<[u8; 4]>>()).collect()
            }
        };
        cursor.at = POINT { x: 1, y: 1 };
        let mut expected = vec![SCREEN; 18];
        (expected[7], expected[8], expected[10]) = ([0, 0, 0, 255], [255; 4], [245, 155, 55, 255]);
        assert_eq!(draw(&cursor), expected);
        // Partly outside of the screen.
        cursor.at = POINT { x: -1, y: 0 };
        let mut expected = vec![SCREEN; 18];
        (expected[0], expected[2]) = ([255; 4], [245, 155, 55, 255]);
        assert_eq!(draw(&cursor), expected);
        cursor.visible = false;
        assert_eq!(draw(&cursor), vec![SCREEN; 18]);
    }
}
