//! Hardware video encoder from the GPU driver, driven through Media Foundation.

use crate::codec::Codec;
use crate::util::SEC;
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::core::{Interface, Result, GUID, PWSTR};
use windows::Win32::Foundation::{E_FAIL, HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::IDXGIAdapter1;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::VARIANT;

pub const KEY_INTERVAL: i64 = SEC;

/// D3D11 device shared by the capture, the colour conversion and the encoder.
#[derive(Clone)]
pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    manager: IMFDXGIDeviceManager,
    pub luid: LUID,
}

impl Gpu {
    pub fn new(adapter: &IDXGIAdapter1) -> Result<Self> {
        let (mut device, mut context, mut manager, mut token) = (None, None, None, 0);
        // SAFETY: all places for results live through the calls, and `manager` gets the device only after it was made.
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
            // The encoder works on its own threads with the same device.
            let _ = context.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(&device, token)?;
            Ok(Self { device, context, manager, luid: adapter.GetDesc1()?.AdapterLuid })
        }
    }
}

pub enum Step {
    NeedInput,
    Frame { pts: i64, key: bool, data: Vec<u8> },
    Other,
}

pub struct Encoder {
    mft: IMFTransform,
    events: IMFMediaEventGenerator,
    api: ICodecAPI,
    textures: IMFVideoSampleAllocatorEx,
    pub name: String,
    fps: u32,
}
// SAFETY: asynchronous transforms are free-threaded: input and output run on different threads here.
unsafe impl Send for Encoder {}
// SAFETY: as above.
unsafe impl Sync for Encoder {}

fn pair(high: u32, low: u32) -> u64 {
    (high as u64) << 32 | low as u64
}

/// What the encoder makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
}

fn video_type(subtype: &GUID, Shape { width, height, fps, .. }: Shape) -> Result<IMFMediaType> {
    // SAFETY: Media Foundation is running (`run` in main.rs). Only calls on the object made here.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

impl Encoder {
    pub fn open(gpu: &Gpu, shape: Shape) -> Result<Self> {
        let subtype = match shape.codec {
            Codec::Av1 => MFVideoFormat_AV1,
            Codec::Hevc => MFVideoFormat_HEVC,
            Codec::H264 => MFVideoFormat_H264,
        };
        let mut error = MF_E_TOPO_CODEC_NOT_FOUND.into();
        for candidate in hardware_encoders(gpu.luid, subtype)? {
            match Self::configure(gpu, &candidate, subtype, shape) {
                Ok(encoder) => return Ok(encoder),
                Err(e) => {
                    // SAFETY: a call on a live COM object, without pointers.
                    let _ = unsafe { candidate.ShutdownObject() };
                    error = e;
                }
            }
        }
        Err(error)
    }

    fn configure(gpu: &Gpu, activate: &IMFActivate, subtype: GUID, shape: Shape) -> Result<Self> {
        let Shape { codec, bitrate, fps, .. } = shape;
        // SAFETY: `text` is a valid text from `GetAllocatedString` and is freed once, after it was copied.
        // `gpu.manager` outlives the transform, which holds its own reference to it.
        unsafe {
            let (mut text, mut len) = (PWSTR::null(), 0);
            activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut text, &mut len)?;
            let name = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as _));

            let mft: IMFTransform = activate.ActivateObject()?;
            mft.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gpu.manager.as_raw() as usize)?;

            let output = video_type(&subtype, shape)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            let profile = match codec {
                Codec::Av1 => eAVEncAV1VProfile_Main_420_8.0,
                Codec::Hevc => eAVEncH265VProfile_Main_420_8.0,
                Codec::H264 => eAVEncH264VProfile_High.0,
            };
            output.SetUINT32(&MF_MT_VIDEO_PROFILE, profile as u32)?;
            mft.SetOutputType(0, &output, 0)?;
            let input = video_type(&MFVideoFormat_NV12, shape)?;
            mft.SetInputType(0, &input, 0)?;

            let api: ICodecAPI = mft.cast()?;
            // Drivers support different subsets. What is missing only changes quality, the output is checked anyway.
            for (key, value) in [
                (CODECAPI_AVEncCommonRateControlMode, VARIANT::from(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32)),
                (CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(bitrate)),
                (CODECAPI_AVEncCommonMaxBitRate, VARIANT::from(bitrate / 2 * 3)),
                // Every frame in gives one frame out, so a clip ends exactly at the key press.
                (CODECAPI_AVLowLatencyMode, VARIANT::from(true)),
                (CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32)),
                // Key frames are forced by time, this is only a fallback.
                (CODECAPI_AVEncMPVGOPSize, VARIANT::from(fps * 2)),
            ] {
                let _ = api.SetValue(&key, &value);
            }

            let mut raw = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut raw)?;
            let textures = IMFVideoSampleAllocatorEx::from_raw(raw);
            textures.SetDirectXManager(&gpu.manager)?;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes = attributes.unwrap();
            attributes.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0) as u32)?;
            textures.InitializeSampleAllocatorEx(2, 8, &attributes, &input)?;

            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self { events: mft.cast()?, mft, api, textures, name, fps })
        }
    }

    /// Empty NV12 picture in GPU memory. It returns to the pool by itself when the encoder is done with it; `None` = it
    /// still holds all of them.
    pub fn free_picture(&self) -> Result<Option<(IMFSample, ID3D11Texture2D, u32)>> {
        match self.picture() {
            Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => Ok(None),
            other => other.map(Some),
        }
    }

    fn picture(&self) -> Result<(IMFSample, ID3D11Texture2D, u32)> {
        // SAFETY: `GetResource` succeeded, so `raw` is a texture with a reference that belongs to us, and `from_raw`
        // takes it over.
        unsafe {
            let sample = self.textures.AllocateSample()?;
            let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut raw = std::ptr::null_mut();
            buffer.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            let slice = buffer.GetSubresourceIndex()?;
            Ok((sample, ID3D11Texture2D::from_raw(raw), slice))
        }
    }

    /// Only after a `NeedInput` step.
    pub fn submit(&self, sample: &IMFSample, pts: i64, key: bool) -> Result<()> {
        // SAFETY: calls on live COM objects; the value lives through the call.
        unsafe {
            sample.SetSampleTime(pts)?;
            sample.SetSampleDuration(SEC / self.fps as i64)?;
            if key {
                self.api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32))?;
            }
            self.mft.ProcessInput(0, sample, 0)
        }
    }

    /// Waits for the encoder. Fails after `close`.
    #[allow(non_upper_case_globals)]
    pub fn step(&self) -> Result<Step> {
        // SAFETY: calls on live COM objects, without pointers.
        unsafe {
            let event = self.events.GetEvent(MF_EVENT_FLAG_NONE)?;
            event.GetStatus()?.ok()?;
            match MF_EVENT_TYPE(event.GetType()? as i32) {
                METransformNeedInput => Ok(Step::NeedInput),
                METransformHaveOutput => self.output(),
                _ => Ok(Step::Other),
            }
        }
    }

    fn output(&self) -> Result<Step> {
        // SAFETY: `ProcessOutput` leaves a sample and events in `out`, or nothing. Each is taken exactly once and `out`
        // is not used after it.
        unsafe {
            let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
            let result = self.mft.ProcessOutput(0, &mut out, &mut 0);
            let sample = ManuallyDrop::take(&mut out[0].pSample);
            drop(ManuallyDrop::take(&mut out[0].pEvents));
            if let Err(e) = result {
                if e.code() != MF_E_TRANSFORM_STREAM_CHANGE {
                    return Err(e);
                }
                self.mft.SetOutputType(0, &self.mft.GetOutputAvailableType(0, 0)?, 0)?;
                return Ok(Step::Other);
            }
            let sample = sample.ok_or(E_FAIL)?;
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut len))?;
            let bytes = std::slice::from_raw_parts(data, len as usize).to_vec();
            buffer.Unlock()?;
            let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            Ok(Step::Frame { pts: sample.GetSampleTime()?, key, data: bytes })
        }
    }

    pub fn close(&self) {
        if let Ok(shutdown) = self.mft.cast::<IMFShutdown>() {
            // SAFETY: a call on a live COM object. Nothing is given to the encoder after this.
            let _ = unsafe { shutdown.Shutdown() };
        }
    }

    /// Encodes one real frame. Drivers list encoders that the card does not have, so asking is not enough.
    pub fn probe(gpu: &Gpu, shape: Shape) -> Result<String> {
        let encoder = Self::open(gpu, shape)?;
        let result = std::thread::scope(|scope| {
            let worker = scope.spawn(|| loop {
                match encoder.step()? {
                    Step::NeedInput => encoder.submit(&encoder.picture()?.0, 0, true)?,
                    Step::Frame { .. } => return Ok(()),
                    Step::Other => {}
                }
            });
            let started = Instant::now();
            while !worker.is_finished() && started.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(5));
            }
            encoder.close();
            worker.join().unwrap()
        });
        result.map(|_| encoder.name.clone())
    }
}

/// Windows can show a video in this codec. The window of Clipshare and the player of Windows need it: without the HEVC
/// extension from the Store (Windows 10) such a clip has sound and a black picture.
pub fn playable(codec: Codec) -> bool {
    let subtype = match codec {
        Codec::Av1 => MFVideoFormat_AV1,
        Codec::Hevc => MFVideoFormat_HEVC,
        Codec::H264 => return true,
    };
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype };
    let (mut list, mut count) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
    let flags = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER;
    // SAFETY: `MFTEnumEx` succeeded, so `list` has `count` objects. Each is read (and released) once, then the list
    // itself is freed once.
    unsafe {
        if MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, flags, Some(&input), None, &mut list, &mut count).is_err() || list.is_null() {
            return false;
        }
        (0..count as usize).for_each(|i| drop(list.add(i).read()));
        CoTaskMemFree(Some(list as _));
    }
    count > 0
}

fn hardware_encoders(luid: LUID, subtype: GUID) -> Result<Vec<IMFActivate>> {
    // SAFETY: `raw` covers exactly the bytes of `luid`, which lives through the call. `MFTEnum2` gives a list of
    // `count` objects; each is read once, then the list is freed once.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.unwrap();
        let raw = std::slice::from_raw_parts(&luid as *const LUID as *const u8, size_of::<LUID>());
        attributes.SetBlob(&MFT_ENUM_ADAPTER_LUID, raw)?;
        let kind = |sub| MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: sub };
        let (mut list, mut count) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
        MFTEnum2(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&kind(MFVideoFormat_NV12)),
            Some(&kind(subtype)),
            &attributes,
            &mut list,
            &mut count,
        )?;
        let found = (0..count as usize).filter_map(|i| list.add(i).read()).collect();
        CoTaskMemFree(Some(list as _));
        Ok(found)
    }
}
