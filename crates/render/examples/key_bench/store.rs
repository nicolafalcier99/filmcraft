//! From the true linear picture to the planes a camera or a graphic would hold, and through the
//! app's own decode to the image an effect is given.

use std::sync::Arc;

use filmcraft_color::{ColorInfo, Matrix, rgb_to_ycbcr};
use filmcraft_frame::{Chroma, PixelData, VideoFrame};
use filmcraft_render::Image;
use filmcraft_time::Tick;

use crate::scene::{H, Rgb, Store, W, enc, hash};

fn frame(w: usize, h: usize, data: PixelData) -> VideoFrame {
    VideoFrame { width: w as u32, height: h as u32, data, color: ColorInfo::REC709, par: (1, 1), pts: Tick::ZERO }
}

/// Normal noise of standard deviation 1.
fn gauss(i: usize, plane: u64) -> f32 {
    let a = hash(i as u64, plane, 101).max(1e-6);
    let b = hash(i as u64, plane, 202);
    (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
}

/// 8x8 transform coding: cosine transform, quantise with a step that grows with frequency, back.
fn blocks(p: &mut [f32], w: usize, step: f32) {
    let basis: Vec<f32> = (0..64)
        .map(|i| {
            let (u, x) = (i / 8, i % 8);
            let c = if u == 0 { (1.0f32 / 8.0).sqrt() } else { 0.5 };
            c * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos()
        })
        .collect();
    let h = p.len() / w;
    for by in (0..h / 8 * 8).step_by(8) {
        for bx in (0..w / 8 * 8).step_by(8) {
            let mut coef = [0.0f32; 64];
            for (i, c) in coef.iter_mut().enumerate() {
                let (u, v) = (i % 8, i / 8);
                let mut s = 0.0;
                for y in 0..8 {
                    for x in 0..8 {
                        s += p[(by + y) * w + bx + x] * basis[u * 8 + x] * basis[v * 8 + y];
                    }
                }
                let q = step * (1.0 + 0.6 * (u + v) as f32);
                *c = (s / q).round() * q;
            }
            for y in 0..8 {
                for x in 0..8 {
                    p[(by + y) * w + bx + x] = (0..64).map(|i| coef[i] * basis[(i % 8) * 8 + x] * basis[(i / 8) * 8 + y]).sum();
                }
            }
        }
    }
}

fn halve(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    let (cw, ch) = (w / 2, h / 2);
    (0..cw * ch)
        .map(|i| {
            let (x, y) = (i % cw * 2, i / cw * 2);
            (p[y * w + x] + p[y * w + x + 1] + p[(y + 1) * w + x] + p[(y + 1) * w + x + 1]) / 4.0
        })
        .collect()
}

/// 4:2:0 chroma back to every pixel, linear between sample centres, as 16-bit codes.
fn interpolate(p: &[u8], w: usize, h: usize) -> Vec<u16> {
    let (cw, ch) = (w / 2, h / 2);
    (0..w * h)
        .map(|i| {
            let tap = |v: usize, n: usize| {
                let q = ((v as f32 + 0.5) / 2.0 - 0.5).max(0.0);
                (q as usize, (q as usize + 1).min(n - 1), q.fract())
            };
            let (x0, x1, tx) = tap(i % w, cw);
            let (y0, y1, ty) = tap(i / w, ch);
            let at = |x: usize, y: usize| f32::from(p[y * cw + x]);
            let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
            let bot = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
            ((top + (bot - top) * ty) * 256.0).round() as u16
        })
        .collect()
}

fn codes(p: &[f32]) -> Vec<u8> {
    p.iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect()
}

pub fn store(linear: &[Rgb], how: Store) -> VideoFrame {
    store_sized(linear, W, H, how)
}

pub fn store_sized(linear: &[Rgb], w: usize, h: usize, how: Store) -> VideoFrame {
    if how == Store::Rgb {
        let data: Vec<u8> = linear
            .iter()
            .flat_map(|&c| {
                let e = enc(c).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                [e[0], e[1], e[2], 255]
            })
            .collect();
        return frame(w, h, PixelData::Rgba8(Arc::new(data)));
    }
    let ycc: Vec<[f32; 3]> = linear
        .iter()
        .map(|&c| {
            let e = enc(c).map(|v| v.clamp(0.0, 1.0));
            rgb_to_ycbcr(e[0], e[1], e[2], Matrix::Bt709)
        })
        .collect();
    let mut y: Vec<f32> = ycc.iter().map(|p| 16.0 + 219.0 * p[0]).collect();
    let mut u: Vec<f32> = ycc.iter().map(|p| 128.0 + 224.0 * p[1]).collect();
    let mut v: Vec<f32> = ycc.iter().map(|p| 128.0 + 224.0 * p[2]).collect();
    let camera = how == Store::Camera;
    if camera {
        for (plane, (p, sigma)) in [(&mut y, 2.0), (&mut u, 2.5), (&mut v, 2.5)].into_iter().enumerate() {
            for (i, c) in p.iter_mut().enumerate() {
                *c += gauss(i, plane as u64) * sigma;
            }
        }
    }
    let chroma = if how == Store::Yuv444 { Chroma::C444 } else { Chroma::C420 };
    let cw = if chroma == Chroma::C420 {
        (u, v) = (halve(&u, w, h), halve(&v, w, h));
        w / 2
    } else {
        w
    };
    if camera {
        blocks(&mut y, w, 4.0);
        blocks(&mut u, cw, 5.0);
        blocks(&mut v, cw, 5.0);
    }
    let (y, u, v) = (codes(&y), codes(&u), codes(&v));
    if how == Store::Yuv420Smooth {
        let wide: Vec<u16> = y.iter().map(|&c| u16::from(c) * 256).collect();
        let planes = [Arc::new(wide), Arc::new(interpolate(&u, w, h)), Arc::new(interpolate(&v, w, h))];
        return frame(w, h, PixelData::Yuv16 { planes, chroma: Chroma::C444, bits: 16, alpha: None });
    }
    frame(w, h, PixelData::Yuv8 { planes: [Arc::new(y), Arc::new(u), Arc::new(v)], chroma, alpha: None })
}

/// The image the app's effects get from this frame.
pub fn decode(f: &VideoFrame) -> Image {
    Image { w: f.width as usize, h: f.height as usize, px: f.to_linear_f32() }
}
