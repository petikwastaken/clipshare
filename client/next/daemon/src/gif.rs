//! Animated GIF thumbnail, the same algorithm and settings as the web upload
//! (`frontend/js/gif.js`), so clips from the client and from the web look alike:
//!  - 5 s segment starting 10 s before the end (short clips: the middle),
//!  - longer side at most 640 px, at most 500 kB,
//!  - size and fps bisected over the same list, the best setting that fits wins,
//!  - one shared palette (median cut), unchanged pixels transparent, frames
//!    cropped to the changed area, "lossy" LZW (a near colour may extend a match).
//!
//! Only the frame source differs: ffmpeg decodes and scales instead of a canvas.

use std::path::Path;
use std::process::Stdio;

use crate::transcode;

const MAX_BYTES: usize = 500 * 1024;
const SEGMENT_S: f64 = 5.0;
const FROM_END_S: f64 = 10.0;
const MAX_SIDE: u32 = 640;
const TOL: i32 = 9; // pixel is not redrawn when its colour differs only this much
const LOSSY: i32 = 14; // a similar colour may replace the exact one to extend an LZW match
const NEAR: usize = 6; // how many similar colours to try
const CONFIGS: &[(u32, u32)] = &[
    (640, 15), (576, 15), (512, 15), (480, 12), (448, 12), (416, 12), (384, 12), (352, 10), (320, 10),
    (288, 10), (256, 8), (224, 8), (192, 8), (160, 6),
];
const TRANSPARENT: u8 = 255;

/// Segment [a, b] in seconds, as `gifSegment` + the clamps in `captureGifFrames`.
fn segment(duration: f64) -> Option<(f64, f64)> {
    let (mut a, mut b) = if duration <= SEGMENT_S {
        (0.0, duration)
    } else {
        let start = if duration >= FROM_END_S + 0.5 {
            duration - FROM_END_S
        } else {
            (duration / 2.0 - SEGMENT_S / 2.0).max(0.0)
        };
        (start, duration.min(start + SEGMENT_S))
    };
    b = b.min(duration - 0.05);
    a = a.min(b - 0.5).max(0.0);
    (b > a).then_some((a, b))
}

fn scaled(w0: u32, h0: u32, side: u32) -> (u32, u32) {
    let scale = (side as f64 / w0.max(h0) as f64).min(1.0);
    (((w0 as f64 * scale).round() as u32).max(2), ((h0 as f64 * scale).round() as u32).max(2))
}

fn video_size(input: &Path) -> Option<(u32, u32)> {
    transcode::probe(input).filter(|i| i.width > 0 && i.height > 0).map(|i| (i.width, i.height))
}

/// RGB frames of the segment at `fps`, scaled to w x h.
fn frames(input: &Path, a: f64, b: f64, w: u32, h: u32, fps: u32) -> Option<Vec<Vec<u8>>> {
    let out = transcode::output(
        transcode::cmd()
            .args(["-ss", &format!("{a:.3}"), "-t", &format!("{:.3}", b - a), "-i"])
            .arg(input)
            .args(["-an", "-vf", &format!("fps={fps},scale={w}:{h}:flags=bicubic"), "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"])
            .stderr(Stdio::null()),
    )
    .ok()?;
    let size = (w * h * 3) as usize;
    if !out.status.success() || out.stdout.len() < size {
        return None;
    }
    Some(out.stdout.chunks_exact(size).map(|c| c.to_vec()).collect())
}

/// Video -> GIF (at most 500 kB), or `None` when nothing fits or ffmpeg fails.
/// `start`: the 5 s segment starts here (picked in the window), else as on the web.
pub fn make(input: &Path, duration: f64, start: Option<f64>) -> Option<Vec<u8>> {
    let (a, b) = match start {
        Some(s) => {
            let b = (s.max(0.0) + SEGMENT_S).min(duration - 0.05);
            let a = s.max(0.0).min(b - 0.5).max(0.0);
            if b <= a {
                return None;
            }
            (a, b)
        }
        None => segment(duration)?,
    };
    let (w0, h0) = video_size(input)?;
    let (cw, ch) = scaled(w0, h0, MAX_SIDE);
    let cap_side = cw.max(ch);
    let mut ladder: Vec<(u32, u32)> = Vec::new();
    for &(side, fps) in CONFIGS {
        let s = side.min(cap_side); // a small video is not upscaled
        if !ladder.contains(&(s, fps)) {
            ladder.push((s, fps));
        }
    }
    let (mut lo, mut hi) = (0i32, ladder.len() as i32 - 1);
    let mut best = None;
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let (side, fps) = ladder[mid as usize];
        let (w, h) = scaled(w0, h0, side);
        let f = frames(input, a, b, w, h, fps)?;
        match encode(&f, w as usize, h as usize, fps, MAX_BYTES) {
            Some(g) => {
                best = Some(g);
                hi = mid - 1;
            }
            None => lo = mid + 1,
        }
    }
    best
}

// ---- palette: median cut over a 15-bit histogram ----

#[inline]
fn key(r: u8, g: u8, b: u8) -> usize {
    ((r as usize >> 3) << 10) | ((g as usize >> 3) << 5) | (b as usize >> 3)
}

#[inline]
fn chan(k: usize, c: usize) -> usize {
    match c {
        0 => (k >> 10) & 31,
        1 => (k >> 5) & 31,
        _ => k & 31,
    }
}

struct Bx {
    lo: usize,
    hi: usize,
    count: u64,
    axis: usize,
    range: i32,
}

fn palette(frames: &[Vec<u8>]) -> (Vec<u8>, usize) {
    let mut hist = vec![0u32; 32768];
    for f in frames {
        for p in f.chunks_exact(3).step_by(4) {
            hist[key(p[0], p[1], p[2])] += 1; // every fourth pixel is enough
        }
    }
    let mut keys: Vec<usize> = (0..32768).filter(|&k| hist[k] > 0).collect();
    let make_box = |keys: &[usize], lo: usize, hi: usize| {
        let (mut min, mut max) = ([31i32; 3], [0i32; 3]);
        let mut count = 0u64;
        for &k in &keys[lo..hi] {
            for c in 0..3 {
                let v = chan(k, c) as i32;
                min[c] = min[c].min(v);
                max[c] = max[c].max(v);
            }
            count += hist[k] as u64;
        }
        let ranges = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
        let top = *ranges.iter().max().unwrap();
        let axis = ranges.iter().position(|&r| r == top).unwrap();
        Bx { lo, hi, count, axis, range: ranges[axis] }
    };
    let mut boxes = vec![make_box(&keys, 0, keys.len())];
    while boxes.len() < 255 {
        let mut best = None;
        let mut best_score = 0.0;
        for (i, bx) in boxes.iter().enumerate() {
            let score = bx.range as f64 * (bx.count as f64).sqrt();
            if bx.hi - bx.lo > 1 && bx.range > 0 && score > best_score {
                best_score = score;
                best = Some(i);
            }
        }
        let Some(best) = best else { break };
        let (lo, hi, axis, count) = (boxes[best].lo, boxes[best].hi, boxes[best].axis, boxes[best].count);
        keys[lo..hi].sort_by_key(|&k| chan(k, axis));
        let mut acc = 0u64;
        let mut mid = lo + 1;
        for i in lo..hi - 1 {
            acc += hist[keys[i]] as u64;
            if acc as f64 >= count as f64 / 2.0 {
                mid = i + 1;
                break;
            }
            mid = i + 2;
        }
        mid = mid.max(lo + 1).min(hi - 1);
        boxes[best] = make_box(&keys, lo, mid);
        boxes.insert(best + 1, make_box(&keys, mid, hi));
    }
    let mut pal = vec![0u8; 256 * 3];
    for (i, bx) in boxes.iter().enumerate() {
        let (mut r, mut g, mut b) = (0f64, 0f64, 0f64);
        for &k in &keys[bx.lo..bx.hi] {
            let w = hist[k] as f64;
            r += (((k >> 10) & 31) << 3 | 4) as f64 * w;
            g += (((k >> 5) & 31) << 3 | 4) as f64 * w;
            b += ((k & 31) << 3 | 4) as f64 * w;
        }
        let w = bx.count.max(1) as f64;
        pal[i * 3] = (r / w).round() as u8;
        pal[i * 3 + 1] = (g / w).round() as u8;
        pal[i * 3 + 2] = (b / w).round() as u8;
    }
    (pal, boxes.len().max(1))
}

/// Colour distance (weights ~ perception; they sum to 9, so threshold = 9 * diff^2).
#[inline]
fn dist(pal: &[u8], i: usize, r: i32, g: i32, b: i32) -> i32 {
    let dr = pal[i * 3] as i32 - r;
    let dg = pal[i * 3 + 1] as i32 - g;
    let db = pal[i * 3 + 2] as i32 - b;
    2 * dr * dr + 4 * dg * dg + 3 * db * db
}

/// For each colour the similar ones (most similar first), for lossy LZW.
struct Near {
    list: Vec<u8>,
    cnt: Vec<u8>,
}

fn near_lists(pal: &[u8], colors: usize, lossy: i32) -> Near {
    let limit = 9 * lossy * lossy;
    let mut list = vec![0u8; 256 * NEAR];
    let mut cnt = vec![0u8; 256];
    for i in 0..colors {
        let mut found: Vec<(i32, usize)> = (0..colors)
            .filter(|&j| j != i)
            .map(|j| (dist(pal, j, pal[i * 3] as i32, pal[i * 3 + 1] as i32, pal[i * 3 + 2] as i32), j))
            .filter(|&(d, _)| d <= limit)
            .collect();
        found.sort_by_key(|&(d, _)| d);
        cnt[i] = found.len().min(NEAR) as u8;
        for k in 0..cnt[i] as usize {
            list[i * NEAR + k] = found[k].1 as u8;
        }
    }
    Near { list, cnt }
}

// ---- writing the GIF ----

struct Lzw {
    codes: Vec<i32>,
    gen: Vec<u32>,
    generation: u32,
}

impl Lzw {
    fn new() -> Lzw {
        Lzw { codes: vec![0; 1 << 20], gen: vec![0; 1 << 20], generation: 0 }
    }

    /// LZW (min code size 8) in 255-byte sub-blocks. Lossy: when the exact match
    /// is missing, a near colour that has one is used and written back to `idx`.
    fn write(&mut self, out: &mut Vec<u8>, idx: &mut [u8], near: &Near) {
        const MIN: u32 = 8;
        let clear = 1u32 << MIN;
        let eoi = clear + 1;
        out.push(MIN as u8);
        let mut block = out.len();
        out.push(0);
        let mut cur = 0u32;
        let mut shift = 0u32;
        let mut code_size = MIN + 1;
        let mut next = eoi + 1;
        self.generation += 1;
        let mut gen = self.generation;

        let mut emit = |out: &mut Vec<u8>, block: &mut usize, code: u32, code_size: u32| {
            cur |= code << shift;
            shift += code_size;
            while shift >= 8 {
                out.push((cur & 0xff) as u8);
                cur >>= 8;
                shift -= 8;
                if out.len() == *block + 256 {
                    out[*block] = 255;
                    *block = out.len();
                    out.push(0);
                }
            }
        };

        emit(out, &mut block, clear, code_size);
        let mut prefix = idx[0] as u32;
        for i in 1..idx.len() {
            let mut k = idx[i] as u32;
            let mut key = ((prefix << 8) | k) as usize;
            if self.gen[key] != gen {
                for c in 0..near.cnt[k as usize] as usize {
                    let alt = near.list[k as usize * NEAR + c] as u32;
                    let key2 = ((prefix << 8) | alt) as usize;
                    if self.gen[key2] == gen {
                        k = alt;
                        key = key2;
                        idx[i] = alt as u8;
                        break;
                    }
                }
            }
            if self.gen[key] == gen {
                prefix = self.codes[key] as u32;
                continue;
            }
            emit(out, &mut block, prefix, code_size);
            if next == 4096 {
                emit(out, &mut block, clear, code_size);
                next = eoi + 1;
                code_size = MIN + 1;
                self.generation += 1;
                gen = self.generation;
            } else {
                if next >= (1 << code_size) {
                    code_size += 1;
                }
                self.gen[key] = gen;
                self.codes[key] = next as i32;
                next += 1;
            }
            prefix = k;
        }
        emit(out, &mut block, prefix, code_size);
        emit(out, &mut block, eoi, code_size);
        if shift > 0 {
            out.push((cur & 0xff) as u8);
            if out.len() == block + 256 {
                out[block] = 255;
                block = out.len();
                out.push(0);
            }
        }
        if out.len() == block + 1 {
            out[block] = 0; // empty block = terminator
        } else {
            out[block] = (out.len() - block - 1) as u8;
            out.push(0);
        }
    }
}

fn u16le(out: &mut Vec<u8>, v: usize) {
    out.push((v & 0xff) as u8);
    out.push(((v >> 8) & 0xff) as u8);
}

/// Encode RGB frames (all w x h) to a GIF. `None` when it grows past `max_bytes`
/// (encoding stops right there).
fn encode(frames: &[Vec<u8>], width: usize, height: usize, fps: u32, max_bytes: usize) -> Option<Vec<u8>> {
    let (pal, colors) = palette(frames);
    let near = near_lists(&pal, colors, LOSSY);
    let mut lookup = vec![-1i16; 32768];
    let mut nearest = |k: usize| -> u8 {
        if lookup[k] >= 0 {
            return lookup[k] as u8;
        }
        let r = (((k >> 10) & 31) << 3 | 4) as i32;
        let g = (((k >> 5) & 31) << 3 | 4) as i32;
        let b = ((k & 31) << 3 | 4) as i32;
        let mut best = 0;
        let mut best_d = i32::MAX;
        for i in 0..colors {
            let d = dist(&pal, i, r, g, b);
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        lookup[k] = best as i16;
        best as u8
    };
    let same = 9 * TOL * TOL;

    let mut out: Vec<u8> = Vec::with_capacity(max_bytes.min(1 << 20));
    out.extend_from_slice(b"GIF89a");
    u16le(&mut out, width);
    u16le(&mut out, height);
    out.extend_from_slice(&[0xf7, 0, 0]); // global palette, 8 bits
    out.extend_from_slice(&pal);
    // loop forever
    out.extend_from_slice(&[0x21, 0xff, 11]);
    out.extend_from_slice(b"NETSCAPE2.0");
    out.extend_from_slice(&[3, 1, 0, 0, 0]);

    let n = width * height;
    let mut shown = vec![0u8; n]; // colour index actually visible now
    let mut curr = vec![0u8; n];
    let delay_for = |k: usize| {
        ((k + 1) as f64 * 100.0 / fps as f64).round() as usize - (k as f64 * 100.0 / fps as f64).round() as usize
    };
    let mut last_delay_pos = 0;
    let mut last_delay = 0usize;
    let mut lzw = Lzw::new();

    for (f, d) in frames.iter().enumerate() {
        let delay = delay_for(f);
        let (mut x0, mut y0, mut w, mut h) = (0, 0, width, height);
        let mut idx: Vec<u8>;
        if f == 0 {
            for p in 0..n {
                let q = p * 3;
                curr[p] = nearest(key(d[q], d[q + 1], d[q + 2]));
            }
            idx = curr.clone();
        } else {
            // changed area: pixels farther than `TOL` from the colour shown now
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (width, height, 0usize, 0usize);
            let mut any = false;
            for y in 0..height {
                for x in 0..width {
                    let p = y * width + x;
                    let q = p * 3;
                    let s = shown[p] as usize;
                    let dr = d[q] as i32 - pal[s * 3] as i32;
                    let dg = d[q + 1] as i32 - pal[s * 3 + 1] as i32;
                    let db = d[q + 2] as i32 - pal[s * 3 + 2] as i32;
                    if 2 * dr * dr + 4 * dg * dg + 3 * db * db <= same {
                        curr[p] = TRANSPARENT;
                        continue;
                    }
                    let c = nearest(key(d[q], d[q + 1], d[q + 2]));
                    if c as usize == s {
                        curr[p] = TRANSPARENT;
                        continue;
                    }
                    curr[p] = c;
                    any = true;
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
            if !any {
                // no change: extend the previous frame
                last_delay += delay;
                out[last_delay_pos] = (last_delay & 0xff) as u8;
                out[last_delay_pos + 1] = ((last_delay >> 8) & 0xff) as u8;
                continue;
            }
            x0 = min_x;
            y0 = min_y;
            w = max_x - min_x + 1;
            h = max_y - min_y + 1;
            idx = Vec::with_capacity(w * h);
            for y in 0..h {
                let row = (y0 + y) * width + x0;
                idx.extend_from_slice(&curr[row..row + w]);
            }
        }

        out.extend_from_slice(&[0x21, 0xf9, 4, (1 << 2) | (f > 0) as u8]); // disposal: keep, (transparency)
        last_delay_pos = out.len();
        last_delay = delay.max(2);
        u16le(&mut out, last_delay);
        out.extend_from_slice(&[TRANSPARENT, 0, 0x2c]);
        u16le(&mut out, x0);
        u16le(&mut out, y0);
        u16le(&mut out, w);
        u16le(&mut out, h);
        out.push(0);
        lzw.write(&mut out, &mut idx, &near);
        // lossy LZW may have changed colours: `shown` must match what is visible
        for y in 0..h {
            let row = (y0 + y) * width + x0;
            for x in 0..w {
                let c = idx[y * w + x];
                if c != TRANSPARENT {
                    shown[row + x] = c;
                }
            }
        }
        if out.len() > max_bytes {
            return None;
        }
    }
    out.push(0x3b);
    (out.len() <= max_bytes).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_like_web() {
        assert_eq!(segment(30.0), Some((20.0, 25.0)));
        assert_eq!(segment(8.0), Some((1.5, 6.5)));
        assert_eq!(segment(3.0), Some((0.0, 2.95)));
        assert_eq!(segment(0.04), None);
    }

    /// Real clip: `CLIPSHARE_TEST_CLIP=<mp4> CLIPSHARE_TEST_DURATION=<s> cargo test -- --ignored gif_from_clip`
    /// writes `<mp4>.gif` next to it.
    #[test]
    #[ignore]
    fn gif_from_clip() {
        let clip = std::path::PathBuf::from(std::env::var("CLIPSHARE_TEST_CLIP").unwrap());
        let t = std::time::Instant::now();
        let dur: f64 = std::env::var("CLIPSHARE_TEST_DURATION").map_or(20.0, |d| d.parse().unwrap());
        let g = make(&clip, dur, None).expect("no gif");
        println!("gif {} B in {:?}", g.len(), t.elapsed());
        std::fs::write(clip.with_extension("gif"), g).unwrap();
    }

    #[test]
    fn encodes_valid_gif() {
        let (w, h) = (32usize, 16usize);
        let frames: Vec<Vec<u8>> = (0..5)
            .map(|f| (0..w * h).flat_map(|p| [((p % w) * 8) as u8, (f * 40) as u8, ((p / w) * 16) as u8]).collect())
            .collect();
        let g = encode(&frames, w, h, 10, MAX_BYTES).unwrap();
        assert!(g.starts_with(b"GIF89a") && *g.last().unwrap() == 0x3b);
        assert!(encode(&frames, w, h, 10, 100).is_none());
    }
}
