//! PNG output: single pictures, contact sheets and enlarged crops.

use std::path::Path;

use crate::scene::{H, Rgb, W, enc};

pub type Picture = Vec<[u8; 3]>;

pub fn picture(linear: &[Rgb]) -> Picture {
    linear.iter().map(|&c| enc(c).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect()
}

/// A coverage as a grey picture: the value shown is the coverage itself.
pub fn matte(alpha: impl Iterator<Item = f32>) -> Picture {
    alpha.map(|a| [(a.clamp(0.0, 1.0) * 255.0).round() as u8; 3]).collect()
}

fn write(path: &Path, w: usize, h: usize, px: &[[u8; 3]]) {
    let flat: Vec<u8> = px.iter().flatten().copied().collect();
    if let Err(e) = image::save_buffer(path, &flat, w as u32, h as u32, image::ExtendedColorType::Rgb8) {
        eprintln!("cannot write {}: {e}", path.display());
    }
}

pub fn save(path: &Path, p: &Picture) {
    write(path, W, H, p);
}

/// Rows of pictures, a red line between them.
pub fn sheet(path: &Path, rows: &[Vec<Picture>]) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let (sw, sh) = (cols * (W + 4), rows.len() * (H + 4));
    let mut px = vec![[200u8, 0, 0]; sw * sh];
    for (r, row) in rows.iter().enumerate() {
        for (c, p) in row.iter().enumerate() {
            for y in 0..H {
                let at = (r * (H + 4) + y) * sw + c * (W + 4);
                px[at..at + W].copy_from_slice(&p[y * W..(y + 1) * W]);
            }
        }
    }
    write(path, sw, sh, &px);
}

/// The same 80x60 window of each picture, six times larger, side by side.
pub fn crops(path: &Path, (x0, y0): (usize, usize), pictures: &[Picture]) {
    const CW: usize = 80;
    const CH: usize = 60;
    const Z: usize = 6;
    let sw = pictures.len() * (CW * Z + 4);
    let mut px = vec![[200u8, 0, 0]; sw * CH * Z];
    for (c, p) in pictures.iter().enumerate() {
        for y in 0..CH * Z {
            for x in 0..CW * Z {
                px[y * sw + c * (CW * Z + 4) + x] = p[(y0 + y / Z) * W + x0 + x / Z];
            }
        }
    }
    write(path, sw, CH * Z, &px);
}

/// The window where `got` is furthest from `truth`.
pub fn worst_window(truth: &Picture, got: &Picture) -> (usize, usize) {
    let mut best = (0u64, (0, 0));
    for y0 in (0..=H - 60).step_by(20) {
        for x0 in (0..=W - 80).step_by(20) {
            let sum: u64 = (y0..y0 + 60)
                .flat_map(|y| (x0..x0 + 80).map(move |x| y * W + x))
                .map(|i| (0..3).map(|k| u64::from(truth[i][k].abs_diff(got[i][k]))).sum::<u64>())
                .sum();
            if sum > best.0 {
                best = (sum, (x0, y0));
            }
        }
    }
    best.1
}
