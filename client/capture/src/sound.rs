//! Sound after a saved clip (docs/recorder.md, part 4): a few built in, or the user's own file of at most 5 s.
//! Everything is a WAV in memory for `PlaySoundW`, made once at start. A failed save plays nothing.

use std::sync::Mutex;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
use windows::Win32::Media::MediaFoundation::*;

/// Built-in sounds: id and notes (frequency in Hz, start in seconds). `ping` is the trial recorder's beep.
pub const BUILT_IN: [(&str, &[(f32, f32)]); 5] = [
    ("ping", &[(660.0, 0.0), (990.0, 0.15)]),
    ("cink", &[(1320.0, 0.0), (1760.0, 0.07)]),
    ("bubl", &[(440.0, 0.0), (660.0, 0.06), (880.0, 0.12)]),
    ("klap", &[(220.0, 0.0), (330.0, 0.06)]),
    ("party", &[(392.0, 0.0), (523.0, 0.1), (392.0, 0.2)]),
];

/// Longest own sound in ms. A few ms more are allowed for files that are "5 s" by their length on the label.
pub const MAX_MS: u64 = 5_000;
const SLACK_MS: u64 = 50;
const RATE: u32 = 48_000;

#[derive(Debug, PartialEq)]
pub enum Problem {
    /// Longer than 5 s; the length in ms when the file says it.
    TooLong(Option<u64>),
    Unreadable(String),
}

/// Built-in sound by id, at `volume` percent.
pub fn built_in(id: &str, volume: u32) -> Option<Vec<u8>> {
    let notes = BUILT_IN.iter().find(|(name, _)| *name == id)?.1;
    Some(tones(notes, volume))
}

fn tones(notes: &[(f32, f32)], volume: u32) -> Vec<u8> {
    // Loud and a bit longer: at 6000 and 90 ms a friend could not hear it over the game.
    const NOTE: f32 = 0.15;
    let total = notes.iter().map(|n| n.1).fold(0.0, f32::max) + NOTE;
    let gain = 24000.0 * volume.min(100) as f32 / 100.0;
    let samples: Vec<i16> = (0..(total * RATE as f32) as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let sum: f32 = notes
                .iter()
                .filter(|n| t >= n.1 && t < n.1 + NOTE)
                .map(|n| {
                    let local = t - n.1;
                    let fade = (local * 200.0).min(1.0) * (1.0 - local / NOTE);
                    (local * n.0 * std::f32::consts::TAU).sin() * fade
                })
                .sum();
            (sum.clamp(-1.0, 1.0) * gain) as i16
        })
        .collect();
    wav(&samples, RATE, 1)
}

pub fn wav(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut w = Vec::with_capacity(44 + bytes as usize);
    w.extend(b"RIFF");
    w.extend((36 + bytes).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    w.extend(channels.to_le_bytes());
    w.extend(rate.to_le_bytes());
    w.extend((rate * channels as u32 * 2).to_le_bytes());
    w.extend((channels * 2).to_le_bytes());
    w.extend(b"\x10\0data");
    w.extend(bytes.to_le_bytes());
    w.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    w
}

/// The user's own sound (wav, mp3, ogg, anything Media Foundation decodes), as a WAV at `volume` percent.
/// Needs `MFStartup`. Nothing is cut: a longer file is refused.
pub fn load(path: &str, volume: u32) -> Result<Vec<u8>, Problem> {
    let bad = |e: windows::core::Error| Problem::Unreadable(e.message());
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None).map_err(bad)?;
        let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        // The length on the file, when it has one: a 3 min song is refused before decoding it.
        let ms = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|v| u64::try_from(&v).ok())
            .map(|hns| hns / 10_000);
        if ms.is_some_and(|ms| ms > MAX_MS + SLACK_MS) {
            return Err(Problem::TooLong(ms));
        }
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        reader.SetStreamSelection(audio, true).map_err(bad)?;
        let want = MFCreateMediaType().map_err(bad)?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(bad)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(bad)?;
        want.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(bad)?;
        reader.SetCurrentMediaType(audio, None, &want).map_err(bad)?;
        let got = reader.GetCurrentMediaType(audio).map_err(bad)?;
        let channels = got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).map_err(bad)?.clamp(1, 8);
        let rate = got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).map_err(bad)?.max(1);
        let limit = ((MAX_MS + SLACK_MS) * rate as u64 / 1000 * channels as u64) as usize;
        let mut samples: Vec<i16> = Vec::new();
        loop {
            let (mut flags, mut sample) = (0u32, None);
            reader.ReadSample(audio, 0, None, Some(&mut flags), None, Some(&mut sample)).map_err(bad)?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer().map_err(bad)?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut data, None, Some(&mut len)).map_err(bad)?;
                let bytes = std::slice::from_raw_parts(data, len as usize);
                samples.extend(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
                let _ = buffer.Unlock();
            }
            if samples.len() > limit {
                return Err(Problem::TooLong(ms.filter(|&ms| ms > MAX_MS + SLACK_MS)));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        if samples.is_empty() {
            return Err(Problem::Unreadable("no audio".into()));
        }
        let gain = volume.min(100) as i32;
        for s in &mut samples {
            *s = (*s as i32 * gain / 100) as i16;
        }
        Ok(wav(&samples, rate, channels as u16))
    }
}

/// Length of a WAV made by this module, in ms.
pub fn length_ms(wav: &[u8]) -> u64 {
    let per_second = u32::from_le_bytes(wav[28..32].try_into().unwrap()) as u64;
    ((wav.len() as u64 - 44) * 1000).checked_div(per_second).unwrap_or(0)
}

static SOUND: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// The sound after a saved clip; `None` = silent. Also while recording, when the user picks another one.
pub fn set(sound: Option<Vec<u8>>) {
    let mut now = SOUND.lock().unwrap();
    // Windows plays right from the memory: it has to stop before the old sound goes away.
    let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_ASYNC) };
    *now = sound;
}

/// Plays after a saved clip, so it is never inside it.
pub fn play() {
    if let Some(sound) = SOUND.lock().unwrap().as_ref() {
        let _ = unsafe { PlaySoundW(PCWSTR(sound.as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
    }
}

/// Plays a sound and waits for its end (`--play-sound`).
pub fn play_now(wav: &[u8]) -> bool {
    unsafe { PlaySoundW(PCWSTR(wav.as_ptr() as _), None, SND_MEMORY | SND_SYNC | SND_NODEFAULT).as_bool() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_sounds_are_valid_wavs() {
        for (id, _) in BUILT_IN {
            let w = built_in(id, 100).unwrap();
            assert_eq!(w.len() as u32 - 8, u32::from_le_bytes(w[4..8].try_into().unwrap()));
            assert_eq!(&w[36..40], b"data");
            assert!((100..500).contains(&length_ms(&w)), "{id}: {} ms", length_ms(&w));
        }
        assert!(built_in("nic", 100).is_none());
    }

    #[test]
    fn volume_scales_samples() {
        let loud = built_in("ping", 100).unwrap();
        let quiet = built_in("ping", 25).unwrap();
        let peak = |w: &[u8]| w[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap();
        assert!(peak(&quiet) * 3 < peak(&loud));
    }

    fn decode(name: &str, seconds: f32) -> Result<Vec<u8>, Problem> {
        let samples: Vec<i16> = (0..(seconds * 22_050.0) as usize).map(|i| ((i as f32 * 0.05).sin() * 9000.0) as i16).collect();
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, wav(&samples, 22_050, 1)).unwrap();
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap() };
        let result = load(&path.to_string_lossy(), 100);
        let _ = std::fs::remove_file(path);
        result
    }

    #[test]
    fn own_sound_up_to_five_seconds() {
        let w = decode("clipshare-sound-short.wav", 1.8).unwrap();
        assert!((1700..1900).contains(&length_ms(&w)), "{} ms", length_ms(&w));
        assert!(matches!(decode("clipshare-sound-long.wav", 12.0), Err(Problem::TooLong(_))));
        assert!(matches!(load("C:\\nic\\neexistuje.wav", 100), Err(Problem::Unreadable(_))));
    }
}
