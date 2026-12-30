//! Sound after a saved clip (docs/recorder.md, part 4): a few built in, or the user's own file of at most 5 s.
//! Everything is a WAV in memory for `PlaySoundW`, made once at start. A failed save plays nothing.

use std::sync::Mutex;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
use windows::Win32::Media::MediaFoundation::*;

/// Built-in sounds. The logo's three dots are three notes. Clipshare itself: three low drops, round and soft, so it does
/// not cut through a game. The party clip is its remix. The others play the dots higher (G, C, E) with different things:
/// a key cap, the quiet one, the tape running back into them, glass, a medal; and a Garmin watch. `mix-<number>` is one
/// of thousands that `shuffled` puts together.
#[cfg(test)]
const BUILT_IN: [&str; 8] = ["clipshare", "cvak", "ticho", "zpet", "sklo", "medaile", "garmin", "party"];

/// A recorded one: mono, 16 bit, 48 kHz.
const GARMIN: &[u8] = include_bytes!("../sounds/garmin.pcm");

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
    let samples = synth(id)?;
    Some(wav(&finish(&loud(samples), volume), RATE, 1))
}

/// Adds `length` seconds of `voice(time)` at `start`, with a soft start and end so nothing clicks.
fn lay(out: &mut Vec<f32>, start: f32, length: f32, mut voice: impl FnMut(f32) -> f32) {
    let (first, count) = ((start * RATE as f32) as usize, (length * RATE as f32) as usize);
    if out.len() < first + count {
        out.resize(first + count, 0.0);
    }
    for i in 0..count {
        let t = i as f32 / RATE as f32;
        out[first + i] += voice(t) * (t * 700.0).min(1.0) * ((length - t) * 60.0).min(1.0);
    }
}

fn sine(hz: f32, t: f32) -> f32 {
    (hz * t * std::f32::consts::TAU).sin()
}

/// Overtones `(times the base, strength, how fast it fades)`.
fn struck(base: f32, t: f32, partials: &[(f32, f32, f32)]) -> f32 {
    partials.iter().map(|(times, strength, fade)| sine(base * times, t) * strength * (-t * fade).exp()).sum()
}

/// The three dots of the logo.
const DOTS: [f32; 3] = [783.99, 1046.50, 1318.51];

/// A soft mallet on wood: a round tone, a little knock and one high overtone that is gone at once.
fn mallet(hz: f32, t: f32, fade: f32) -> f32 {
    struck(hz, t, &[(1.0, 1.0, fade), (2.0, 0.22, fade * 1.6), (3.93, 0.34, 42.0), (9.2, 0.1, 95.0)])
}

/// The dots of Clipshare itself: D, A and E are open, neither happy nor sad, and an octave lower than usual jingles.
const DROPS: [f32; 3] = [293.66, 440.0, 659.26];

/// A drop of water: the tone slides up into its note while it starts, then only a round sine is left.
fn water(hz: f32, t: f32, fade: f32) -> f32 {
    const BEND: f32 = 0.34;
    const QUICK: f32 = 46.0;
    let turns = hz * (t + BEND / QUICK * ((-t * QUICK).exp() - 1.0));
    let soft = (t * 130.0).min(1.0);
    soft * (sine(1.0, turns) * (-t * fade).exp() + sine(2.0, turns) * 0.14 * (-t * fade * 2.5).exp() + sine(3.0, turns) * 0.03 * (-t * 40.0).exp())
}

/// A warm chord voice: three saws a hair apart, without sharp overtones.
fn warm(hz: f32, t: f32) -> f32 {
    [0.996, 1.0, 1.005].iter().map(|off| (1..=6).map(|n| sine(hz * off * n as f32, t) / (n * n) as f32).sum::<f32>()).sum::<f32>() * 0.4
}

/// SplitMix64: numbers next to each other give sounds that have nothing in common.
fn chance(number: u32) -> impl FnMut(usize) -> usize {
    let mut state = number as u64 + 1;
    move |of| {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % of as u64) as usize
    }
}

/// A sound put together by chance, always the same one for the same number: an instrument, a chord that cannot sound
/// wrong, the order of its notes and the rhythm.
fn shuffled(number: u32) -> Vec<f32> {
    let mut pick = chance(number);
    // In semitones. Open chords and parts of the pentatonic scale, without a half tone between any two notes.
    const CHORDS: [[i32; 5]; 6] = [[0, 7, 12, 14, 19], [0, 4, 7, 12, 16], [0, 3, 7, 10, 15], [0, 5, 7, 12, 17], [0, 2, 7, 9, 14], [0, 7, 9, 12, 16]];
    // The instrument is the first pick: the window counts it too, to offer only seeds with the one the user wants.
    let (voice, chord) = (pick(5), CHORDS[pick(CHORDS.len())]);
    let base = 220.0 * 2f32.powf(pick(10) as f32 / 12.0) * if voice == 0 { 1.0 } else { [1.0, 2.0][pick(2)] };
    let (count, step) = (2 + pick(4), [0.06, 0.075, 0.09, 0.11][pick(4)]);
    let (order, swing, twice, deep) = (pick(4), [0.0, 0.0, 0.3][pick(3)], pick(4) == 0, pick(2) == 0);
    let first = pick(5);
    let note = |i: usize| match order {
        0 => i,
        1 => count - 1 - i,
        // Away and back over the first one.
        2 => [0, 3, 1, 4, 2][i],
        _ => (first + i * 2) % 5,
    };
    let play = |hz: f32, t: f32, fade: f32| match voice {
        0 => water(hz, t, fade),
        1 => mallet(hz, t, fade),
        2 => struck(hz, t, &[(1.0, 1.0, fade), (2.76, 0.3, fade * 1.6), (5.4, 0.12, fade * 2.6)]),
        3 => warm(hz, t) * 0.7 * (t * 200.0).min(1.0) * (-t * fade * 1.4).exp(),
        _ => (sine(hz, t) + sine(hz * 2.0, t) * 0.4 * (1.0 + sine(6.5, t) * 0.3) + sine(hz * 3.0, t) * 0.12) * (-t * fade).exp(),
    };
    let mut out = Vec::new();
    let mut start = 0.0;
    for i in 0..count {
        let last = i == count - 1;
        let hz = base * 2f32.powf(chord[note(i)] as f32 / 12.0);
        let (fade, strength) = if last { (6.5, 1.0) } else { (15.0, 0.7) };
        lay(&mut out, start, if last { 0.55 } else { 0.3 }, |t| play(hz, t, fade) * strength);
        if twice && !last {
            lay(&mut out, start + step / 2.0, 0.2, |t| play(hz, t, 22.0) * 0.35);
        }
        if last && deep {
            lay(&mut out, start, 0.5, |t| sine(base / 2.0, t) * 0.5 * (t * 70.0).min(1.0) * (-t * 8.0).exp());
        }
        start += step * if i % 2 == 0 { 1.0 + swing } else { 1.0 - swing };
    }
    out
}

fn synth(id: &str) -> Option<Vec<f32>> {
    if let Some(number) = id.strip_prefix("mix-") {
        return number.parse().ok().map(shuffled);
    }
    let mut out = Vec::new();
    // The same noise every time.
    let mut seed = 0x2F6E_2B1Du32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    match id {
        // Two quick drops and the third one that stays, with air around it: "saved".
        "clipshare" => {
            for (i, (start, strength, fade)) in [(0.0, 0.7, 15.0), (0.09, 0.8, 12.0), (0.19, 0.85, 6.5)].into_iter().enumerate() {
                lay(&mut out, start, 0.74 - start, |t| water(DROPS[i], t, fade) * strength);
            }
            // The body under the last one: the first note an octave lower, and a hair of detuning that makes it float.
            lay(&mut out, 0.19, 0.55, |t| sine(DROPS[0] / 2.0, t) * 0.55 * (t * 60.0).min(1.0) * (-t * 7.0).exp());
            lay(&mut out, 0.19, 0.55, |t| (sine(DROPS[0] * 1.004, t) + sine(DROPS[1] * 0.997, t)) * 0.16 * (t * 25.0).min(1.0) * (-t * 6.0).exp());
        }
        // A key of a good keyboard goes down and comes back with the bright dot.
        "cvak" => {
            lay(&mut out, 0.0, 0.1, |t| struck(196.0, t, &[(1.0, 1.0, 48.0), (2.7, 0.6, 70.0), (8.3, 0.3, 160.0)]) + noise() * 0.7 * (-t * 240.0).exp());
            lay(&mut out, 0.085, 0.07, |t| (struck(420.0, t, &[(1.0, 0.7, 80.0), (3.1, 0.5, 120.0)]) + noise() * 0.5 * (-t * 300.0).exp()) * 0.6);
            lay(&mut out, 0.085, 0.26, |t| mallet(DOTS[2], t, 17.0) * 0.5);
        }
        // Barely there: two round notes without any attack.
        "ticho" => {
            for (start, hz, strength) in [(0.0, DOTS[0] / 2.0, 0.8), (0.11, DOTS[1] / 2.0, 1.0)] {
                lay(&mut out, start, 0.4, |t| (sine(hz, t) + sine(hz * 2.0, t) * 0.12) * strength * (t * 45.0).min(1.0) * (-t * 10.0).exp());
            }
        }
        // The last seconds run back (the mallet played backwards, faster and faster) and stop on the dot.
        "zpet" => {
            let mut turns = 0.0f32;
            lay(&mut out, 0.0, 0.3, |t| {
                let k = t / 0.3;
                turns += (DOTS[0] / 2.0 + (DOTS[2] - DOTS[0] / 2.0) * k * k) / RATE as f32;
                let flutter = 0.6 + 0.4 * (sine(1.0, 5.0 * k + 6.0 * k * k) * 3.0).tanh();
                (sine(1.0, turns) + sine(2.0, turns) * 0.3 + noise() * 0.07) * k * k * flutter * 0.8
            });
            lay(&mut out, 0.3, 0.42, |t| mallet(DOTS[2], t, 8.0) + sine(DOTS[0] / 2.0, t) * 0.45 * (-t * 11.0).exp());
        }
        // Glasses touching: all three dots at almost one moment.
        "sklo" => {
            let glass = [(1.0, 1.0, 7.0), (2.76, 0.5, 11.0), (5.4, 0.28, 19.0), (8.9, 0.14, 34.0)];
            for (start, hz, strength) in [(0.0, DOTS[1], 0.8), (0.028, DOTS[2], 1.0), (0.06, DOTS[0] * 2.0, 0.6)] {
                lay(&mut out, start, 0.7 - start, |t| struck(hz, t, &glass) * strength);
            }
        }
        "garmin" => out = GARMIN.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect(),
        // A medal flicked with a nail and caught: a short "tink", then the fifth above it rings on, trembling as a thin
        // disc does.
        "medaile" => {
            let disc = [(1.0, 1.0, 6.5), (1.004, 0.5, 6.0), (2.32, 0.34, 11.0), (4.25, 0.16, 22.0), (6.63, 0.07, 40.0)];
            let body = DOTS[0];
            lay(&mut out, 0.0, 0.16, |t| struck(body, t, &disc) * 0.65 * (-t * 14.0).exp() + noise() * 0.25 * (-t * 420.0).exp());
            lay(&mut out, 0.095, 0.62, |t| struck(body * 1.5, t, &disc) * (1.0 - 0.16 * (1.0 + sine(21.0, t)) * (t * 8.0).min(1.0)));
            lay(&mut out, 0.095, 0.4, |t| sine(body / 2.0, t) * 0.4 * (t * 90.0).min(1.0) * (-t * 10.0).exp());
        }
        // The same three drops, remixed: a beat under them, others answer, and together they hold the chord.
        "party" => {
            const STEP: f32 = 0.1;
            for (beat, strength) in [(0.0, 1.0), (3.0, 1.0)] {
                lay(&mut out, beat * STEP, 0.22, |t| {
                    let turns = 52.0 * t + 70.0 / 30.0 * (1.0 - (-t * 30.0).exp());
                    (sine(1.0, turns) * 1.5).tanh() * strength * 0.95 * (-t * 11.0).exp()
                });
            }
            // The call...
            for (i, hz) in DROPS.into_iter().enumerate() {
                lay(&mut out, i as f32 * STEP, 0.4, |t| water(hz, t, 13.0) * 0.6);
            }
            // ...the others, each a step later and in another voice...
            for (i, (hz, strength)) in [(DROPS[1] * 1.5, 0.34), (DROPS[0] * 2.0, 0.42), (DROPS[1] * 2.0, 0.3)].into_iter().enumerate() {
                lay(&mut out, (i as f32 + 1.5) * STEP, 0.36, |t| water(hz, t, 15.0) * strength);
            }
            // ...and all of them at once, breathing in after the second beat.
            for hz in [DROPS[0] / 2.0, DROPS[1] / 2.0, DROPS[0], DROPS[2] / 2.0 * 1.12246, DROPS[1]] {
                lay(&mut out, 3.0 * STEP, 0.63, |t| warm(hz, t) * 0.3 * (t * 9.0).min(1.0) * (1.0 - (t / 0.63).powi(2)));
            }
            lay(&mut out, 4.0 * STEP, 0.5, |t| water(DROPS[2], t, 6.0) * 0.5);
        }
        _ => return None,
    }
    Some(out)
}

/// How loud the loudest 50 ms of a built-in sound should be (RMS) and how hard it may be pressed for that.
const LOUD: f32 = 0.42;
const MAX_PRESS: f32 = 5.0;

/// A short click has high peaks and little sound behind them, so in a game it got lost. This rounds the peaks off until
/// all built-in sounds are about as loud as each other, before the volume is applied: the slider only makes them quieter.
fn loud(samples: Vec<f32>) -> Vec<f32> {
    let peak = samples.iter().fold(0f32, |p, s| p.max(s.abs())).max(1e-6);
    let mut press = 1.0;
    loop {
        let round = |s: &f32| (s / peak * press).tanh() / press.tanh();
        let out: Vec<f32> = samples.iter().map(round).collect();
        if loudest(&out) >= LOUD || press >= MAX_PRESS {
            return if press > 1.0 { out } else { samples };
        }
        press *= 1.15;
    }
}

/// RMS of the loudest 50 ms.
fn loudest(samples: &[f32]) -> f32 {
    samples.chunks(RATE as usize / 20).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / (RATE as f32 / 20.0)).sqrt()).fold(0.0, f32::max)
}

/// Loudest volume in percent: the peaks are right under the limit of the sound card. Anything louder would only cut
/// them off (the old "200 %" did, it sounded broken and hardly louder).
pub const MAX_VOLUME: u32 = 100;
const PEAK: f32 = 0.97;
/// A very quiet own sound is brought up at most this much, its noise would come up too.
const MAX_GAIN: f32 = 8.0;

fn finish(samples: &[f32], volume: u32) -> Vec<i16> {
    let peak = samples.iter().fold(0f32, |p, s| p.max(s.abs())).max(1e-6);
    let gain = (PEAK / peak).min(MAX_GAIN) * volume.min(MAX_VOLUME) as f32 / 100.0;
    samples.iter().map(|s| (s * gain * 32767.0) as i16).collect()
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
/// Needs `MFStartup`. Nothing is cut: a longer file is refused (the window cuts it first with `cut`).
pub fn load(path: &str, volume: u32) -> Result<Vec<u8>, Problem> {
    // The length on the file, when it has one: a 3 min song is refused before decoding it.
    let ms = length(path).ok();
    if ms.is_some_and(|ms| ms > MAX_MS + SLACK_MS) {
        return Err(Problem::TooLong(ms));
    }
    let (samples, rate, channels, more) = decode(path, 0, MAX_MS + SLACK_MS)?;
    if more {
        return Err(Problem::TooLong(ms.filter(|&ms| ms > MAX_MS + SLACK_MS)));
    }
    let samples: Vec<f32> = samples.iter().map(|s| *s as f32 / 32768.0).collect();
    Ok(wav(&finish(&samples, volume), rate, channels))
}

/// `len_ms` (at most 5 s) of the sound of any file Media Foundation reads, also a video, from `from_ms`. As it is: the
/// volume is set when it is loaded as the own sound.
pub fn cut(path: &str, from_ms: u64, len_ms: u64) -> Result<Vec<u8>, Problem> {
    let (samples, rate, channels, _) = decode(path, from_ms, len_ms.min(MAX_MS))?;
    Ok(wav(&samples, rate, channels))
}

/// How long the sound of the file is, in ms.
pub fn length(path: &str) -> Result<u64, Problem> {
    let bad = |e: windows::core::Error| Problem::Unreadable(e.message());
    // SAFETY: Media Foundation is started by the caller (`start_media`). The path lives through the call.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None).map_err(bad)?;
        let v = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).map_err(bad)?;
        u64::try_from(&v).map(|hns| hns / 10_000).map_err(bad)
    }
}

/// 16-bit samples from `from_ms`, at most `most_ms` of them, with the rate and channels. `true` = the sound goes on.
fn decode(path: &str, from_ms: u64, most_ms: u64) -> Result<(Vec<i16>, u32, u16, bool), Problem> {
    let bad = |e: windows::core::Error| Problem::Unreadable(e.message());
    // SAFETY: Media Foundation is started by the caller (`run` or `start_media`). A locked buffer gives `len` readable
    // bytes, which are copied before `Unlock`.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None).map_err(bad)?;
        let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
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
        let limit = (most_ms * rate as u64 / 1000 * channels as u64) as usize;
        let from = from_ms as i64 * 10_000;
        if from > 0 {
            use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
            let at = PROPVARIANT {
                Anonymous: PROPVARIANT_0 {
                    Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 { vt: windows::Win32::System::Variant::VT_I8, Anonymous: PROPVARIANT_0_0_0 { hVal: from }, ..Default::default() }),
                },
            };
            reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &at).map_err(bad)?;
        }
        let mut samples: Vec<i16> = Vec::new();
        let mut more = false;
        loop {
            let (mut flags, mut sample) = (0u32, None);
            reader.ReadSample(audio, 0, None, Some(&mut flags), None, Some(&mut sample)).map_err(bad)?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer().map_err(bad)?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut data, None, Some(&mut len)).map_err(bad)?;
                let bytes = std::slice::from_raw_parts(data, len as usize);
                // A seek lands a little before the place: what comes before it is left out.
                let early = (from - sample.GetSampleTime().unwrap_or(from)).max(0) as u64;
                let skip = ((early * rate as u64 / 10_000_000) as usize * channels as usize * 2).min(bytes.len());
                samples.extend(bytes[skip..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
                let _ = buffer.Unlock();
            }
            if samples.len() > limit {
                samples.truncate(limit - limit % channels as usize);
                more = true;
                break;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        if samples.is_empty() {
            return Err(Problem::Unreadable("no audio".into()));
        }
        Ok((samples, rate, channels as u16, more))
    }
}

/// Length of a WAV made by this module, in ms.
pub fn length_ms(wav: &[u8]) -> u64 {
    let per_second = u32::from_le_bytes(wav[28..32].try_into().unwrap()) as u64;
    ((wav.len() as u64 - 44) * 1000).checked_div(per_second).unwrap_or(0)
}

/// Which key saved the clip; the party clip has its own sound.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slot {
    Clip,
    Party,
}

static SOUNDS: Mutex<[Option<Vec<u8>>; 2]> = Mutex::new([None, None]);

/// The sound after a saved clip; `None` = silent. Also while recording, when the user picks another one.
pub fn set(slot: Slot, sound: Option<Vec<u8>>) {
    let mut sounds = SOUNDS.lock().unwrap();
    // Windows plays right from the memory: it has to stop before the old sound goes away.
    // SAFETY: no sound is passed, this only stops the one that plays.
    let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_ASYNC) };
    sounds[slot as usize] = sound;
}

/// Plays after a saved clip, so it is never inside it.
pub fn play(slot: Slot) {
    if let Some(sound) = SOUNDS.lock().unwrap()[slot as usize].as_ref() {
        // SAFETY: `sound` is a whole WAV that stays in `SOUNDS` while it plays: `set` stops the playing before it
        // changes it.
        let _ = unsafe { PlaySoundW(PCWSTR(sound.as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
    }
}

/// Plays a sound and waits for its end (`--play-sound`).
pub fn play_now(wav: &[u8]) -> bool {
    // SAFETY: `wav` is a whole WAV, and the call returns only after it has been played.
    unsafe { PlaySoundW(PCWSTR(wav.as_ptr() as _), None, SND_MEMORY | SND_SYNC | SND_NODEFAULT).as_bool() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_sounds_are_valid_wavs() {
        for id in BUILT_IN {
            let w = built_in(id, 100).unwrap();
            assert_eq!(w.len() as u32 - 8, u32::from_le_bytes(w[4..8].try_into().unwrap()));
            assert_eq!(&w[36..40], b"data");
            assert!((100..950).contains(&length_ms(&w)), "{id}: {} ms", length_ms(&w));
        }
        assert!(built_in("nic", 100).is_none());
    }

    #[test]
    fn volume_scales_samples() {
        let peak = |w: &[u8]| w[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap();
        for id in BUILT_IN {
            let loud = peak(&built_in(id, 100).unwrap());
            assert!((31_000..32_700).contains(&loud), "{id} is as loud as it can be without cutting: {loud}");
            assert!(peak(&built_in(id, 25).unwrap()) * 3 < loud);
        }
        assert_eq!(finish(&[0.01, -0.02], 100), finish(&[0.01, -0.02], 200));
        assert_eq!(finish(&[0.5, -0.25], 100)[0], 31_783, "a quieter own sound is brought up");
    }

    #[test]
    fn shuffled_sounds_are_all_usable() {
        let mut seen = std::collections::HashSet::new();
        for n in 0..400 {
            let w = built_in(&format!("mix-{n}"), 100).unwrap();
            assert!((350..1200).contains(&length_ms(&w)), "{n}: {} ms", length_ms(&w));
            let samples: Vec<f32> = w[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            assert!(loudest(&samples) > 0.25, "{n}: {}", loudest(&samples));
            seen.insert(w);
        }
        assert!(seen.len() > 395, "{}", seen.len());
        assert_eq!(built_in("mix-7", 100), built_in("mix-7", 100));
        assert!(built_in("mix-", 100).is_none() && built_in("mix-x", 100).is_none());
    }

    /// A seed has to sound the same for ever (friends send them to each other), and `voiceOf` in the window counts the same.
    #[test]
    fn instrument_of_a_seed() {
        let of = |n: u32| chance(n)(5);
        assert_eq!([0, 1, 2, 7, 42, 4821, 8157, 999999, 4294967295].map(of), [0, 0, 3, 2, 0, 2, 0, 2, 1]);
    }

    #[test]
    fn built_in_sounds_are_about_as_loud_as_each_other() {
        for id in BUILT_IN {
            let w = built_in(id, 100).unwrap();
            let samples: Vec<f32> = w[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            assert!(loudest(&samples) > 0.25, "{id}: {}", loudest(&samples));
        }
    }

    /// `cargo test -p clipshare-capture sounds_to_files -- --ignored` writes them to %TEMP%\\clipshare-sounds to listen to.
    #[test]
    #[ignore]
    fn sounds_to_files() {
        let dir = std::env::temp_dir().join("clipshare-sounds");
        std::fs::create_dir_all(&dir).unwrap();
        for id in BUILT_IN {
            std::fs::write(dir.join(format!("{id}.wav")), built_in(id, 100).unwrap()).unwrap();
        }
    }

    fn decode(name: &str, seconds: f32) -> Result<Vec<u8>, Problem> {
        let samples: Vec<i16> = (0..(seconds * 22_050.0) as usize).map(|i| ((i as f32 * 0.05).sin() * 9000.0) as i16).collect();
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, wav(&samples, 22_050, 1)).unwrap();
        // SAFETY: starting Media Foundation has no conditions.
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
