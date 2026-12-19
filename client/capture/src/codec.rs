//! Turns raw encoder output into MP4 samples and the decoder configuration box.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    Av1,
    Hevc,
    H264,
}

impl Codec {
    /// Best compression first.
    pub const ALL: [Codec; 3] = [Codec::Av1, Codec::Hevc, Codec::H264];

    pub fn name(self) -> &'static str {
        match self {
            Codec::Av1 => "AV1",
            Codec::Hevc => "HEVC",
            Codec::H264 => "H.264",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct VideoFormat {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    /// Content of the av1C / hvcC / avcC box.
    pub private: Vec<u8>,
}

/// Converts one encoded frame. The second value is the decoder configuration, when the frame carries it.
pub fn convert(codec: Codec, data: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    if codec == Codec::Av1 {
        return convert_av1(data);
    }
    let mut out = Vec::with_capacity(data.len() + 16);
    let (mut vps, mut sps, mut pps) = (None, None, None);
    for nal in nals(data) {
        let kind = if codec == Codec::Hevc { (nal[0] >> 1) & 0x3F } else { nal[0] & 0x1F };
        match (codec, kind) {
            (Codec::Hevc, 32) => vps = Some(nal),
            (Codec::Hevc, 33) | (Codec::H264, 7) => sps = Some(nal),
            (Codec::Hevc, 34) | (Codec::H264, 8) => pps = Some(nal),
            (Codec::Hevc, 35) | (Codec::H264, 9) => {} // access unit delimiter, useless in MP4
            _ => {
                out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                out.extend_from_slice(nal);
            }
        }
    }
    let private = match (codec, vps, sps, pps) {
        (Codec::Hevc, Some(v), Some(s), Some(p)) => hvcc(v, s, p),
        (Codec::H264, _, Some(s), Some(p)) => avcc(s, p),
        _ => None,
    };
    (out, private)
}

/// Splits an Annex B stream (00 00 01 start codes) into NAL units.
fn nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i + 2] > 1 {
            i += 3;
        } else if data[i..i + 3] == [0, 0, 1] {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (n, &from) in starts.iter().enumerate() {
        let mut to = starts.get(n + 1).map_or(data.len(), |next| next - 3);
        // A NAL never ends with a zero byte: zeros here belong to the next 4-byte start code or padding.
        while to > from && data[to - 1] == 0 {
            to -= 1;
        }
        if to > from {
            out.push(&data[from..to]);
        }
    }
    out
}

/// Removes emulation prevention bytes (00 00 03 -> 00 00).
fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

fn push_nal(out: &mut Vec<u8>, nal: &[u8]) {
    out.extend_from_slice(&(nal.len() as u16).to_be_bytes());
    out.extend_from_slice(nal);
}

fn hvcc(vps: &[u8], sps: &[u8], pps: &[u8]) -> Option<Vec<u8>> {
    let raw = unescape(sps);
    let mut out = vec![1];
    // 2 bytes NAL header + 1 byte ids, then profile, compatibility, constraints and level.
    out.extend_from_slice(raw.get(3..15)?);
    // No spatial segmentation or parallelism info, 4:2:0, 8 bit, one temporal layer, 4-byte lengths.
    out.extend_from_slice(&[0xF0, 0, 0xFC, 0xFC | 1, 0xF8, 0xF8, 0, 0, 1 << 3 | 1 << 2 | 3, 3]);
    for (kind, nal) in [(32, vps), (33, sps), (34, pps)] {
        out.extend_from_slice(&[0x80 | kind, 0, 1]);
        push_nal(&mut out, nal);
    }
    Some(out)
}

fn avcc(sps: &[u8], pps: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![1, *sps.get(1)?, *sps.get(2)?, *sps.get(3)?, 0xFF, 0xE1];
    push_nal(&mut out, sps);
    out.push(1);
    push_nal(&mut out, pps);
    if sps[1] >= 100 {
        out.extend_from_slice(&[0xFC | 1, 0xF8, 0xF8, 0]); // 4:2:0, 8 bit
    }
    Some(out)
}

const OBU_SEQUENCE: u8 = 1;
const OBU_TEMPORAL_DELIMITER: u8 = 2;

fn convert_av1(data: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut out = Vec::with_capacity(data.len());
    let (mut config, mut i) = (None, 0);
    while i < data.len() {
        let head = data[i];
        let kind = (head >> 3) & 15;
        let mut p = i + 1 + (head >> 2 & 1) as usize;
        let mut size = data.len().saturating_sub(p);
        if head & 2 != 0 {
            let (mut value, mut shift) = (0usize, 0);
            while let Some(&b) = data.get(p) {
                p += 1;
                value |= ((b & 0x7F) as usize) << shift;
                shift += 7;
                if b & 0x80 == 0 || shift > 28 {
                    break;
                }
            }
            size = value;
        }
        let end = (p + size).min(data.len());
        if kind == OBU_SEQUENCE && config.is_none() {
            config = data.get(p..end).and_then(|body| av1c(body, &data[i..end]));
        }
        if kind != OBU_TEMPORAL_DELIMITER {
            out.extend_from_slice(&data[i..end]);
        }
        i = end.max(i + 1);
    }
    (out, config)
}

struct Bits<'a>(&'a [u8], usize);
impl Bits<'_> {
    fn take(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | (self.0.get(self.1 / 8)? >> (7 - self.1 % 8) & 1) as u32;
            self.1 += 1;
        }
        Some(v)
    }
}

/// `body` is the sequence header payload, `obu` the same thing with its OBU header.
fn av1c(body: &[u8], obu: &[u8]) -> Option<Vec<u8>> {
    let mut b = Bits(body, 0);
    let profile = b.take(3)?;
    b.take(1)?; // still_picture
    if b.take(1)? == 0 {
        if b.take(1)? == 1 {
            b.take(64)?; // tick and time scale
            if b.take(1)? == 1 {
                // uvlc num_ticks_per_picture
                let mut zeros = 0;
                while b.take(1)? == 0 {
                    zeros += 1;
                }
                b.take(zeros)?;
            }
            if b.take(1)? == 1 {
                b.take(47)?; // decoder model
            }
        }
        b.take(1 + 5 + 12)?; // display delay flag, operating point count and the first point
    }
    let level = b.take(5)?;
    let tier = if level > 7 { b.take(1)? } else { 0 };
    // The recorder always feeds 8-bit 4:2:0.
    let mut out = vec![0x81, (profile << 5 | level) as u8, (tier << 7) as u8 | 0b1100, 0];
    out.extend_from_slice(obu);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_nals_with_both_start_codes() {
        let data = [0, 0, 0, 1, 0x40, 1, 9, 0, 0, 1, 0x42, 1, 7, 0, 0, 0, 1, 0x26, 1, 5];
        assert_eq!(nals(&data), [&[0x40, 1, 9][..], &[0x42, 1, 7], &[0x26, 1, 5]]);
    }

    #[test]
    fn hevc_keyframe_gives_config_and_sample() {
        let mut data = vec![0, 0, 0, 1, 0x40, 1, 0xAA];
        // SPS whose profile bytes contain emulation prevention bytes.
        data.extend([0, 0, 1, 0x42, 1, 1, 1, 0x60, 0, 0, 3, 0, 0x90, 0, 0, 3, 0, 0, 3, 0, 120, 0xB1]);
        data.extend([0, 0, 1, 0x44, 1, 0xC1, 0, 0, 1, 0x26, 1, 1, 2, 3]);
        let (sample, config) = convert(Codec::Hevc, &data);
        assert_eq!(sample, [0, 0, 0, 5, 0x26, 1, 1, 2, 3]);
        let c = config.unwrap();
        assert_eq!(c[..13], [1, 1, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 120]);
        assert_eq!(c[21..23], [0x0F, 3]);
    }

    #[test]
    fn h264_frame_without_parameter_sets_has_no_config() {
        let (sample, config) = convert(Codec::H264, &[0, 0, 0, 1, 9, 0x10, 0, 0, 1, 0x41, 5]);
        assert_eq!(sample, [0, 0, 0, 2, 0x41, 5]);
        assert!(config.is_none());
    }

    #[test]
    fn av1_drops_temporal_delimiter_and_reads_level() {
        // Delimiter, sequence header (profile 0, level 8, tier 0), frame.
        let data = [0x12, 0, 0x0A, 4, 0, 0, 0, 0x40, 0x32, 2, 7, 7];
        let (sample, config) = convert(Codec::Av1, &data);
        assert_eq!(sample, data[2..]);
        let c = config.unwrap();
        assert_eq!(c[..4], [0x81, 8, 0x0C, 0]);
        assert_eq!(c[4..], data[2..8]);
    }
}
