//! Writes ui/icons/icon.ico (the exe icon) from the same logo renderer the tray uses.
//! Run: cargo run -p clipshare-next-daemon --example make_ico

#[path = "../src/icons.rs"]
#[allow(dead_code)]
mod icons;

use std::io::Write;

fn main() {
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| dib(s, &icons::render(s, 0xF2EA00))).collect();

    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, img) in sizes.iter().zip(&images) {
        let dim = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in &images {
        out.extend_from_slice(img);
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/icons/icon.ico");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::File::create(&path).unwrap().write_all(&out).unwrap();
    println!("wrote {}", path.display());
}

/// ICO image entry: BITMAPINFOHEADER, bottom-up BGRA pixels, empty AND mask.
fn dib(size: u32, top_down: &[u32]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&(size as i32).to_le_bytes());
    v.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(&[0u8; 24]);
    for y in (0..size).rev() {
        for x in 0..size {
            v.extend_from_slice(&top_down[(y * size + x) as usize].to_le_bytes());
        }
    }
    let mask_row = size.div_ceil(32) * 4;
    v.extend(std::iter::repeat_n(0u8, (mask_row * size) as usize));
    v
}
