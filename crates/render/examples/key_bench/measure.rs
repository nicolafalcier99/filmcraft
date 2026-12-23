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
    pub dark: Vec<Rgb>,
    pub white: Vec<Rgb>,
    pub photo: Vec<Rgb>,
    pub black: Vec<Rgb>,
    pub backings: [Vec<Rgb>; 4],
}

/// Where each backing sits in [`Truth::backings`].
pub const DARK: usize = 0;
pub const WHITE: usize = 1;
pub const PHOTO: usize = 2;
pub const BLACK: usize = 3;

/// The dark blue a result is judged over: a grey one over grey would hide a hole.
pub const DARK_BLUE: Rgb = [0.15, 0.17, 0.22];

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
        let flat = |c: Rgb| vec![lin(c); W * H];
        let backings = [flat(DARK_BLUE), flat([1.0; 3]), photo.to_vec(), flat([0.0; 3])];
        let [dark, white, photo, black] = [DARK, WHITE, PHOTO, BLACK].map(|i| over(&s.fg, &s.alpha, &backings[i]));
        Self { region, dark, white, photo, black, backings }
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
    /// Finished picture over dark blue, white, photo and black, whole frame.
    pub picture: [Stat; 4],
    /// Finished picture over dark blue, by region.
    pub dark: [Stat; 3],
    /// Matte error on the partly covered pixels alone.
    pub partial: f32,
}

/// The straight picture a key's output leaves over a backing.
pub fn finish(out: &Image, backing: &[Rgb]) -> Vec<Rgb> {
    out.px.as_chunks::<4>().0.iter().zip(backing).map(|(p, b)| std::array::from_fn(|k| p[k] + b[k] * (1.0 - p[3]))).collect()
}

pub fn diff(a: Rgb, b: Rgb) -> f32 {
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

/// What the search minimises: the picture error over dark blue and over the photo, the three regions
/// weighted alike (so a large clean backing does not hide a bad edge).
pub fn score(out: &Image, t: &Truth) -> f32 {
    let mut sum = [0.0f64; 3];
    let mut n = [0u32; 3];
    for (i, p) in out.px.as_chunks::<4>().0.iter().enumerate() {
        let r = t.region[i];
        for (backing, truth) in [(&t.backings[DARK], &t.dark), (&t.backings[PHOTO], &t.photo)] {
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
    let picture = [(DARK, &t.dark), (WHITE, &t.white), (PHOTO, &t.photo), (BLACK, &t.black)].map(|(b, truth)| {
        let got = finish(out, &t.backings[b]);
        stat(got.iter().zip(truth).map(|(&a, &b)| diff(a, b)).collect())
    });
    let got = finish(out, &t.backings[DARK]);
    let dark = by_region(t, |i| diff(got[i], t.dark[i]));
    let part: Vec<f32> = px.iter().zip(&s.alpha).filter(|&(_, &a)| a > 0.02 && a < 0.98).map(|(p, &a)| (p[3] - a).abs() * 100.0).collect();
    Report { matte, colour: colour.map(stat), picture, dark, partial: stat(part).mean }
}

/// Picture error over white, dark blue and the photo: on the edge, and on the rest.
pub fn edge_and_rest(out: &Image, t: &Truth) -> [f32; 2] {
    let (mut sum, mut n) = ([0.0f64; 2], [0u32; 2]);
    for (b, truth) in [(WHITE, &t.white), (DARK, &t.dark), (PHOTO, &t.photo)] {
        for (i, got) in finish(out, &t.backings[b]).into_iter().enumerate() {
            let r = usize::from(t.region[i] != EDGE);
            sum[r] += f64::from(diff(got, truth[i]));
            n[r] += 1;
        }
    }
    [0, 1].map(|r| (sum[r] / f64::from(n[r].max(1))) as f32)
}

/// Mean and lowest coverage the key leaves on each solid object of the answer (at least 400 pixels
/// that are fully covered and touch each other), with a pixel of the object to name it by.
pub fn objects(out: &Image, alpha: &[f32]) -> Vec<(usize, usize, f32, f32)> {
    let mut seen = vec![false; W * H];
    let mut found = Vec::new();
    for start in 0..W * H {
        if seen[start] || alpha[start] < 0.98 {
            continue;
        }
        seen[start] = true;
        let mut todo = vec![start];
        let (mut n, mut sum, mut low, mut xs, mut ys) = (0usize, 0.0f64, 1.0f32, 0usize, 0usize);
        while let Some(i) = todo.pop() {
            let a = out.px[i * 4 + 3];
            (n, sum, low, xs, ys) = (n + 1, sum + f64::from(a), low.min(a), xs + i % W, ys + i / W);
            let next = [(i % W > 0).then(|| i - 1), (i % W + 1 < W).then_some(i + 1), i.checked_sub(W), (i + W < W * H).then_some(i + W)];
            for j in next.into_iter().flatten() {
                if !seen[j] && alpha[j] >= 0.98 {
                    seen[j] = true;
                    todo.push(j);
                }
            }
        }
        if n >= 400 {
            found.push((xs / n, ys / n, (sum / n as f64) as f32, low));
        }
    }
    found
}

/// The three panes and the smoke of the glass scene: centre and half size, shrunk clear of their rims.
pub const GLASS: [(&str, f32, f32, f32, f32); 4] =
    [("pane20", 90.0, 180.0, 36.0, 116.0), ("pane45", 170.0, 180.0, 36.0, 116.0), ("pane70", 250.0, 180.0, 36.0, 116.0), ("smoke", 430.0, 180.0, 70.0, 100.0)];

/// For each part of [`GLASS`]: the largest step between neighbouring pixels of the result over dark
/// blue, less the same step in the answer. A seam or a patch shows as a large value.
pub fn seams(out: &Image, t: &Truth) -> [f32; 4] {
    let got = finish(out, &t.backings[DARK]);
    GLASS.map(|(name, cx, cy, rx, ry)| {
        let inside = |x: usize, y: usize| {
            let (dx, dy) = ((x as f32 - cx) / rx, (y as f32 - cy) / ry);
            if name == "smoke" { dx * dx + dy * dy <= 1.0 } else { dx.abs() <= 1.0 && dy.abs() <= 1.0 }
        };
        let largest = |p: &[Rgb]| {
            let mut most = 0.0f32;
            for y in 0..H - 1 {
                for x in 0..W - 1 {
                    let i = y * W + x;
                    if inside(x, y) && inside(x + 1, y) {
                        most = most.max(diff(p[i], p[i + 1]));
                    }
                    if inside(x, y) && inside(x, y + 1) {
                        most = most.max(diff(p[i], p[i + W]));
                    }
                }
            }
            most
        };
        largest(&got) - largest(&t.dark)
    })
}
