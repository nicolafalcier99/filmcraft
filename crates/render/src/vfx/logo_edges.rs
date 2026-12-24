//! The colours of Logo Cutout's edges.
//!
//! An edge pixel holds logo and background: `v = bg + c * (F - bg)`. Its coverage `c` cannot be told
//! from one pixel (half black and solid grey look the same on white), but the picture around it can
//! say: from the background a soft or anti-aliased edge rises until it ends in the logo, and the
//! colour there is `F`. So every pixel on such a rise walks up to its end and takes the colour from
//! there. The matte is not touched, and a pixel past the end of the rise is not either.
//!
//! A narrow rise that ends without a solid part (a hairline, a small stroke) never shows `F`: it takes
//! the strength of the strongest part of the same hue close by. The correction fades out from 5 to 10
//! full-size pixels, so a glow, a shadow or a blurred edge keeps the colours each pixel gives by itself.

use rayon::prelude::*;

use super::smoothstep;

type Rgb = [f32; 3];

/// The correction is whole on an edge up to the first width and gone at the second, in full-size pixels.
const NARROW: f32 = 5.0;
const WIDE: f32 = 10.0;
/// The longest edge followed, in full-size pixels; never less than [`REACH_LEAST`] pixels of the picture.
const REACH: f32 = 12.0;
const REACH_LEAST: f32 = 4.0;
/// How far a hairline looks for a strong part of its hue, in full-size pixels (it counts
/// less and less up to twice as far).
const NEAR: f32 = 24.0;
/// An edge ends where it rises by less than this share of its steepest part.
const FLAT: f32 = 0.25;
/// Two directions away from the background are one hue from this cosine on, and next to a sharp edge,
/// where 4:2:0 chroma is smeared, from the second.
const SAME_HUE: f32 = 0.985;
const SAME_HUE_SHARP: f32 = 0.85;
/// The smallest rise that counts: half a step of an 8-bit picture.
const STEP: f32 = 0.002;
/// A distance from the background of this much is as far as a colour goes.
const FULL: f32 = 0.97;
/// Side of the cells that summarise the picture, in full-size pixels.
const CELL: f32 = 8.0;

/// The eight directions around a pixel.
const AROUND: [(f32, f32); 8] = {
    use std::f32::consts::FRAC_1_SQRT_2 as D;
    [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-D, -D), (-D, D), (D, -D), (D, D)]
};

/// One pixel as the matte sees it.
#[derive(Clone, Copy, Default)]
pub(super) struct Px {
    /// Display-encoded straight colour.
    pub v: Rgb,
    /// Its distance from the background colour, 0 to 1.
    pub far: f32,
    /// Its alpha in the matte.
    pub alpha: f32,
}

/// The new colour of an edge pixel (display-encoded) and how much of it to use, 0 to 1.
pub(super) type Fix = Option<(Rgb, f32)>;

/// How far `v` is from the background, as a share of the way to the end of the range.
pub(super) fn distance(v: Rgb, bg: Rgb) -> f32 {
    let mut far = 0.0f32;
    for k in 0..3 {
        let d = v[k] - bg[k];
        let room = if d >= 0.0 { 1.0 - bg[k] } else { bg[k] };
        if room > 1e-6 {
            far = far.max(d.abs() / room);
        }
    }
    far.clamp(0.0, 1.0)
}

fn dot(a: Rgb, b: Rgb) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Direction from the background to `v`; zero for the background itself.
fn hue(v: Rgb, bg: Rgb) -> Rgb {
    let d = [v[0] - bg[0], v[1] - bg[1], v[2] - bg[2]];
    let len = dot(d, d).sqrt().max(1e-6);
    d.map(|x| x / len)
}

/// Where a walk up an edge ended.
struct End {
    x: usize,
    y: usize,
    /// Way from the background to here.
    len: f32,
    /// Steepest rise per pixel on the way.
    steepest: f32,
}

/// A strong colour of one cell of the picture.
#[derive(Clone, Copy)]
struct Sample {
    x: f32,
    y: f32,
    far: f32,
    hue: Rgb,
}

/// Samples by cell, for a look around a point.
struct Samples {
    cols: usize,
    cell: usize,
    cells: Vec<Vec<Sample>>,
}

impl Samples {
    /// The best `score` of a sample, less the further off it is: whole up to `near`, nothing at twice that.
    fn best(&self, x: usize, y: usize, near: f32, score: impl Fn(&Sample) -> f32) -> f32 {
        let (fx, fy) = (x as f32, y as f32);
        let r = (2.0 * near / self.cell as f32).ceil() as usize + 1;
        let (cx, cy) = (x / self.cell, y / self.cell);
        let rows = self.cells.len() / self.cols;
        let mut best = 0.0f32;
        for row in cy.saturating_sub(r)..(cy + r + 1).min(rows) {
            for s in self.cells[row * self.cols + cx.saturating_sub(r)..row * self.cols + (cx + r + 1).min(self.cols)].iter().flatten() {
                let v = score(s);
                if v > best {
                    best = best.max(v * (1.0 - smoothstep(near, 2.0 * near, (s.x - fx).hypot(s.y - fy))));
                }
            }
        }
        best
    }
}

struct Edges<'a> {
    w: usize,
    h: usize,
    px: &'a [Px],
    hue: Vec<Rgb>,
    bg: Rgb,
    /// Pixels of this picture per full-size pixel.
    scale: f32,
}

/// The colours the edge pixels of a `w` x `h` picture should have. `own` gives a pixel's colour as
/// Remove Fringe leaves it without a look around.
pub(super) fn colours(w: usize, h: usize, px: &[Px], bg: Rgb, scale: f32, own: impl Fn(&Px) -> Rgb + Sync) -> Vec<Fix> {
    let scale = if scale.is_finite() { scale.clamp(0.05, 4.0) } else { 1.0 };
    let reach = (REACH * scale).max(REACH_LEAST);
    let from = nearest_background(w, h, px, reach);
    if from.iter().all(|f| f.is_none()) {
        return vec![None; px.len()];
    }
    let e = Edges { w, h, px, hue: px.par_iter().map(|p| hue(p.v, bg)).collect(), bg, scale };
    let cell = ((CELL * scale).round() as usize).max(4);
    let strong = e.samples(cell, |x, y| e.strong(x, y, cell));
    let fixes: Vec<Fix> = from
        .par_iter()
        .enumerate()
        .map(|(i, b)| {
            let (x, y) = (i % w, i / w);
            let (bx, by) = (*b)?;
            let end = e.climb(x, y, e.rise(x, y, bx as usize, by as usize)?, reach);
            Some((e.colour(i, &end, &strong, &own), 1.0 - smoothstep(NARROW * scale, WIDE * scale, end.len)))
        })
        .collect();
    (0..px.len()).into_par_iter().map(|i| e.vote(i, &fixes)).collect()
}

/// For every pixel of the matte the nearest pixel outside it, up to `reach` away.
fn nearest_background(w: usize, h: usize, px: &[Px], reach: f32) -> Vec<Option<(u32, u32)>> {
    const NONE: u32 = u32::MAX;
    // the nearest one in the same column first, from above and then from below
    let mut col = vec![NONE; px.len()];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            col[i] = if px[i].alpha <= 0.0 {
                y as u32
            } else if y > 0 {
                col[i - w]
            } else {
                NONE
            };
        }
    }
    for y in (0..h.saturating_sub(1)).rev() {
        for x in 0..w {
            let (i, below) = (y * w + x, col[(y + 1) * w + x]);
            if below != NONE && (col[i] == NONE || below.abs_diff(y as u32) < col[i].abs_diff(y as u32)) {
                col[i] = below;
            }
        }
    }
    // then along the row: each column's distance is a parabola, and the lowest one counts
    let mut out = vec![None; px.len()];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let mut hull: Vec<(usize, f64, f64)> = Vec::new(); // column, its height, where it takes over
        for x in 0..w {
            let by = col[y * w + x];
            if by == NONE {
                continue;
            }
            let high = f64::from(by.abs_diff(y as u32)).powi(2);
            let mut start = f64::NEG_INFINITY;
            while let Some(&(x0, high0, start0)) = hull.last() {
                start = (high - high0 + (x * x) as f64 - (x0 * x0) as f64) / (2 * (x - x0)) as f64;
                if start > start0 {
                    break;
                }
                hull.pop();
                start = f64::NEG_INFINITY;
            }
            hull.push((x, high, start));
        }
        let mut k = 0;
        for (x, o) in row.iter_mut().enumerate() {
            while k + 1 < hull.len() && hull[k + 1].2 <= x as f64 {
                k += 1;
            }
            let Some(&(bx, high, _)) = hull.get(k) else { break };
            if px[y * w + x].alpha > 0.0 && (bx.abs_diff(x) as f64).powi(2) + high <= f64::from(reach).powi(2) {
                *o = Some((bx as u32, col[y * w + bx]));
            }
        }
    });
    out
}

impl Edges<'_> {
    fn at(&self, x: usize, y: usize) -> &Px {
        &self.px[y * self.w + x]
    }

    fn hue_at(&self, x: usize, y: usize) -> Rgb {
        self.hue[y * self.w + x]
    }

    /// The pixel `step` away in a direction of [`AROUND`], if it is in the picture.
    fn step(&self, x: usize, y: usize, dir: (f32, f32), step: f32) -> Option<(usize, usize)> {
        let nx = x.checked_add_signed((dir.0 * step).round() as isize)?;
        let ny = y.checked_add_signed((dir.1 * step).round() as isize)?;
        (nx < self.w && ny < self.h).then_some((nx, ny))
    }

    /// Follows the way from the background at (`bx`, `by`) to a pixel. `None` if the edge ended before
    /// it, so the pixel is part of the logo itself; else the length of the way and its steepest rise.
    fn rise(&self, x: usize, y: usize, bx: usize, by: usize) -> Option<(f32, f32)> {
        let (dx, dy) = (x as f32 - bx as f32, y as f32 - by as f32);
        let len = dx.hypot(dy);
        let steps = len.round().max(1.0);
        let (mut top, mut top_at, mut steepest) = (self.at(bx, by).far, 0.0f32, 0.0f32);
        // a rise may pause: for longer on a long one, and between the steps of an 8-bit picture
        let pause = |at: f32, steepest: f32| (at / 4.0).max(1.5).max(3.0 * STEP / (FLAT * steepest).max(1e-3));
        for j in 1..=steps as usize {
            let t = j as f32 / steps;
            let far = self.at((bx as f32 + dx * t).round() as usize, (by as f32 + dy * t).round() as usize).far;
            let slope = (far - top) / (len * t - top_at);
            if far > top + STEP && slope >= FLAT * steepest {
                steepest = steepest.max(slope);
                (top, top_at) = (far, len * t);
            } else if len * t - top_at >= pause(top_at, steepest) {
                return None;
            }
        }
        (top_at >= len - 0.01 || top <= self.at(x, y).far + STEP).then_some((len, steepest))
    }

    /// Walks on from a pixel, each time to the highest place around, until the edge ends.
    fn climb(&self, x: usize, y: usize, (len, steepest): (f32, f32), reach: f32) -> End {
        let hue = self.hue_at(x, y);
        let mut e = End { x, y, len, steepest };
        while e.len < reach {
            let here = self.at(e.x, e.y).far;
            // longer steps on a wide edge, so that grain and 8-bit steps do not end it
            let step = (e.len / 6.0).floor().max(1.0);
            let level = (FLAT * e.steepest).min(0.03) * step + STEP;
            let (mut best, mut to, mut levels) = (-1.0f32, (e.x, e.y), 0);
            for dir in AROUND {
                let Some((nx, ny)) = self.step(e.x, e.y, dir, step) else { continue };
                let same = dot(self.hue_at(nx, ny), hue);
                if same < if e.len < 4.0 { SAME_HUE_SHARP } else { SAME_HUE } {
                    continue;
                }
                let gain = self.at(nx, ny).far - here;
                let way = (nx as f32 - e.x as f32).hypot(ny as f32 - e.y as f32);
                // a sharp step to another hue on a wide edge is the rim of another shape
                if e.len >= 5.0 && gain > 2.0 * e.steepest * way && same < 0.995 {
                    continue;
                }
                let high = here + gain * step / way.max(1.0);
                levels += usize::from((high - here).abs() <= level);
                if high > best {
                    (best, to) = (high, (nx, ny));
                }
            }
            let slope = (best - here) / step;
            // three level neighbours next to a sharp edge are a solid part already, also when a
            // stronger shape touches it
            let solid = levels >= 3 && e.len < 3.5 && e.steepest > 0.12;
            if solid || slope < FLAT * e.steepest || best <= here + STEP {
                break;
            }
            e.steepest = e.steepest.max(slope);
            e.len += (to.0 as f32 - e.x as f32).hypot(to.1 as f32 - e.y as f32);
            (e.x, e.y) = to;
        }
        e
    }

    /// Does the edge end in a part that is level for at least half the edge's width?
    fn ends_level(&self, e: &End) -> bool {
        let (here, hue) = (self.at(e.x, e.y).far, self.hue_at(e.x, e.y));
        [1.0f32, 2.0, 3.0].into_iter().all(|ring| {
            let step = (e.len * ring / 6.0).floor().max(ring);
            let level = (FLAT * e.steepest).min(0.03) * step + STEP;
            // past the frame the picture goes on as it ends there, for a logo and for a hairline
            let on = |at: usize, by: f32, size: usize| at.saturating_add_signed((by * step).round() as isize).min(size - 1);
            let same = |dir: &&(f32, f32)| {
                let (x, y) = (on(e.x, dir.0, self.w), on(e.y, dir.1, self.h));
                dot(self.hue_at(x, y), hue) >= SAME_HUE && self.at(x, y).far >= here - level
            };
            AROUND.iter().filter(same).count() >= 3
        })
    }

    /// The colour for pixel `i`, whose edge ends at `end`.
    fn colour(&self, i: usize, end: &End, strong: &Samples, own: &impl Fn(&Px) -> Rgb) -> Rgb {
        let top = self.at(end.x, end.y);
        if top.far >= FULL {
            return own(top);
        }
        let hue = self.hue_at(end.x, end.y);
        let near = NEAR * self.scale;
        // how far from the background the logo's own colour is, if the edge does not show it
        let mut goal = top.far;
        if !self.ends_level(end) {
            goal = goal.max(strong.best(i % self.w, i / self.w, near, |s| s.far * smoothstep(0.95, 0.98, dot(s.hue, hue))));
        }
        if goal <= top.far + 1e-6 {
            return own(top);
        }
        std::array::from_fn(|k| (self.bg[k] + (top.v[k] - self.bg[k]) * goal / top.far.max(1e-4)).clamp(0.0, 1.0))
    }

    /// The middle one of the colours found around a pixel, so that none stands out alone.
    fn vote(&self, i: usize, fixes: &[Fix]) -> Fix {
        if self.px[i].alpha <= 0.0 {
            return None;
        }
        let (x, y) = (i % self.w, i / self.w);
        let mut found = [(0.0f32, ([0.0f32; 3], 0.0f32)); 9];
        let mut n = 0;
        for ny in y.saturating_sub(1)..(y + 2).min(self.h) {
            for nx in x.saturating_sub(1)..(x + 2).min(self.w) {
                let j = ny * self.w + nx;
                if let Some(f) = fixes[j].filter(|_| dot(self.hue[j], self.hue[i]) >= SAME_HUE_SHARP) {
                    found[n] = (distance(f.0, self.bg), f);
                    n += 1;
                }
            }
        }
        // a pixel left alone joins only when most of its neighbours are on the edge
        if n < if fixes[i].is_some() { 3 } else { 6 } {
            return fixes[i];
        }
        found[..n].sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(found[n / 2].1)
    }

    fn samples(&self, cell: usize, of: impl Fn(usize, usize) -> Vec<Sample> + Sync) -> Samples {
        let (cols, rows) = (self.w.div_ceil(cell), self.h.div_ceil(cell));
        Samples { cols, cell, cells: (0..cols * rows).into_par_iter().map(|c| of(c % cols * cell, c / cols * cell)).collect() }
    }

    /// The pixels furthest from the background in the cell at (`x`, `y`), one for each of up to three hues.
    fn strong(&self, x: usize, y: usize, cell: usize) -> Vec<Sample> {
        let mut found: Vec<Sample> = Vec::new();
        for _ in 0..3 {
            let mut best: Option<Sample> = None;
            for py in y..(y + cell).min(self.h) {
                for px in x..(x + cell).min(self.w) {
                    let p = self.at(px, py);
                    if p.alpha > 0.0 && best.is_none_or(|b| p.far > b.far) {
                        let hue = self.hue_at(px, py);
                        if found.iter().all(|f| dot(f.hue, hue) < 0.95) {
                            best = Some(Sample { x: px as f32, y: py as f32, far: p.far, hue });
                        }
                    }
                }
            }
            let Some(b) = best else { break };
            found.push(b);
        }
        found
    }
}
