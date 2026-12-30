//! Minimal MP4 reader: is the `moov` atom there, and how long is the clip.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// `Ok(Some(seconds))` when the file has a complete `moov` with `mvhd`,
/// `Ok(None)` while the recorder is still writing (no `moov` yet).
pub fn duration_if_complete(path: &Path) -> io::Result<Option<f64>> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut pos = 0u64;
    while pos + 8 <= len {
        let (size, kind, header) = read_box_header(&mut f, pos, len)?;
        // (A damaged file can say any size.)
        if size < header || size > len - pos {
            return Ok(None);
        }
        if &kind == b"moov" {
            return read_mvhd(&mut f, pos + header, pos + size);
        }
        pos += size;
    }
    Ok(None)
}

fn read_box_header(f: &mut File, pos: u64, file_len: u64) -> io::Result<(u64, [u8; 4], u64)> {
    f.seek(SeekFrom::Start(pos))?;
    let mut h = [0u8; 8];
    f.read_exact(&mut h)?;
    let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
    let kind = [h[4], h[5], h[6], h[7]];
    let mut header = 8;
    if size == 1 {
        let mut b = [0u8; 8];
        f.read_exact(&mut b)?;
        size = u64::from_be_bytes(b);
        header = 16;
    } else if size == 0 {
        size = file_len - pos;
    }
    Ok((size, kind, header))
}

fn read_mvhd(f: &mut File, start: u64, end: u64) -> io::Result<Option<f64>> {
    let mut pos = start;
    while pos + 8 <= end {
        let (size, kind, header) = read_box_header(f, pos, end)?;
        if size < header || size > end - pos {
            return Ok(None);
        }
        if &kind == b"mvhd" {
            f.seek(SeekFrom::Start(pos + header))?;
            let mut vf = [0u8; 4];
            f.read_exact(&mut vf)?;
            let (timescale, duration) = if vf[0] == 1 {
                let mut b = [0u8; 28];
                f.read_exact(&mut b)?;
                let ts = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
                let d = u64::from_be_bytes([b[20], b[21], b[22], b[23], b[24], b[25], b[26], b[27]]);
                (ts, d)
            } else {
                let mut b = [0u8; 16];
                f.read_exact(&mut b)?;
                let ts = u32::from_be_bytes([b[8], b[9], b[10], b[11]]);
                let d = u32::from_be_bytes([b[12], b[13], b[14], b[15]]) as u64;
                (ts, d)
            };
            if timescale == 0 {
                return Ok(None);
            }
            return Ok(Some(duration as f64 / timescale as f64));
        }
        pos += size;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn reads_duration_and_detects_missing_moov() {
        let dir = std::env::temp_dir().join(format!("cs-mp4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        // mvhd v0: version/flags, creation, modification, timescale 1000, duration 30500
        let mut mvhd = vec![0u8; 4];
        mvhd.extend_from_slice(&[0; 8]);
        mvhd.extend_from_slice(&1000u32.to_be_bytes());
        mvhd.extend_from_slice(&30_500u32.to_be_bytes());
        let mut file = boxed(b"ftyp", b"isom0000");
        file.extend(boxed(b"mdat", &[1, 2, 3, 4]));
        file.extend(boxed(b"moov", &boxed(b"mvhd", &mvhd)));

        let done = dir.join("done.mp4");
        std::fs::File::create(&done).unwrap().write_all(&file).unwrap();
        assert_eq!(duration_if_complete(&done).unwrap(), Some(30.5));

        let mut partial = boxed(b"ftyp", b"isom0000");
        partial.extend(boxed(b"mdat", &[1, 2, 3, 4]));
        let writing = dir.join("writing.mp4");
        std::fs::File::create(&writing).unwrap().write_all(&partial).unwrap();
        assert_eq!(duration_if_complete(&writing).unwrap(), None);

        // A box that says it is almost 2^64 long.
        let mut wild = boxed(b"ftyp", b"isom0000");
        wild.extend([0, 0, 0, 1]);
        wild.extend(b"mdat");
        wild.extend((u64::MAX - 7).to_be_bytes());
        let damaged = dir.join("damaged.mp4");
        std::fs::File::create(&damaged).unwrap().write_all(&wild).unwrap();
        assert_eq!(duration_if_complete(&damaged).unwrap(), None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
