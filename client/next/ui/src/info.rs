//! What a clip file is: picture size, frame rate, codec, length and size, for the menu of the right button.
//! Read straight from the MP4 header (a few hundred kB at most), so no program has to be started for it.

use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// A header bigger than this is not a clip.
const MOST: u64 = 64 << 20;

/// `size` is always there; the rest only when the file says so (`webm` or a damaged file does not).
pub fn read(path: &Path) -> Option<Value> {
    let mut f = File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let mut out = json!({ "size": size });
    if let Some(v) = moov(&mut f, size).as_deref().and_then(video) {
        out["width"] = v.width.into();
        out["height"] = v.height.into();
        out["codec"] = v.codec.into();
        out["fps"] = v.fps.into();
        out["average"] = v.average.into();
        out["duration"] = v.duration.into();
    }
    Some(out)
}

struct Video {
    width: u16,
    height: u16,
    codec: String,
    /// The usual one, and the average: a recorder saves no picture while nothing on the screen changes.
    fps: Option<u32>,
    average: Option<u32>,
    duration: f64,
}

fn moov(f: &mut File, len: u64) -> Option<Vec<u8>> {
    let mut pos = 0u64;
    while pos + 8 <= len {
        let mut h = [0u8; 16];
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.read_exact(&mut h[..8]).ok()?;
        let (mut size, mut head) = (u32::from_be_bytes(h[..4].try_into().ok()?) as u64, 8);
        if size == 1 {
            f.read_exact(&mut h[8..]).ok()?;
            (size, head) = (u64::from_be_bytes(h[8..].try_into().ok()?), 16);
        } else if size == 0 {
            size = len - pos;
        }
        if size < head || size > len - pos {
            return None;
        }
        if &h[4..8] == b"moov" {
            let mut body = vec![0u8; (size - head).min(MOST) as usize];
            f.read_exact(&mut body).ok()?;
            return Some(body);
        }
        pos += size;
    }
    None
}

/// The boxes right in `b` (their type and content). Stops at the first one that does not fit.
fn boxes(mut b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let size = u32at(b, 0)? as usize;
        let size = if size == 0 { b.len() } else { size };
        let (kind, body) = (b.get(4..8)?, b.get(8..size)?);
        b = &b[size..];
        Some((kind, body))
    })
}

fn inside<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(b, |b, want| boxes(b).find(|(kind, _)| kind == want).map(|(_, body)| body))
}

fn u32at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u16at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn video(moov: &[u8]) -> Option<Video> {
    let mdia = boxes(moov)
        .filter(|(kind, _)| kind == b"trak")
        .filter_map(|(_, trak)| inside(trak, &[b"mdia"]))
        .find(|mdia| inside(mdia, &[b"hdlr"]).and_then(|h| h.get(8..12)) == Some(b"vide"))?;
    let mdhd = inside(mdia, &[b"mdhd"])?;
    let long = *mdhd.first()? == 1;
    let scale = u32at(mdhd, if long { 20 } else { 12 })? as f64;
    let length = if long { ((u32at(mdhd, 24)? as u64) << 32 | u32at(mdhd, 28)? as u64) as f64 } else { u32at(mdhd, 16)? as f64 };
    if scale == 0.0 {
        return None;
    }
    let stbl = inside(mdia, &[b"minf", b"stbl"])?;
    let (kind, entry) = boxes(inside(stbl, &[b"stsd"])?.get(8..)?).next()?;
    let codec = match kind {
        b"avc1" | b"avc3" => "H.264".into(),
        b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => "HEVC".into(),
        b"av01" => "AV1".into(),
        b"vp09" => "VP9".into(),
        other => String::from_utf8_lossy(other).trim().to_uppercase(),
    };
    // How many pictures there are, how long they take together, and how long the middle one of them.
    let (mut pictures, mut ticks, mut steps) = (0u64, 0u64, Vec::new());
    if let Some(stts) = inside(stbl, &[b"stts"]) {
        for e in stts.get(8..)?.chunks_exact(8).take(u32at(stts, 4)? as usize) {
            let (n, each) = (u32at(e, 0)? as u64, u32at(e, 4)? as u64);
            pictures += n;
            ticks = ticks.saturating_add(n.saturating_mul(each));
            steps.push((each, n));
        }
    }
    steps.sort_unstable();
    let mut left = pictures / 2;
    let usual = steps.iter().find(|(_, n)| if left < *n { true } else { left -= n; false }).map_or(0, |s| s.0);
    let rate = |n: u64, ticks: u64| (ticks > 0).then(|| (n as f64 * scale / ticks as f64).round() as u32).filter(|n| *n > 0);
    let (fps, average) = (rate(1, usual), rate(pictures, ticks));
    Some(Video { width: u16at(entry, 24)?, height: u16at(entry, 26)?, codec, fps, average, duration: length / scale })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat()
    }

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    fn track(kind: &[u8; 4], codec: &[u8; 4]) -> Vec<u8> {
        let mut entry = vec![0u8; 78];
        entry[24..28].copy_from_slice(&[0x0A, 0x00, 0x05, 0xA0]); // 2560 x 1440
        let stsd = b(b"stsd", &[words(&[0, 1]), b(codec, &entry)].concat());
        let stts = b(b"stts", &words(&[0, 3, 1000, 1500, 200, 6000, 300, 1500]));
        let hdlr = b(b"hdlr", &[&words(&[0, 0])[..], kind, &[0; 12]].concat());
        let mdhd = b(b"mdhd", &words(&[0, 0, 0, 90_000, 2_700_000, 0]));
        b(b"trak", &b(b"mdia", &[mdhd, hdlr, b(b"minf", &b(b"stbl", &[stsd, stts].concat()))].concat()))
    }

    #[test]
    fn reads_the_video_track() {
        let moov = [track(b"soun", b"mp4a"), track(b"vide", b"av01")].concat();
        let v = video(&moov).unwrap();
        assert_eq!((v.width, v.height, v.codec.as_str(), v.fps, v.average, v.duration), (2560, 1440, "AV1", Some(60), Some(43), 30.0));
        // Cut anywhere, it must not panic.
        for n in 0..moov.len() {
            let _ = video(&moov[..n]);
        }
    }

    #[test]
    fn file_without_a_header_has_only_its_size() {
        let p = std::env::temp_dir().join(format!("clipshare-info-{}.mp4", std::process::id()));
        std::fs::write(&p, b"\0\0\0\x10ftypisom\0\0\0\0\0\0\0\x09moovx").unwrap();
        assert_eq!(read(&p).unwrap(), json!({ "size": 25 }));
        std::fs::write(&p, [b("ftyp".as_bytes().try_into().unwrap(), b"isom"), b(b"moov", &track(b"vide", b"hvc1"))].concat()).unwrap();
        assert_eq!(read(&p).unwrap()["codec"], "HEVC");
        std::fs::remove_file(&p).unwrap();
    }
}
