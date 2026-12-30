//! Tray icons drawn at runtime from the Clipshare logo path, so they are sharp
//! at any DPI and need no image files. The logo dot takes the state color.

use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

/// Logo shape from the favicon.svg of the website (viewBox 0 0 85 85), without the dot.
const LOGO: &str = "M56.7,70.9c0,7.8-5.7,14.2-12.8,14.2s-12.8-6.4-12.8-14.2-7-14.2-15.6-14.2S0,50.3,0,42.5s7-14.2,15.6-14.2,15.6-6.3,15.6-14.2S36.9,0,43.9,0s12.8,6.3,12.8,14.2-5.7,14.2-12.8,14.2-12.8,6.3-12.8,14.2,5.7,14.2,12.8,14.2,12.8,6.4,12.8,14.2Z";
const DOT: (f32, f32, f32) = (70.9, 42.5, 14.2);
const BG: u32 = 0x1d1d1b;

/// Parse the subset of SVG path syntax the logo uses (M, C, S, Z, absolute and relative)
/// and flatten curves into a polygon.
fn flatten(d: &str) -> Vec<(f32, f32)> {
    let mut nums: Vec<f32> = Vec::new();
    let mut cmds: Vec<(char, Vec<f32>)> = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, nums: &mut Vec<f32>| {
        if !cur.is_empty() {
            if let Ok(v) = cur.parse() {
                nums.push(v);
            }
            cur.clear();
        }
    };
    let mut cmd = ' ';
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() {
            flush(&mut cur, &mut nums);
            if cmd != ' ' {
                cmds.push((cmd, std::mem::take(&mut nums)));
            }
            cmd = ch;
        } else if ch == ',' || ch == ' ' {
            flush(&mut cur, &mut nums);
        } else if ch == '-' || (ch == '.' && cur.contains('.')) {
            flush(&mut cur, &mut nums);
            cur.push(ch);
        } else {
            cur.push(ch);
        }
    }
    flush(&mut cur, &mut nums);
    cmds.push((cmd, nums));

    let mut pts = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut cx2, mut cy2) = (0.0f32, 0.0f32); // last second control point
    let push_curve = |pts: &mut Vec<(f32, f32)>, p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p3: (f32, f32)| {
        for i in 1..=12 {
            let t = i as f32 / 12.0;
            let u = 1.0 - t;
            let bx = u * u * u * p0.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * p3.0;
            let by = u * u * u * p0.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * p3.1;
            pts.push((bx, by));
        }
    };
    for (c, n) in cmds {
        let rel = c.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        match c.to_ascii_uppercase() {
            'M' if n.len() >= 2 => {
                x = ox + n[0];
                y = oy + n[1];
                cx2 = x;
                cy2 = y;
                pts.push((x, y));
            }
            'C' => {
                for k in n.chunks_exact(6) {
                    let (bx, by) = if rel { (x, y) } else { (0.0, 0.0) };
                    let c1 = (bx + k[0], by + k[1]);
                    let c2 = (bx + k[2], by + k[3]);
                    let p3 = (bx + k[4], by + k[5]);
                    push_curve(&mut pts, (x, y), c1, c2, p3);
                    cx2 = c2.0;
                    cy2 = c2.1;
                    x = p3.0;
                    y = p3.1;
                }
            }
            'S' => {
                for k in n.chunks_exact(4) {
                    let (bx, by) = if rel { (x, y) } else { (0.0, 0.0) };
                    let c1 = (2.0 * x - cx2, 2.0 * y - cy2);
                    let c2 = (bx + k[0], by + k[1]);
                    let p3 = (bx + k[2], by + k[3]);
                    push_curve(&mut pts, (x, y), c1, c2, p3);
                    cx2 = c2.0;
                    cy2 = c2.1;
                    x = p3.0;
                    y = p3.1;
                }
            }
            _ => {}
        }
    }
    pts
}

/// Non-zero winding test.
fn inside(poly: &[(f32, f32)], px: f32, py: f32) -> bool {
    let mut wn = 0i32;
    let n = poly.len();
    for i in 0..n {
        let (x0, y0) = poly[i];
        let (x1, y1) = poly[(i + 1) % n];
        let cross = (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0);
        if y0 <= py {
            if y1 > py && cross > 0.0 {
                wn += 1;
            }
        } else if y1 <= py && cross < 0.0 {
            wn -= 1;
        }
    }
    wn != 0
}

/// Render BGRA pixels (top-down) of the logo with the dot in `dot_rgb`.
pub fn render(size: u32, dot_rgb: u32) -> Vec<u32> {
    let poly = flatten(LOGO);
    let s = size as f32;
    let pad = s * 0.12;
    let k = (s - 2.0 * pad) / 85.0;
    let radius = s * 0.22;
    const SS: u32 = 4; // supersampling per axis
    let mut out = vec![0u32; (size * size) as usize];
    for py in 0..size {
        for px in 0..size {
            let (mut bg, mut fg, mut dot) = (0u32, 0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = px as f32 + (sx as f32 + 0.5) / SS as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SS as f32;
                    // rounded square background
                    let qx = (x - s / 2.0).abs() - (s / 2.0 - radius);
                    let qy = (y - s / 2.0).abs() - (s / 2.0 - radius);
                    let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                    if d > radius {
                        continue;
                    }
                    bg += 1;
                    let lx = (x - pad) / k;
                    let ly = (y - pad) / k;
                    if (lx - DOT.0).powi(2) + (ly - DOT.1).powi(2) <= DOT.2 * DOT.2 {
                        dot += 1;
                    } else if inside(&poly, lx, ly) {
                        fg += 1;
                    }
                }
            }
            if bg == 0 {
                continue;
            }
            let total = (SS * SS) as f32;
            let mix = |shift: u32| -> u32 {
                let b = ((BG >> shift) & 0xff) as f32;
                let f = 255.0;
                let dc = ((dot_rgb >> shift) & 0xff) as f32;
                let back = (bg - fg - dot) as f32;
                ((b * back + f * fg as f32 + dc * dot as f32) / bg as f32).round() as u32
            };
            let a = ((bg as f32 / total) * 255.0).round() as u32;
            out[(py * size + px) as usize] = (a << 24) | (mix(16) << 16) | (mix(8) << 8) | mix(0);
        }
    }
    out
}

/// Red recording dot in the lower left corner, with a dark ring so it stands out on the logo and any taskbar.
pub fn add_rec_dot(pixels: &mut [u32], size: u32) {
    let s = size as f32;
    let (cx, cy, r, ring) = (s * 0.24, s * 0.76, s * 0.2, s * 0.07);
    const SS: u32 = 4;
    for py in 0..size {
        for px in 0..size {
            let (mut red, mut dark) = (0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = px as f32 + (sx as f32 + 0.5) / SS as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SS as f32;
                    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
                    if d <= r {
                        red += 1;
                    } else if d <= r + ring {
                        dark += 1;
                    }
                }
            }
            if red + dark == 0 {
                continue;
            }
            let total = (SS * SS) as f32;
            let old = pixels[(py * size + px) as usize];
            let cover = (red + dark) as f32 / total;
            let channel = |shift: u32| -> u32 {
                let o = ((old >> shift) & 0xff) as f32;
                let paint = (((REC >> shift) & 0xff) as f32 * red as f32 + ((BG >> shift) & 0xff) as f32 * dark as f32) / (red + dark) as f32;
                (o * (1.0 - cover) + paint * cover).round() as u32
            };
            let a = (((old >> 24) as f32) * (1.0 - cover) + 255.0 * cover).round() as u32;
            pixels[(py * size + px) as usize] = (a << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0);
        }
    }
}

/// Recording dot: the window's `--danger`.
const REC: u32 = 0xFF647C;

pub fn make_icon(size: u32, dot_rgb: u32, recording: bool) -> HICON {
    let mut pixels = render(size, dot_rgb);
    if recording {
        add_rec_dot(&mut pixels, size);
    }
    // SAFETY: zeros are a valid BITMAPINFO. `CreateDIBSection` gives `size * size` pixels of four bytes, as many as
    // `pixels` has. The bitmaps are deleted once, the icon has its own copy.
    unsafe {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color = CreateDIBSection(std::ptr::null_mut(), &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if color.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, std::ptr::null());
        let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_path_flattens_and_fills() {
        let poly = flatten(LOGO);
        assert!(poly.len() > 100);
        // Left lobe of the logo is filled, the inner cut-out near the dot is not.
        assert!(inside(&poly, 10.0, 42.5));
        assert!(!inside(&poly, 84.0, 5.0));
        let px = render(32, 0xF2EA00);
        assert_eq!(px.len(), 32 * 32);
        // Corner is transparent, center has full alpha.
        assert_eq!(px[0] >> 24, 0);
        assert_eq!(px[16 * 32 + 16] >> 24, 255);
    }
}
