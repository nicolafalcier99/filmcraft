//! Generated scenes with a known answer: a foreground's true colour and true coverage over a
//! backing, mixed with the "over" operator in linear light.

use filmcraft_color::{linear_to_srgb, srgb_to_linear};
use rayon::prelude::*;

pub const W: usize = 640;
pub const H: usize = 360;

pub type Rgb = [f32; 3];

/// How a scene's picture reaches the key.
#[derive(Clone, Copy, PartialEq)]
pub enum Store {
    /// 8-bit R'G'B', as a graphic or a still.
    Rgb,
    /// 8-bit Y'CbCr with chroma at every pixel.
    Yuv444,
    /// 8-bit 4:2:0, decoded as the app decodes it (each chroma sample repeated over 2x2).
    Yuv420,
    /// The same 4:2:0 planes with chroma interpolated between the samples before the decode.
    Yuv420Smooth,
    /// 4:2:0 with sensor noise and block transform compression.
    Camera,
    /// The camera's planes, its chroma interpolated before the decode.
    CameraSmooth,
}

pub struct Scene {
    pub name: &'static str,
    pub store: Store,
    /// Straight (not premultiplied) linear colour of the foreground.
    pub fg: Vec<Rgb>,
    /// True coverage.
    pub alpha: Vec<f32>,
    /// Linear colour of the backing, per pixel.
    pub bg: Vec<Rgb>,
    /// The linear picture as shot where it is not `fg` over `bg` in linear light: blended in the
    /// encoded picture, or with the screen's light on the subject.
    pub shot: Option<Vec<Rgb>>,
}

impl Scene {
    /// The picture as shot, linear.
    pub fn composite(&self) -> Vec<Rgb> {
        self.shot.clone().unwrap_or_else(|| over(&self.fg, &self.alpha, &self.bg))
    }
}

pub fn over(fg: &[Rgb], alpha: &[f32], bg: &[Rgb]) -> Vec<Rgb> {
    fg.iter().zip(alpha).zip(bg).map(|((f, &a), b)| std::array::from_fn(|k| f[k] * a + b[k] * (1.0 - a))).collect()
}

pub fn lin(c: Rgb) -> Rgb {
    c.map(srgb_to_linear)
}
pub fn enc(c: Rgb) -> Rgb {
    c.map(|v| linear_to_srgb(v.max(0.0)))
}

pub fn hash(x: u64, y: u64, z: u64) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ y.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ z.wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h & 0xFF_FFFF) as f32 / 16_777_216.0
}

pub fn value_noise(x: f32, y: f32, cell: f32, seed: u64) -> f32 {
    let (fx, fy) = (x / cell, y / cell);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let s = |dx: f32, dy: f32| hash((x0 + dx) as u64, (y0 + dy) as u64, seed);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let top = s(0.0, 0.0) + (s(1.0, 0.0) - s(0.0, 0.0)) * sx;
    let bot = s(0.0, 1.0) + (s(1.0, 1.0) - s(0.0, 1.0)) * sx;
    top + (bot - top) * sy
}

/// Signed distance shapes: negative inside.
#[derive(Clone, Copy)]
pub enum Shape {
    Ellipse(f32, f32, f32, f32),
    Rect(f32, f32, f32, f32),
    Line(f32, f32, f32, f32, f32),
}

impl Shape {
    pub fn dist(self, x: f32, y: f32) -> f32 {
        match self {
            Shape::Ellipse(cx, cy, rx, ry) => {
                let (dx, dy) = ((x - cx) / rx, (y - cy) / ry);
                ((dx * dx + dy * dy).sqrt() - 1.0) * rx.min(ry)
            }
            Shape::Rect(x0, y0, x1, y1) => {
                let dx = (x0 - x).max(x - x1);
                let dy = (y0 - y).max(y - y1);
                dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0)
            }
            Shape::Line(ax, ay, bx, by, width) => {
                let (vx, vy) = (bx - ax, by - ay);
                let t = (((x - ax) * vx + (y - ay) * vy) / (vx * vx + vy * vy).max(1e-6)).clamp(0.0, 1.0);
                (x - ax - vx * t).hypot(y - ay - vy * t) - width * 0.5
            }
        }
    }
}

/// A painted layer: shape, encoded colour, width of its soft edge in pixels (0 = hard, only
/// anti-aliased) and opacity.
#[derive(Clone, Copy)]
pub struct Paint {
    pub shape: Shape,
    color: Rgb,
    soft: f32,
    opacity: f32,
}

pub fn paint(shape: Shape, color: Rgb, soft: f32) -> Paint {
    Paint { shape, color, soft, opacity: 1.0 }
}

/// Coverage of one paint at a point.
fn cover(p: &Paint, x: f32, y: f32) -> f32 {
    let d = p.shape.dist(x, y);
    let a = if p.soft > 0.0 {
        let t = (0.5 - d / p.soft).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    } else if d > 1.0 {
        0.0
    } else if d < -1.0 {
        1.0
    } else {
        // 4x4 supersampling of the pixel square
        let mut n = 0;
        for j in 0..4 {
            for i in 0..4 {
                n += u32::from(p.shape.dist(x - 0.375 + i as f32 * 0.25, y - 0.375 + j as f32 * 0.25) <= 0.0);
            }
        }
        n as f32 / 16.0
    };
    a * p.opacity
}

/// Paint the list in order; returns premultiplied linear colour and coverage.
fn at(paints: &[Paint], x: f32, y: f32) -> (Rgb, f32) {
    let (mut c, mut a) = ([0.0f32; 3], 0.0f32);
    for p in paints {
        let s = cover(p, x, y);
        if s <= 0.0 {
            continue;
        }
        let l = lin(p.color);
        c = std::array::from_fn(|k| l[k] * s + c[k] * (1.0 - s));
        a = s + a * (1.0 - s);
    }
    (c, a)
}

fn raster(f: impl Fn(f32, f32) -> (Rgb, f32) + Sync) -> (Vec<Rgb>, Vec<f32>) {
    let px: Vec<(Rgb, f32)> = (0..W * H).into_par_iter().map(|i| f((i % W) as f32 + 0.5, (i / W) as f32 + 0.5)).collect();
    let fg = px.iter().map(|&(c, a)| if a > 1e-5 { c.map(|v| v / a) } else { [0.0; 3] }).collect();
    (fg, px.into_iter().map(|p| p.1).collect())
}

pub const SKIN: Rgb = [0.80, 0.60, 0.48];
const DARK: Rgb = [0.10, 0.10, 0.13];
const LIGHT: Rgb = [0.91, 0.90, 0.87];
const GREY: Rgb = [0.50, 0.50, 0.50];
pub const GREEN: Rgb = [0.18, 0.66, 0.27];
pub const BLUE: Rgb = [0.10, 0.27, 0.70];

pub fn people() -> Vec<Paint> {
    vec![
        // dark clothes, hard edge
        paint(Shape::Rect(60.0, 190.0, 220.0, 380.0), DARK, 0.0),
        paint(Shape::Ellipse(140.0, 130.0, 55.0, 70.0), SKIN, 0.0),
        // light clothes, soft edge
        paint(Shape::Rect(270.0, 200.0, 420.0, 380.0), LIGHT, 14.0),
        paint(Shape::Ellipse(345.0, 135.0, 52.0, 68.0), SKIN, 10.0),
        // grey
        paint(Shape::Ellipse(530.0, 120.0, 65.0, 65.0), GREY, 0.0),
        paint(Shape::Rect(470.0, 230.0, 600.0, 330.0), GREY, 6.0),
    ]
}

pub fn flat(c: Rgb) -> Vec<Rgb> {
    vec![lin(c); W * H]
}

/// A badly lit screen: falls off to one side, darkens at the corners, and carries a soft shadow.
pub fn uneven(c: Rgb) -> Vec<Rgb> {
    let l = lin(c);
    (0..W * H)
        .map(|i| {
            let (x, y) = ((i % W) as f32, (i / W) as f32);
            let side = 1.25 - 0.75 * x / W as f32;
            let r = ((x / W as f32 - 0.5).powi(2) + (y / H as f32 - 0.5).powi(2)).sqrt();
            let vignette = 1.0 - 0.6 * (r - 0.25).max(0.0);
            let d = Shape::Ellipse(230.0, 170.0, 90.0, 140.0).dist(x, y);
            let shadow = 1.0 - 0.5 * (0.5 - d / 60.0).clamp(0.0, 1.0);
            let k = side * vignette * shadow * (0.96 + 0.08 * value_noise(x, y, 46.0, 7));
            l.map(|v| v * k)
        })
        .collect()
}

fn scene(name: &'static str, store: Store, fg_alpha: (Vec<Rgb>, Vec<f32>), bg: Vec<Rgb>) -> Scene {
    Scene { name, store, fg: fg_alpha.0, alpha: fg_alpha.1, bg, shot: None }
}

pub fn painted(paints: &[Paint]) -> (Vec<Rgb>, Vec<f32>) {
    raster(|x, y| at(paints, x, y))
}

pub fn hair() -> (Vec<Rgb>, Vec<f32>) {
    let mut p = vec![paint(Shape::Ellipse(200.0, 210.0, 70.0, 90.0), SKIN, 0.0), paint(Shape::Ellipse(455.0, 210.0, 70.0, 90.0), SKIN, 0.0)];
    for (head, color) in [(200.0f32, [0.22, 0.14, 0.08]), (455.0f32, [0.80, 0.66, 0.40])] {
        for s in 0..90u64 {
            let ang = std::f32::consts::PI * (1.0 + s as f32 / 89.0);
            let (mut x, mut y) = (head + ang.cos() * 66.0, 200.0 + ang.sin() * 82.0);
            let width = 0.5 + 1.8 * hash(s, 1, head as u64);
            let mut dir = ang + (hash(s, 2, 3) - 0.5) * 0.8;
            for k in 0..6u64 {
                dir += (hash(s, k, 11) - 0.5) * 0.5;
                let len = 8.0 + 10.0 * hash(s, k, 12);
                let (nx, ny) = (x + dir.cos() * len, y + dir.sin() * len);
                p.push(paint(Shape::Line(x, y, nx, ny, width), color, 0.0));
                (x, y) = (nx, ny);
            }
        }
        p.push(paint(Shape::Ellipse(head, 150.0, 66.0, 36.0), color, 3.0));
    }
    painted(&p)
}

/// The people, each smeared by 48 px of sideways travel while the shutter is open.
pub fn motion() -> (Vec<Rgb>, Vec<f32>) {
    let p = people();
    raster(|x, y| {
        let (mut c, mut a) = ([0.0f32; 3], 0.0f32);
        const N: usize = 24;
        for i in 0..N {
            let (ci, ai) = at(&p, x + 48.0 * ((i as f32 + 0.5) / N as f32 - 0.5), y);
            c = std::array::from_fn(|k| c[k] + ci[k] / N as f32);
            a += ai / N as f32;
        }
        (c, a)
    })
}

/// A pane of tinted glass, a drifting smoke and a solid post for reference.
pub fn glass() -> (Vec<Rgb>, Vec<f32>) {
    raster(|x, y| {
        let mut p = vec![
            Paint { shape: Shape::Rect(50.0, 60.0, 130.0, 300.0), color: [0.80, 0.88, 0.95], soft: 0.0, opacity: 0.2 },
            Paint { shape: Shape::Rect(130.0, 60.0, 210.0, 300.0), color: [0.80, 0.88, 0.95], soft: 0.0, opacity: 0.45 },
            Paint { shape: Shape::Rect(210.0, 60.0, 290.0, 300.0), color: [0.80, 0.88, 0.95], soft: 0.0, opacity: 0.7 },
            paint(Shape::Rect(560.0, 40.0, 600.0, 340.0), DARK, 0.0),
        ];
        let n = 0.65 * value_noise(x, y, 40.0, 3) + 0.35 * value_noise(x, y, 14.0, 4);
        let fall = (0.5 - Shape::Ellipse(430.0, 180.0, 100.0, 140.0).dist(x, y) / 80.0).clamp(0.0, 1.0);
        p.push(Paint {
            shape: Shape::Rect(0.0, 0.0, W as f32, H as f32),
            color: [0.74, 0.74, 0.76],
            soft: 0.0,
            opacity: (n * 1.2 - 0.15).clamp(0.0, 0.85) * fall,
        });
        at(&p, x, y)
    })
}

/// Clothes with green or blue in them.
pub fn greens() -> Vec<Paint> {
    vec![
        paint(Shape::Ellipse(110.0, 100.0, 45.0, 55.0), SKIN, 0.0),
        // olive, teal, mint, forest green
        paint(Shape::Rect(50.0, 165.0, 170.0, 340.0), [0.42, 0.50, 0.24], 0.0),
        paint(Shape::Rect(200.0, 60.0, 290.0, 340.0), [0.05, 0.50, 0.50], 0.0),
        paint(Shape::Rect(310.0, 60.0, 400.0, 340.0), [0.68, 0.90, 0.74], 4.0),
        paint(Shape::Rect(420.0, 60.0, 500.0, 340.0), [0.10, 0.30, 0.16], 0.0),
        // jeans blue and navy
        paint(Shape::Rect(520.0, 60.0, 610.0, 200.0), [0.25, 0.38, 0.58], 0.0),
        paint(Shape::Rect(520.0, 210.0, 610.0, 340.0), [0.08, 0.10, 0.28], 0.0),
    ]
}

/// "KEY" in block capitals at three sizes, a thin rule, a soft ellipse and a bar with a faint halo.
fn lettering(color: Rgb) -> Vec<Paint> {
    let mut strokes: Vec<[f32; 5]> = Vec::new();
    let mut glyph = |ox: f32, oy: f32, s: f32, width: f32, segs: &[[f32; 4]]| {
        for g in segs {
            strokes.push([ox + g[0] * s, oy + g[1] * s, ox + g[2] * s, oy + g[3] * s, width]);
        }
    };
    let k = [[0.0, 0.0, 0.0, 2.0], [0.0, 1.0, 1.0, 0.0], [0.0, 1.0, 1.0, 2.0]];
    let e = [[0.0, 0.0, 0.0, 2.0], [0.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.8, 1.0], [0.0, 2.0, 1.0, 2.0]];
    let y = [[0.0, 0.0, 0.5, 1.0], [1.0, 0.0, 0.5, 1.0], [0.5, 1.0, 0.5, 2.0]];
    for (ox, s, w) in [(80.0, 60.0, 18.0), (350.0, 24.0, 5.0), (470.0, 12.0, 1.5)] {
        glyph(ox, 60.0, s, w, &k);
        glyph(ox + s * 1.5, 60.0, s, w, &e);
        glyph(ox + s * 3.0, 60.0, s, w, &y);
    }
    let mut p: Vec<Paint> = strokes.iter().map(|g| paint(Shape::Line(g[0], g[1], g[2], g[3], g[4]), color, 0.0)).collect();
    p.push(paint(Shape::Rect(80.0, 225.0, 560.0, 226.0), color, 0.0));
    p.push(paint(Shape::Ellipse(200.0, 290.0, 90.0, 35.0), color, 24.0));
    // a glow: a wide, faint, soft halo around a bar
    p.push(Paint { shape: Shape::Rect(380.0, 282.0, 540.0, 298.0), color, soft: 60.0, opacity: 0.55 });
    p.push(paint(Shape::Rect(390.0, 286.0, 530.0, 294.0), color, 2.0));
    p
}

fn logo() -> Vec<Paint> {
    let red = [0.82, 0.16, 0.12];
    let teal = [0.05, 0.45, 0.55];
    let mut p = vec![paint(Shape::Ellipse(180.0, 180.0, 100.0, 100.0), red, 0.0)];
    p.push(paint(Shape::Ellipse(180.0, 180.0, 58.0, 58.0), teal, 0.0));
    for i in 0..6 {
        let y = 70.0 + 26.0 * i as f32;
        p.push(paint(Shape::Line(320.0, y, 600.0, y + 14.0, 0.7 + 0.5 * i as f32), teal, 0.0));
    }
    p.push(paint(Shape::Ellipse(400.0, 280.0, 60.0, 35.0), red, 18.0));
    p.push(paint(Shape::Rect(500.0, 250.0, 590.0, 320.0), [0.55, 0.35, 0.75], 0.0));
    p
}

pub fn scenes() -> Vec<Scene> {
    use Store::{Camera, Rgb as Still, Yuv420, Yuv420Smooth, Yuv444};
    let white: Rgb = [1.0; 3];
    let black: Rgb = [0.0; 3];
    vec![
        scene("a_edges", Yuv444, painted(&people()), flat(GREEN)),
        scene("a420_edges", Yuv420, painted(&people()), flat(GREEN)),
        scene("a420s_edges", Yuv420Smooth, painted(&people()), flat(GREEN)),
        scene("b_hair", Yuv444, hair(), flat(GREEN)),
        scene("b420_hair", Yuv420, hair(), flat(GREEN)),
        scene("b420s_hair", Yuv420Smooth, hair(), flat(GREEN)),
        scene("c_motion", Yuv444, motion(), flat(GREEN)),
        scene("d_glass", Yuv444, glass(), flat(GREEN)),
        scene("e_uneven", Yuv444, painted(&people()), uneven(GREEN)),
        scene("f_blue", Yuv444, painted(&people()), flat(BLUE)),
        scene("g_greens", Yuv444, painted(&greens()), flat(GREEN)),
        scene("ha_noisy_edges", Camera, painted(&people()), flat(GREEN)),
        scene("hb_noisy_hair", Camera, hair(), flat(GREEN)),
        scene("he_noisy_uneven", Camera, painted(&people()), uneven(GREEN)),
        scene("i_white_on_black", Still, painted(&lettering(white)), flat(black)),
        scene("i_black_on_white", Still, painted(&lettering(black)), flat(white)),
        scene("j_logo_white", Still, painted(&logo()), flat(white)),
        scene("j_logo_black", Still, painted(&logo()), flat(black)),
        scene("j_logo_yellow", Still, painted(&logo()), flat([0.95, 0.80, 0.20])),
        scene(
            "k_flat_colour",
            Still,
            painted(&[
                paint(Shape::Ellipse(320.0, 180.0, 130.0, 110.0), [0.95, 0.55, 0.15], 16.0),
                paint(Shape::Rect(60.0, 60.0, 150.0, 300.0), [0.92, 0.92, 0.90], 0.0),
            ]),
            flat([0.16, 0.36, 0.82]),
        ),
    ]
}

/// A busy backing to judge a result on: sky to ground, out of focus lights and texture.
pub fn photo() -> Vec<Rgb> {
    (0..W * H)
        .map(|i| {
            let (x, y) = ((i % W) as f32, (i / W) as f32);
            let t = y / H as f32;
            let sky = [0.55 + 0.35 * t, 0.62 + 0.15 * t, 0.85 - 0.25 * t];
            let ground = [0.35, 0.26, 0.20];
            let m = ((t - 0.62 - 0.08 * value_noise(x, y, 70.0, 1)) * 25.0).clamp(0.0, 1.0);
            let mut c: Rgb = std::array::from_fn(|k| sky[k] + (ground[k] - sky[k]) * m);
            for l in 0..14u64 {
                let (cx, cy) = (hash(l, 1, 5) * W as f32, hash(l, 2, 5) * H as f32);
                let s = (0.5 - ((x - cx).hypot(y - cy) - 8.0 - 30.0 * hash(l, 3, 5)) / 16.0).clamp(0.0, 1.0) * 0.6;
                let lc = [1.0, 0.55 + 0.4 * hash(l, 4, 5), 0.3 + 0.6 * hash(l, 5, 5)];
                c = std::array::from_fn(|k| c[k] + (lc[k] - c[k]) * s);
            }
            let n = (value_noise(x, y, 6.0, 9) - 0.5) * 0.12;
            lin(c.map(|v| (v + n).clamp(0.0, 1.0)))
        })
        .collect()
}
