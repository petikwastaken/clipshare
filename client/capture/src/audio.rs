//! What you hear + microphone, mixed into one AAC track on the same clock as video.

use crate::buffer::{Buffer, AUDIO_FRAME, AUDIO_RATE};
use crate::mp4::AAC_BITRATE;
use crate::util::{now, Event, SEC};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, PROPERTYKEY, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, WaitForMultipleObjects, THREAD_PRIORITY_HIGHEST};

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

/// Sum of all sources. Positions are sample numbers on the QPC clock, missing parts are silence.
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

impl Mixer {
    fn add(&mut self, cursor: &mut Cursor, at: i64, packet: &[Frame]) {
        let mut next = cursor.next.unwrap_or(at);
        let shift = at - next;
        let mut len = packet.len();
        if shift.abs() > GAP {
            next = at;
            cursor.drift = 0.0;
        } else {
            cursor.drift += (shift as f64 - cursor.drift) / 20.0;
            // One sample longer or shorter packet is not audible and keeps the sound with the picture for hours.
            if cursor.drift > DRIFT {
                len += 1;
            } else if cursor.drift < -DRIFT {
                len -= 1;
            }
        }
        for i in 0..len {
            let Ok(at) = usize::try_from(next + i as i64 - self.start) else { continue };
            if at >= self.frames.len() {
                self.frames.resize(at + 1, [0.0; 2]);
            }
            let source = packet[if len == packet.len() { i } else { i * packet.len() / len }];
            self.frames[at][0] += source[0];
            self.frames[at][1] += source[1];
        }
        cursor.next = Some(next + len as i64);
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

struct Source {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    cursor: Cursor,
}

impl Source {
    fn open(devices: &IMMDeviceEnumerator, microphone: bool) -> Result<Self> {
        unsafe {
            let device = devices.GetDefaultAudioEndpoint(if microphone { eCapture } else { eRender }, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: 3, // float
                nChannels: 2,
                nSamplesPerSec: AUDIO_RATE as u32,
                nAvgBytesPerSec: AUDIO_RATE as u32 * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            if !microphone {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
            }
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, SEC, 0, &format, None)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture, cursor: Cursor::default() })
        }
    }

    fn drain(&mut self, mixer: &mut Mixer) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags, mut time) = (std::ptr::null_mut(), 0, 0, 0);
                self.capture.GetBuffer(&mut data, &mut count, &mut flags, None, Some(&mut time))?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                if !silent && count > 0 {
                    let at = if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0 {
                        to_samples(time as i64)
                    } else {
                        self.cursor.next.unwrap_or_else(|| to_samples(now()) - count as i64)
                    };
                    mixer.add(&mut self.cursor, at, std::slice::from_raw_parts(data as *const Frame, count as usize));
                }
                self.capture.ReleaseBuffer(count)?;
            }
        }
        Ok(())
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

/// Windows' own AAC encoder.
struct Aac {
    mft: IMFTransform,
    input: i64,
    /// Position of the next packet. This encoder adds no delay: packet n decodes to block n (measured with a click).
    output: i64,
}

impl Aac {
    fn new(start: i64) -> Result<Self> {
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
            Ok(Self { mft, input: start, output: start })
        }
    }

    fn encode(&mut self, pcm: &[i16], mut packet: impl FnMut(i64, &[u8])) -> Result<()> {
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
                packet(self.output, std::slice::from_raw_parts(data, len as usize));
                buffer.Unlock()?;
                self.output += AUDIO_FRAME;
            }
        }
    }
}

/// Tells when the user switches to other headphones or microphone.
#[windows_core::implement(IMMNotificationClient)]
struct DeviceWatch(Arc<Event>);

#[allow(non_snake_case)]
impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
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
            self.0.set();
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Runs until `stop`. A missing device means silence, never an error.
pub fn record(buffer: &Buffer, microphone: bool, stop: &Event) -> Result<()> {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let changed = Arc::new(Event::new(false)?);
    let watch: IMMNotificationClient = DeviceWatch(changed.clone()).into();
    unsafe { devices.RegisterEndpointNotificationCallback(&watch)? };

    let open = || {
        let kinds: &[bool] = if microphone { &[false, true] } else { &[false] };
        let mut sources = Vec::new();
        for &mic in kinds {
            match Source::open(&devices, mic) {
                Ok(source) => sources.push(source),
                Err(e) => println!("{} není dostupný, v klipu chybí: {}", if mic { "Mikrofon" } else { "Zvuk počítače" }, e.message()),
            }
        }
        sources
    };
    let mut sources = open();
    let start = to_samples(now()) - LAG;
    let mut mixer = Mixer { start, frames: VecDeque::new() };
    let mut aac = Aac::new(start)?;
    let mut reported = false;
    loop {
        let woke = unsafe { WaitForMultipleObjects(&[stop.0, changed.0], false, TICK_MS) };
        if woke == WAIT_OBJECT_0 {
            break;
        }
        if woke.0 == WAIT_OBJECT_0.0 + 1 {
            // Output and input often change together and the new device needs a moment.
            if stop.wait(300) {
                break;
            }
            sources = open();
        }
        // A device that disappeared stays quiet until Windows picks another default one.
        sources.retain_mut(|s| s.drain(&mut mixer).is_ok());
        let ready = to_samples(now()) - LAG;
        if ready - mixer.start > 2 * AUDIO_RATE {
            // The computer slept. The buffer holds the time before it, start again.
            buffer.reset();
            mixer = Mixer { start: ready, frames: VecDeque::new() };
            aac = Aac::new(ready)?;
        }
        while ready - mixer.start >= AUDIO_FRAME {
            let mut written = Ok(());
            aac.encode(&mixer.take(), |at, data| {
                if written.is_ok() {
                    written = buffer.push_audio(to_time(at), data);
                }
            })?;
            if let (Err(e), false) = (written, reported) {
                println!("Zvuk se nepodařilo zapsat do bufferu: {e}");
                reported = true;
            }
        }
    }
    let _ = unsafe { devices.UnregisterEndpointNotificationCallback(&watch) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixer() -> Mixer {
        Mixer { start: 1000, frames: VecDeque::new() }
    }

    #[test]
    fn sources_add_up_at_their_own_time() {
        let mut m = mixer();
        m.add(&mut Cursor::default(), 1000, &[[0.1; 2]; 10]);
        m.add(&mut Cursor::default(), 1005, &[[0.2; 2]; 10]);
        assert!((m.frames[4][0] - 0.1).abs() < 1e-6);
        assert!((m.frames[7][0] - 0.3).abs() < 1e-6);
        assert!((m.frames[12][0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn small_jitter_is_continuous_and_a_gap_is_silence() {
        let (mut m, mut c) = (mixer(), Cursor::default());
        m.add(&mut c, 1000, &[[0.5; 2]; 480]);
        m.add(&mut c, 1483, &[[0.5; 2]; 480]); // 3 samples late: still joined
        assert!(m.frames.iter().all(|f| f[0] == 0.5));
        assert_eq!(m.frames.len(), 960);
        m.add(&mut c, 1000 + 48_000, &[[0.5; 2]; 480]);
        assert_eq!(m.frames[24_000], [0.0; 2]);
        assert_eq!(m.frames.len(), 48_480);
    }

    #[test]
    fn clock_drift_does_not_grow() {
        // Sound card is 0.01 % slow: after ten minutes it would be 60 ms off.
        let (mut m, mut c) = (mixer(), Cursor::default());
        for i in 0..60_000i64 {
            let at = 1000 + (i as f64 * 480.0 * 1.0001) as i64;
            m.add(&mut c, at, &[[0.1; 2]; 480]);
            assert!((c.next.unwrap() - 480 - at).abs() < 200, "packet {i}");
            while m.frames.len() > 2048 {
                m.take();
            }
        }
    }

    #[test]
    fn late_audio_is_dropped_and_silence_filled() {
        let mut m = mixer();
        m.add(&mut Cursor::default(), 900, &[[0.5; 2]; 200]);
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
}
