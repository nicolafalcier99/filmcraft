//! Errors of a keyed picture against the known answer. Matte errors are in percent of full
//! coverage; colour and picture errors in 8-bit steps of the encoded picture (mean of R, G, B).

use filmcraft_render::Image;

use crate::scene::{H, Rgb, Scene, W, enc, lin, over};

pub const EDGE: usize = 0;
pub const INSIDE: usize = 1;
pub const OUTSIDE: usize = 2;
pub const REGIONS: [&str; 3] = ["edge", "inside", "outside"];

pub struct Truth {
    pub region: Vec<usize>,
    pub grey: Vec<Rgb>,
    pub white: Vec<Rgb>,
    pub photo: Vec<Rgb>,
    pub backings: [Vec<Rgb>; 3],
}

impl Truth {
    pub fn new(s: &Scene, photo: &[Rgb]) -> Self {
        let partial: Vec<bool> = s.alpha.iter().map(|&a| a > 0.02 && a < 0.98).collect();
        let region = (0..W * H)
            .map(|i| {
                let (x, y) = ((i % W) as isize, (i / W) as isize);
                let solid = s.alpha[i] >= 0.5;
                // within 3 px of a partly covered pixel or of the other side
                let near = (-3..=3).any(|dy| {
                    (-3..=3).any(|dx| {
                        let (u, v) = (x + dx, y + dy);
                        u >= 0 && v >= 0 && u < W as isize && v < H as isize && {
                            let j = v as usize * W + u as usize;
                            partial[j] || (s.alpha[j] >= 0.5) != solid
                        }
                    })
                });
                if near {
                    EDGE
                } else if solid {
                    INSIDE
                } else {
                    OUTSIDE
                }
            })
            .collect();
        let backings = [vec![lin([0.5; 3]); W * H], vec![lin([1.0; 3]); W * H], photo.to_vec()];
        let [grey, white, photo] = [0, 1, 2].map(|i| over(&s.fg, &s.alpha, &backings[i]));
        Self { region, grey, white, photo, backings }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Stat {
    pub mean: f32,
    /// Mean of the worst 1 % of pixels.
    pub worst: f32,
}

fn stat(mut v: Vec<f32>) -> Stat {
    if v.is_empty() {
        return Stat::default();
    }
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let n = (v.len() / 100).max(1);
    let at = v.len() - n;
    v.select_nth_unstable_by(at, f32::total_cmp);
    let worst = v[at..].iter().sum::<f32>() / n as f32;
    Stat { mean, worst }
}

pub struct Report {
    pub matte: [Stat; 3],
    /// Colour of what stays, on the edge and inside.
    pub colour: [Stat; 2],
    /// Finished picture over grey, white, photo, whole frame.
    pub picture: [Stat; 3],
    /// Finished picture over grey, by region.
    pub grey: [Stat; 3],
}

/// The straight picture a key's output leaves over a backing.
pub fn finish(out: &Image, backing: &[Rgb]) -> Vec<Rgb> {
    out.px.as_chunks::<4>().0.iter().zip(backing).map(|(p, b)| std::array::from_fn(|k| p[k] + b[k] * (1.0 - p[3]))).collect()
}

fn diff(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (enc(a).map(|v| v.min(1.0)), enc(b).map(|v| v.min(1.0)));
    ((a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()) * 255.0 / 3.0
}

fn by_region(t: &Truth, value: impl Fn(usize) -> f32) -> [Stat; 3] {
    let mut v: [Vec<f32>; 3] = Default::default();
    for (i, &r) in t.region.iter().enumerate() {
        v[r].push(value(i));
    }
    v.map(stat)
}

/// What the search minimises: the picture error over grey and over the photo, the three regions
/// weighted alike (so a large clean backing does not hide a bad edge).
pub fn score(out: &Image, t: &Truth) -> f32 {
    let mut sum = [0.0f64; 3];
    let mut n = [0u32; 3];
    for (i, p) in out.px.as_chunks::<4>().0.iter().enumerate() {
        let r = t.region[i];
        for (backing, truth) in [(&t.backings[0], &t.grey), (&t.backings[2], &t.photo)] {
            let got = std::array::from_fn(|k| p[k] + backing[i][k] * (1.0 - p[3]));
            sum[r] += f64::from(diff(got, truth[i]));
            n[r] += 1;
        }
    }
    (0..3).map(|r| (sum[r] / f64::from(n[r].max(1))) as f32).sum::<f32>() / 3.0
}

pub fn report(out: &Image, s: &Scene, t: &Truth) -> Report {
    let px = out.px.as_chunks::<4>().0;
    let matte = by_region(t, |i| (px[i][3] - s.alpha[i]).abs() * 100.0);
    let mut colour: [Vec<f32>; 2] = Default::default();
    for (i, p) in px.iter().enumerate() {
        // where the foreground is at least half there and the key left something to see
        if s.alpha[i] >= 0.5 && p[3] > 0.05 && t.region[i] != OUTSIDE {
            colour[t.region[i]].push(diff([p[0] / p[3], p[1] / p[3], p[2] / p[3]], s.fg[i]));
        }
    }
    let picture = [(0, &t.grey), (1, &t.white), (2, &t.photo)].map(|(b, truth)| {
        let got = finish(out, &t.backings[b]);
        stat(got.iter().zip(truth).map(|(&a, &b)| diff(a, b)).collect())
    });
    let got = finish(out, &t.backings[0]);
    let grey = by_region(t, |i| diff(got[i], t.grey[i]));
    Report { matte, colour: colour.map(stat), picture, grey }
}
