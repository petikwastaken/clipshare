//! Minimal MP4 writer: one video and some AAC tracks, index in front (`moov` before `mdat`). The first sound is the mix, that
//! one plays everywhere; the others are marked as not playing on their own, as ffmpeg does it.

use crate::buffer::{Clip, Sample, Sound, Track, AUDIO_FRAME, AUDIO_RATE};
use crate::codec::Codec;
use crate::util::SEC;
use std::io::{self, Write};
use std::os::windows::fs::FileExt;

const VIDEO_SCALE: i64 = 90_000;
/// Samples of all tracks alternate in blocks of this length, so a player does not have to seek.
const CHUNK: i64 = SEC / 2;
/// AAC-LC, 48 kHz, stereo.
const AAC_CONFIG: [u8; 2] = [0x11, 0x90];
pub const AAC_BITRATE: u32 = 192_000;
const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

type Out = Vec<u8>;

fn boxed(out: &mut Out, tag: &[u8; 4], body: impl FnOnce(&mut Out)) {
    let at = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(tag);
    body(out);
    let size = (out.len() - at) as u32;
    out[at..at + 4].copy_from_slice(&size.to_be_bytes());
}

fn u16s(out: &mut Out, values: &[u16]) {
    values.iter().for_each(|v| out.extend_from_slice(&v.to_be_bytes()));
}
fn u32s(out: &mut Out, values: &[u32]) {
    values.iter().for_each(|v| out.extend_from_slice(&v.to_be_bytes()));
}
fn u64s(out: &mut Out, values: &[u64]) {
    values.iter().for_each(|v| out.extend_from_slice(&v.to_be_bytes()));
}

fn scale(time: i64, rate: i64) -> i64 {
    ((time as i128 * rate as i128 + SEC as i128 / 2).div_euclid(SEC as i128)) as i64
}

/// Run of samples of one track stored next to each other. Track 0 is the video, then the sounds.
struct Chunk {
    track: usize,
    from: usize,
    to: usize,
}

fn samples(clip: &Clip, track: usize) -> &[Sample] {
    if track == 0 { &clip.video } else { &clip.audio[track - 1].samples }
}

impl Chunk {
    fn samples<'a>(&self, clip: &'a Clip) -> &'a [Sample] {
        &samples(clip, self.track)[self.from..self.to]
    }
}

fn chunks(clip: &Clip) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut done = vec![0; clip.audio.len() + 1];
    let mut until = clip.start;
    while (0..done.len()).any(|t| done[t] < samples(clip, t).len()) {
        until += CHUNK;
        for (track, from) in done.iter_mut().enumerate() {
            let to = *from + samples(clip, track)[*from..].iter().take_while(|s| s.pts < until).count();
            if to > *from {
                out.push(Chunk { track, from: *from, to });
                *from = to;
            }
        }
    }
    out
}

/// What the track is, for the editor and for other programs. The volume it has in the mix goes along.
fn title(sound: &Sound) -> String {
    let name = match sound.track {
        Track::Mix => return "Clipshare".into(),
        Track::Game => "Game",
        Track::Voice => "Discord",
        Track::Other => "Other",
        Track::Microphone => "Microphone",
    };
    if sound.volume == 100 { name.into() } else { format!("{name} {} %", sound.volume) }
}

/// Returns the size of the file. `created` is in seconds since 1904 (the MP4 epoch).
pub fn write(out: &mut impl Write, clip: &Clip, created: u64) -> io::Result<u64> {
    let chunks = chunks(clip);
    let mut ftyp = Out::new();
    boxed(&mut ftyp, b"ftyp", |o| {
        o.extend_from_slice(b"isom\0\0\x02\0isomiso2mp41");
        o.extend_from_slice(entry_tag(clip.format.codec));
    });
    let media: u64 = clip.video.iter().chain(clip.audio.iter().flat_map(|s| &s.samples)).map(|s| s.size as u64).sum();
    // Offsets have a fixed width, so the index has the same size with any base.
    let base = (ftyp.len() + moov(clip, &chunks, 0, created).len() + 16) as u64;
    out.write_all(&ftyp)?;
    out.write_all(&moov(clip, &chunks, base, created))?;
    let mut head = vec![0, 0, 0, 1];
    head.extend_from_slice(b"mdat");
    u64s(&mut head, &[media + 16]);
    out.write_all(&head)?;
    let mut data = Vec::new();
    for s in chunks.iter().flat_map(|c| c.samples(clip)) {
        data.resize(s.size as usize, 0);
        let mut done = 0;
        while done < data.len() {
            match s.file.seek_read(&mut data[done..], s.offset + done as u64)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => done += n,
            }
        }
        out.write_all(&data)?;
    }
    Ok(base + media)
}

fn moov(clip: &Clip, chunks: &[Chunk], base: u64, created: u64) -> Out {
    let mut out = Out::new();
    boxed(&mut out, b"moov", |o| {
        boxed(o, b"mvhd", |o| {
            u32s(o, &[1 << 24]);
            u64s(o, &[created, created]);
            u32s(o, &[AUDIO_RATE as u32]);
            u64s(o, &[scale(clip.end - clip.start, AUDIO_RATE) as u64]);
            u32s(o, &[0x10000]);
            u16s(o, &[0x100, 0]);
            u32s(o, &[0, 0]);
            u32s(o, &MATRIX);
            u32s(o, &[0; 6]);
            u32s(o, &[clip.audio.len() as u32 + 2]);
        });
        (0..=clip.audio.len()).for_each(|n| track(o, clip, chunks, base, created, n));
    });
    out
}

fn track(o: &mut Out, clip: &Clip, chunks: &[Chunk], base: u64, created: u64, number: usize) {
    let f = &clip.format;
    let video = number == 0;
    let list = samples(clip, number);
    let length = scale(clip.end - clip.start, AUDIO_RATE);
    let durations: Vec<u32> = if video {
        // The last frame stays on screen until the moment of the key press.
        let at = |t: i64| scale(t - clip.start, VIDEO_SCALE);
        let ends = list.iter().skip(1).map(|s| s.pts).chain([clip.end]);
        list.iter().zip(ends).map(|(s, end)| (at(end) - at(s.pts)) as u32).collect()
    } else {
        vec![AUDIO_FRAME as u32; list.len()]
    };
    let total: u64 = durations.iter().map(|&d| d as u64).sum();
    boxed(o, b"trak", |o| {
        boxed(o, b"tkhd", |o| {
            u32s(o, &[1 << 24 | if number < 2 { 3 } else { 2 }]);
            u64s(o, &[created, created]);
            u32s(o, &[number as u32 + 1, 0]);
            u64s(o, &[length as u64]);
            u32s(o, &[0, 0]);
            // All sounds are alternatives of each other: only one of them plays.
            u16s(o, &[0, !video as u16, if video { 0 } else { 0x100 }, 0]);
            u32s(o, &MATRIX);
            u32s(o, &if video { [f.width << 16, f.height << 16] } else { [0, 0] });
        });
        if !video {
            // Audio packets do not start exactly with the first frame: skip the part before it, or wait.
            let lead = scale(clip.start - list[0].pts, AUDIO_RATE);
            let wait = (-lead).max(0);
            boxed(o, b"edts", |o| {
                boxed(o, b"elst", |o| {
                    u32s(o, &[1 << 24, 1 + (wait > 0) as u32]);
                    if wait > 0 {
                        u64s(o, &[wait as u64, u64::MAX]);
                        u32s(o, &[0x10000]);
                    }
                    u64s(o, &[(length - wait).max(0) as u64, lead.max(0) as u64]);
                    u32s(o, &[0x10000]);
                })
            });
        }
        boxed(o, b"mdia", |o| {
            boxed(o, b"mdhd", |o| {
                u32s(o, &[1 << 24]);
                u64s(o, &[created, created]);
                u32s(o, &[if video { VIDEO_SCALE } else { AUDIO_RATE } as u32]);
                u64s(o, &[total]);
                u16s(o, &[0x55C4, 0]); // language "und"
            });
            boxed(o, b"hdlr", |o| {
                u32s(o, &[0, 0]);
                o.extend_from_slice(if video { b"vide" } else { b"soun" });
                u32s(o, &[0; 3]);
                o.extend_from_slice(if video { "Clipshare".into() } else { title(&clip.audio[number - 1]) }.as_bytes());
                o.push(0);
            });
            boxed(o, b"minf", |o| {
                if video {
                    boxed(o, b"vmhd", |o| u32s(o, &[1, 0, 0]));
                } else {
                    boxed(o, b"smhd", |o| u32s(o, &[0, 0]));
                }
                boxed(o, b"dinf", |o| {
                    boxed(o, b"dref", |o| {
                        u32s(o, &[0, 1]);
                        boxed(o, b"url ", |o| u32s(o, &[1]));
                    })
                });
                boxed(o, b"stbl", |o| {
                    boxed(o, b"stsd", |o| {
                        u32s(o, &[0, 1]);
                        if video {
                            video_entry(o, clip)
                        } else {
                            audio_entry(o)
                        }
                    });
                    index(o, clip, list, &durations, chunks, base, number);
                });
            });
        });
    });
}

fn index(o: &mut Out, clip: &Clip, list: &[Sample], durations: &[u32], chunks: &[Chunk], base: u64, track: usize) {
    boxed(o, b"stts", |o| {
        let mut runs: Vec<[u32; 2]> = Vec::new();
        for &d in durations {
            match runs.last_mut() {
                Some(r) if r[1] == d => r[0] += 1,
                _ => runs.push([1, d]),
            }
        }
        u32s(o, &[0, runs.len() as u32]);
        runs.iter().for_each(|r| u32s(o, r));
    });
    if track == 0 {
        boxed(o, b"stss", |o| {
            let keys: Vec<u32> = (1..).zip(list).filter(|(_, s)| s.key).map(|(n, _)| n).collect();
            u32s(o, &[0, keys.len() as u32]);
            u32s(o, &keys);
        });
    }
    let mine: Vec<&Chunk> = chunks.iter().filter(|c| c.track == track).collect();
    boxed(o, b"stsc", |o| {
        u32s(o, &[0, mine.len() as u32]);
        (1..).zip(&mine).for_each(|(n, c)| u32s(o, &[n, (c.to - c.from) as u32, 1]));
    });
    boxed(o, b"stsz", |o| {
        u32s(o, &[0, 0, list.len() as u32]);
        list.iter().for_each(|s| u32s(o, &[s.size]));
    });
    boxed(o, b"co64", |o| {
        u32s(o, &[0, mine.len() as u32]);
        let mut at = base;
        for c in chunks {
            if c.track == track {
                u64s(o, &[at]);
            }
            at += c.samples(clip).iter().map(|s| s.size as u64).sum::<u64>();
        }
    });
}

fn entry_tag(codec: Codec) -> &'static [u8; 4] {
    match codec {
        Codec::Av1 => b"av01",
        Codec::Hevc => b"hvc1", // not hev1: Safari plays only this one
        Codec::H264 => b"avc1",
    }
}

fn video_entry(o: &mut Out, clip: &Clip) {
    let f = &clip.format;
    let config = match f.codec {
        Codec::Av1 => b"av1C",
        Codec::Hevc => b"hvcC",
        Codec::H264 => b"avcC",
    };
    boxed(o, entry_tag(f.codec), |o| {
        u16s(o, &[0, 0, 0, 1]);
        u32s(o, &[0; 4]);
        u16s(o, &[f.width as u16, f.height as u16]);
        u32s(o, &[72 << 16, 72 << 16, 0]);
        u16s(o, &[1]);
        o.extend_from_slice(&[0; 32]);
        u16s(o, &[24, 0xFFFF]);
        boxed(o, config, |o| o.extend_from_slice(&f.private));
        boxed(o, b"colr", |o| {
            o.extend_from_slice(b"nclx");
            u16s(o, &[1, 1, 1]); // BT.709, limited range
            o.push(0);
        });
        boxed(o, b"pasp", |o| u32s(o, &[1, 1]));
    });
}

fn audio_entry(o: &mut Out) {
    boxed(o, b"mp4a", |o| {
        u16s(o, &[0, 0, 0, 1]);
        u32s(o, &[0, 0]);
        u16s(o, &[2, 16, 0, 0]);
        u32s(o, &[(AUDIO_RATE as u32) << 16]);
        boxed(o, b"esds", |o| {
            u32s(o, &[0]);
            o.extend_from_slice(&[3, 25, 0, 2, 0, 4, 17, 0x40, 0x15, 0, 0, 0]);
            u32s(o, &[AAC_BITRATE, AAC_BITRATE]);
            o.extend_from_slice(&[5, 2, AAC_CONFIG[0], AAC_CONFIG[1], 6, 1, 2]);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::tests::filled;
    use std::time::Duration;

    fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
        let Some(tag) = path.first() else { return Some(data) };
        let mut i = 0;
        while i + 8 <= data.len() {
            let size = match u32_at(data, i) as usize {
                1 => u64::from_be_bytes(data[i + 8..i + 16].try_into().unwrap()) as usize,
                n => n,
            };
            if &data[i + 4..i + 8] == *tag {
                return find(&data[i + 8..i + size], &path[1..]);
            }
            i += size;
        }
        None
    }

    fn u32_at(data: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(data[at..at + 4].try_into().unwrap())
    }

    /// Clip from 6 s to 11.33 s.
    fn sample(name: &str) -> (Clip, Vec<u8>) {
        let clip = filled(name, 5, 12).clip(11 * SEC + SEC / 3, 5 * SEC, 0, Duration::ZERO).unwrap();
        let mut file = Vec::new();
        assert_eq!(write(&mut file, &clip, 0).unwrap(), file.len() as u64);
        (clip, file)
    }

    #[test]
    fn index_points_at_the_right_samples() {
        let (clip, file) = sample("mp4");
        let stbl = find(&file, &[b"moov", b"trak", b"mdia", b"minf", b"stbl"]).unwrap();
        assert_eq!(u32_at(find(stbl, &[b"stsz"]).unwrap(), 8) as usize, clip.video.len());
        let first = u64::from_be_bytes(find(stbl, &[b"co64"]).unwrap()[8..16].try_into().unwrap()) as usize;
        assert_eq!(u32_at(&file, first), 6 * 60);
        let stss = find(stbl, &[b"stss"]).unwrap();
        assert_eq!((u32_at(stss, 4), u32_at(stss, 12)), (6, 61));
    }

    /// The sounds one after another: what is in the file at the places the index says.
    #[test]
    fn every_sound_has_its_own_track() {
        let (clip, file) = sample("sounds");
        let moov = find(&file, &[b"moov"]).unwrap();
        let (mut at, mut names) = (0, Vec::new());
        while at + 8 <= moov.len() {
            let size = u32_at(moov, at) as usize;
            if &moov[at + 4..at + 8] == b"trak" {
                let trak = &moov[at + 8..at + size];
                let hdlr = find(trak, &[b"mdia", b"hdlr"]).unwrap();
                let stbl = find(trak, &[b"mdia", b"minf", b"stbl"]).unwrap();
                let first = u64::from_be_bytes(find(stbl, &[b"co64"]).unwrap()[8..16].try_into().unwrap()) as usize;
                names.push((String::from_utf8_lossy(&hdlr[24..hdlr.len() - 1]).into_owned(), file[first], find(trak, &[b"tkhd"]).unwrap()[3]));
            }
            at += size;
        }
        assert_eq!(clip.audio.len(), 4);
        // The microphone starts in the tenth second, before it there is the packet of silence.
        let is = |name: &str, byte: u8, flags: u8| (name.to_string(), byte, flags);
        assert_eq!(names[1..], [is("Clipshare", 0, 3), is("Game", 1, 2), is("Other", 3, 2), is("Microphone", 0x21, 2)]);
    }

    #[test]
    fn track_length_matches_the_clip() {
        let (clip, file) = sample("len");
        let mdhd = find(&file, &[b"moov", b"trak", b"mdia", b"mdhd"]).unwrap();
        let length = u64::from_be_bytes(mdhd[24..32].try_into().unwrap()) as i64;
        assert!((length - scale(clip.end - clip.start, VIDEO_SCALE)).abs() <= 1, "{length}");
    }
}
