//! Remove Fringe: a key that solves its soft edge from the colours beside it.
//!
//! A first matte says which pixels are surely kept and which surely removed. Their colours are
//! gathered on a coarse grid and filled into every cell, which gives for each pixel what stays
//! (F) and what goes (B) near it. Near both, a pixel's coverage is where its colour lies between
//! the two, and the share of B is taken out of its colour. Edge Thin and Edge Feather then work on
//! the matte. Values above white are never clamped, and a pixel left fully solid is not touched.
//!
//! Color Key solves in linear light. Luma Key solves in display values, has its own first matte,
//! reaches farther and has no Thin or Feather.

use std::sync::OnceLock;

use filmcraft_color::{Matrix, linear_to_srgb, luma709, rgb_to_ycbcr, srgb_to_linear};
use filmcraft_project::EffectInstance;
use rayon::prelude::*;

use crate::Image;
use crate::effects::{FxCtx, b, color, f};

/// The grid cell, and how far from the other side a colour still reaches, in pixels of the source.
const CELL: f32 = 4.0;
const REACH: f32 = 16.0;
/// Luma Key's reach: the rim of lettering can be much wider than a screen's edge.
const LUMA_REACH: f32 = 64.0;

/// Color Key with Remove Fringe. The first matte measures the distance to the picked colour in
/// chroma; a white, black or grey pick has none, so brightness counts for it instead.
pub(crate) fn color_key(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let kc = color(e, "color", cx);
    let key = rgb_to_ycbcr(kc[0], kc[1], kc[2], Matrix::Bt709);
    let tol = f(e, "tolerance", cx) / 255.0 * 0.6 + 0.01;
    let luma_weight = 0.15 + 0.85 * (1.0 - smoothstep(0.05, 0.20, key[1].hypot(key[2])));
    let table = encode_table();
    let backing = [kc[0], kc[1], kc[2]].map(srgb_to_linear);
    let look = Look { backing, tol, reach: REACH, thin: f(e, "thin", cx), feather: f(e, "feather", cx), px_scale: cx.px_scale };
    let first = |c: [f32; 3]| {
        let v = c.map(|v| encode(table, v));
        let ycc = rgb_to_ycbcr(v[0], v[1], v[2], Matrix::Bt709);
        // not `hypot`, which is many times slower and guards against overflows these values never near
        let d = ((ycc[1] - key[1]).powi(2) + (ycc[2] - key[2]).powi(2)).sqrt() + (ycc[0] - key[0]).abs() * luma_weight;
        (((d - tol) / 0.01).clamp(0.0, 1.0), d)
    };
    solve(img, &look, first, |c| c, |c| c);
}

/// Luma Key with Remove Fringe. The first matte is the key's own ramp from Cutoff to Threshold on
/// display luma, mirrored by Key Out Brights; what is removed is taken to be black, or white.
pub(crate) fn luma_key(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let th = f(e, "threshold", cx) / 100.0;
    let cut = f(e, "cutoff", cx) / 100.0;
    let invert = b(e, "invert");
    let table = encode_table();
    let backing = [if invert { 1.0 } else { 0.0 }; 3];
    let look = Look { backing, tol: cut.max(0.02), reach: LUMA_REACH, thin: 0.0, feather: 0.0, px_scale: cx.px_scale };
    let first = |c: [f32; 3]| {
        let l = encode(table, luma709(c[0], c[1], c[2]).max(0.0));
        let l = if invert { 1.0 - l } else { l };
        let a = if l <= cut {
            0.0
        } else if l >= th.max(cut + 1e-3) {
            1.0
        } else {
            (l - cut) / (th - cut).max(1e-3)
        };
        (a, l.max(0.0))
    };
    solve(img, &look, first, |c| c.map(|v| encode(table, v)), |c| c.map(srgb_to_linear));
}

/// What a key asks of the solve beyond its first matte.
struct Look {
    /// The colour taken to be behind where nothing near was surely removed, in the values solved in.
    backing: [f32; 3],
    /// The distance up to which the first matte removes.
    tol: f32,
    /// How far from the other side a colour still reaches, in pixels of the source.
    reach: f32,
    thin: f32,
    feather: f32,
    px_scale: f32,
}

/// The sRGB curve through a table over the square root, which a key can afford for every pixel.
fn encode_table() -> &'static [f32; 1026] {
    static TABLE: OnceLock<[f32; 1026]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| linear_to_srgb((i as f32 / 1024.0).powi(2))))
}

#[inline]
fn encode(table: &[f32; 1026], v: f32) -> f32 {
    if !(0.003_130_8..1.0).contains(&v) {
        return linear_to_srgb(v.max(0.0));
    }
    let q = v.sqrt() * 1024.0;
    let i = (q as usize).min(1024);
    let (a, b) = (table[i], table[i + 1]);
    a + (b - a) * (q - i as f32)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A pixel's colour without its coverage, when it has a finite one.
#[inline]
fn straight(p: &[f32]) -> Option<[f32; 3]> {
    if p[3].is_nan() || p[3] <= 1e-6 {
        return None;
    }
    let c = [p[0] / p[3], p[1] / p[3], p[2] / p[3]];
    c.iter().all(|v| v.is_finite()).then_some(c)
}

/// The weighted colour sums of one side in a cell, and how many pixels of it the cell holds.
#[derive(Clone, Copy, Default)]
struct Side {
    sum: [f32; 4],
    count: f32,
}

impl Side {
    #[inline]
    fn add(&mut self, c: [f32; 3], weight: f32) {
        for k in 0..3 {
            self.sum[k] += c[k] * weight;
        }
        self.sum[3] += weight;
        self.count += 1.0;
    }

    /// Its mean colour, weighted by its share of the cell and by its distance from the other side.
    fn weighted(&self, area: f32, near_other: f32) -> [f32; 4] {
        let [r, g, b, total] = self.sum;
        if total.is_nan() || total <= 0.0 {
            return [0.0; 4];
        }
        let w = self.count / area * (0.02 + 0.98 * (1.0 - near_other).powi(2));
        [r / total * w, g / total * w, b / total * w, w]
    }
}

/// A coarse picture, read bilinearly.
struct Field {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Field {
    #[inline]
    fn at(&self, x: f32, y: f32) -> [f32; 4] {
        let (x, y) = (x.clamp(0.0, (self.w - 1) as f32), y.clamp(0.0, (self.h - 1) as f32));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (x - x0 as f32, y - y0 as f32);
        let (a, b, c, d) = (self.px[y0 * self.w + x0], self.px[y0 * self.w + x1], self.px[y1 * self.w + x0], self.px[y1 * self.w + x1]);
        std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * tx;
            let bottom = c[k] + (d[k] - c[k]) * tx;
            top + (bottom - top) * ty
        })
    }

    /// `cells` (colour times weight, and the weight) with every cell given a colour: sums are
    /// added down a halving pyramid, and on the way up a cell of little weight takes the coarser
    /// colour. The fourth value of the result is above 0 where there is a colour.
    fn filled(cells: Vec<[f32; 4]>, w: usize, h: usize) -> Self {
        let mut levels = Vec::new();
        let (mut top, mut tw, mut th) = (cells, w, h);
        while (tw > 1 || th > 1) && levels.len() < 6 {
            let (nw, nh) = (tw.div_ceil(2), th.div_ceil(2));
            let mut next = vec![[0.0f32; 4]; nw * nh];
            next.par_chunks_mut(nw).with_min_len(16).zip(top.par_chunks(tw * 2)).for_each(|(out, rows)| {
                for (i, p) in rows.iter().enumerate() {
                    for (o, v) in out[i % tw / 2].iter_mut().zip(p) {
                        *o += v;
                    }
                }
            });
            levels.push((tw, th, std::mem::replace(&mut top, next)));
            (tw, th) = (nw, nh);
        }
        let mean = |p: &[f32; 4]| if p[3] > 1e-9 { [p[0] / p[3], p[1] / p[3], p[2] / p[3], 1.0] } else { [0.0; 4] };
        let mut field = Field { w: tw, h: th, px: top.iter().map(mean).collect() };
        while let Some((lw, lh, level)) = levels.pop() {
            let px = level
                .par_iter()
                .enumerate()
                .with_min_len(2048)
                .map(|(i, p)| {
                    let t = p[3].min(1.0);
                    if t >= 1.0 {
                        return mean(p);
                    }
                    let c = field.at(((i % lw) as f32 + 0.5) / 2.0 - 0.5, ((i / lw) as f32 + 0.5) / 2.0 - 0.5);
                    if p[3] <= 1e-9 {
                        return c;
                    }
                    let own = mean(p);
                    if c[3] <= 0.0 {
                        return own;
                    }
                    std::array::from_fn(|k| if k == 3 { c[3].max(t) } else { c[k] + (own[k] - c[k]) * t })
                })
                .collect();
            field = Field { w: lw, h: lh, px };
        }
        field
    }
}

/// Turns the 1s of `v` into 1 there, falling to 0 over `cells` cells around them (chamfer distance).
fn spread(v: &mut [f32], w: usize, h: usize, cells: f32) {
    let step = 1.0 / cells.max(1.0);
    let diagonal = step * std::f32::consts::SQRT_2;
    // down and to the right, then the same from the other end
    for back in [false, true] {
        for y in 0..h {
            for x in 0..w {
                let at = |x: usize, y: usize| if back { (h - 1 - y) * w + (w - 1 - x) } else { y * w + x };
                let mut most = v[at(x, y)];
                if x > 0 {
                    most = most.max(v[at(x - 1, y)] - step);
                }
                if y > 0 {
                    most = most.max(v[at(x, y - 1)] - step);
                    if x > 0 {
                        most = most.max(v[at(x - 1, y - 1)] - diagonal);
                    }
                    if x + 1 < w {
                        most = most.max(v[at(x + 1, y - 1)] - diagonal);
                    }
                }
                v[at(x, y)] = most;
            }
        }
    }
}

/// The cells whose pixels can be read with a band above 0: those with a cell at or beside them near
/// what was surely kept, and one near what was surely removed.
fn edge_cells(near: &Field) -> Vec<bool> {
    let (w, h) = (near.w, near.h);
    (0..w * h)
        .into_par_iter()
        .with_min_len(4096)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let mut most = [0.0f32; 2];
            for y in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for n in &near.px[y * w + x.saturating_sub(1)..=y * w + (x + 1).min(w - 1)] {
                    most = [most[0].max(n[0]), most[1].max(n[1])];
                }
            }
            most[0] > 0.0 && most[1] > 0.0
        })
        .collect()
}

/// `first` gives a pixel's first matte and its distance from what is removed, from its colour in
/// linear light; `into` and `out` turn that colour into the values the edge is solved in, and back.
fn solve(
    img: &mut Image,
    look: &Look,
    first: impl Fn([f32; 3]) -> (f32, f32) + Sync,
    into: impl Fn([f32; 3]) -> [f32; 3] + Sync,
    out: impl Fn([f32; 3]) -> [f32; 3] + Sync,
) {
    let (w, h) = (img.w, img.h);
    if w == 0 || h == 0 {
        return;
    }
    let px_scale = look.px_scale;
    let cell = ((CELL * px_scale).round() as usize).clamp(1, 1 << 12);
    let (cw, ch) = (w.div_ceil(cell), h.div_ceil(cell));

    // pass 1: the first matte, and the two sides summed per cell
    let mut matte = vec![0.0f32; w * h];
    let mut cells = vec![(Side::default(), Side::default()); cw * ch];
    matte.par_chunks_mut(w * cell).zip(cells.par_chunks_mut(cw)).zip(img.px.par_chunks(w * 4 * cell)).for_each(|((matte, cells), px)| {
        for (i, (m, p)) in matte.iter_mut().zip(px.as_chunks::<4>().0).enumerate() {
            let Some(c) = straight(p) else { continue };
            let (a, d) = first(c);
            *m = a;
            let (stays, goes) = &mut cells[i % w / cell];
            if a >= 1.0 {
                // the colours farthest from the key say best what stays
                stays.add(into(c), d.min(4.0).powi(4));
            } else if a <= 0.0 {
                goes.add(into(c), (1.0 - d / look.tol).max(0.02).powi(2));
            }
        }
    });

    let sigma = 0.2 * look.feather.max(0.0) * px_scale;
    let reach = (look.reach * px_scale).max(3.0 * sigma) / cell as f32 + 1.0;
    let mut near_solid: Vec<f32> = cells.iter().map(|c| f32::from(c.0.count > 0.0)).collect();
    let mut near_removed: Vec<f32> = cells.iter().map(|c| f32::from(c.1.count > 0.0)).collect();
    rayon::join(|| spread(&mut near_solid, cw, ch, reach), || spread(&mut near_removed, cw, ch, reach));
    let area = (cell * cell) as f32;
    let (stays, goes) = rayon::join(
        || Field::filled(cells.par_iter().zip(&near_removed).map(|(c, &n)| c.0.weighted(area, n)).collect(), cw, ch),
        || Field::filled(cells.par_iter().zip(&near_solid).map(|(c, &n)| c.1.weighted(area, n)).collect(), cw, ch),
    );
    let near = Field { w: cw, h: ch, px: near_removed.iter().zip(&near_solid).map(|(&r, &s)| [r, s, 0.0, 0.0]).collect() };
    let edge = edge_cells(&near);

    // pass 2: solve the edge and take the backing's share out of its colour
    let post = look.thin != 0.0 || sigma > 0.0;
    let per_cell = 1.0 / cell as f32;
    // the coverage of one pixel; its colour is rewritten, its own coverage left as it was
    let pixel = |x: usize, y: usize, p: &mut [f32], m: f32| -> f32 {
        let Some(linear) = straight(p) else { return m };
        let (gx, gy) = ((x as f32 + 0.5) * per_cell - 0.5, (y as f32 + 0.5) * per_cell - 0.5);
        let n = near.at(gx, gy);
        let band = (n[0].min(n[1]) * 2.0).min(1.0);
        // away from the edge a solid pixel stays, and a removed one too unless Thin or Feather can bring it back
        if band <= 0.0 && (m >= 1.0 || (m <= 0.0 && !post)) {
            return m;
        }
        let v = into(linear);
        let back = goes.at(gx, gy);
        let back = if back[3] > 0.0 { [back[0], back[1], back[2]] } else { look.backing };
        let front = stays.at(gx, gy);
        let mut a = m;
        if band > 0.0 && front[3] > 0.0 {
            let fb: [f32; 3] = std::array::from_fn(|k| front[k] - back[k]);
            let vb: [f32; 3] = std::array::from_fn(|k| v[k] - back[k]);
            let len = fb[0] * fb[0] + fb[1] * fb[1] + fb[2] * fb[2];
            if len > 1e-4 {
                let s = ((vb[0] * fb[0] + vb[1] * fb[1] + vb[2] * fb[2]) / len).clamp(0.0, 1.0);
                // how far the colour lies off the line from B to F: far off, it is something else
                let off = ((0..3).map(|k| (vb[k] - s * fb[k]).powi(2)).sum::<f32>() / len).sqrt();
                let like = 1.0 - smoothstep(0.12, 0.35, off);
                let s = ((s - 0.02) / 0.96).clamp(0.0, 1.0);
                a = m + (s - m) * like * band;
            }
        }
        if a >= 1.0 {
            return 1.0;
        }
        let colour: [f32; 3] = if a <= 0.0 && front[3] > 0.0 {
            // grown or feathered back, it shows what stays and not the backing
            [front[0], front[1], front[2]]
        } else {
            let lean = if front[3] > 0.0 { (1.0 - (a / 0.3).min(1.0)) * band } else { 0.0 };
            std::array::from_fn(|k| {
                let u = ((v[k] - (1.0 - a) * back[k]) / a.max(1e-3)).max(0.0);
                u + (front[k] - u) * lean
            })
        };
        let colour = out(colour);
        for k in 0..3 {
            p[k] = colour[k] * p[3];
        }
        a
    };
    // Away from the edge a solid pixel stays as it is, and a removed one is only emptied: whole
    // cells of the grid are passed over, which is most of a picture
    let row = |y: usize, px: &mut [f32], matte: &mut [f32]| {
        let edge = &edge[y / cell * cw..][..cw];
        for (i, ((px, matte), &edge)) in px.chunks_mut(cell * 4).zip(matte.chunks_mut(cell)).zip(edge).enumerate() {
            for (x, (p, m)) in px.as_chunks_mut::<4>().0.iter_mut().zip(matte).enumerate() {
                if edge || (*m < 1.0 && (post || *m > 0.0)) {
                    *m = pixel(i * cell + x, y, p, *m);
                }
                if !post && *m < 1.0 && p[3] > 0.0 {
                    for v in p {
                        *v *= *m;
                    }
                }
            }
        }
    };
    img.px.par_chunks_mut(w * 4).zip(matte.par_chunks_mut(w)).enumerate().for_each(|(y, (px, matte))| row(y, px, matte));
    if !post {
        return;
    }
    thin(&mut matte, w, h, look.thin * px_scale);
    blur(&mut matte, w, h, sigma);
    img.px.par_chunks_mut(4).zip(matte.par_iter()).for_each(|(p, &a)| {
        if a < 1.0 && p[3] > 0.0 {
            for v in p {
                *v *= a;
            }
        }
    });
}

/// `m` with its rows as columns, a few at a time so that each row read is used for all of them.
fn turned(m: &[f32], w: usize, h: usize) -> Vec<f32> {
    const BLOCK: usize = 16;
    let mut out = vec![0.0; m.len()];
    out.par_chunks_mut(h * BLOCK).enumerate().for_each(|(i, columns)| {
        for (y, row) in m.chunks_exact(w).enumerate() {
            for (column, &v) in columns.chunks_exact_mut(h).zip(&row[i * BLOCK..]) {
                column[y] = v;
            }
        }
    });
    out
}

/// Runs `row` over every row of `m`, then over every column.
fn both_ways(m: &mut Vec<f32>, w: usize, h: usize, row: impl Fn(&mut [f32], &mut Vec<f32>) + Sync) {
    let pass = |m: &mut [f32], w: usize| m.par_chunks_mut(w).for_each_init(Vec::new, |old, r| row(r, old));
    pass(m, w);
    let mut columns = turned(m, w, h);
    pass(&mut columns, h);
    *m = turned(&columns, h, w);
}

/// Shrinks (t > 0) or grows (t < 0) the matte by |t| pixels, fractions included.
fn thin(m: &mut Vec<f32>, w: usize, h: usize, t: f32) {
    let r = t.abs().min(1024.0);
    if r.is_nan() || r <= 0.0 {
        return;
    }
    let (n, part) = (r as usize, r.fract());
    let pick = move |a: f32, b: f32| if t > 0.0 { a.min(b) } else { a.max(b) };
    both_ways(m, w, h, |row, old| {
        old.clear();
        old.extend_from_slice(row);
        // whole rows against whole rows, one distance at a time, which the compiler can vectorise; the
        // first and last pixel reach the windows that stick out at the ends through the smaller distances
        let ring = |row: &mut [f32], d: usize| {
            let d = d.min(old.len());
            for (v, &o) in row[d..].iter_mut().zip(old.iter()) {
                *v = pick(*v, o);
            }
            for (v, &o) in row.iter_mut().zip(&old[d..]) {
                *v = pick(*v, o);
            }
        };
        for d in 1..=n {
            ring(row, d);
        }
        if part > 0.0 {
            let mut wider = row.to_vec();
            ring(&mut wider, n + 1);
            for (v, u) in row.iter_mut().zip(wider) {
                *v += (u - *v) * part;
            }
        }
    });
}

/// A Gaussian of `sigma` pixels as three running box means each way, their width a fraction.
fn blur(m: &mut Vec<f32>, w: usize, h: usize, sigma: f32) {
    if sigma.is_nan() || sigma <= 0.0 {
        return;
    }
    let r = (((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).min(4096.0);
    let (n, part) = (r as isize, r.fract());
    let k = 1.0 / (2.0 * r + 1.0);
    both_ways(m, w, h, |row, old| {
        for _ in 0..3 {
            old.clear();
            old.extend_from_slice(row);
            let last = old.len() as isize - 1;
            let at = |i: isize| old[i.clamp(0, last) as usize];
            let mut sum: f32 = (-n..=n).map(at).sum();
            for (x, v) in (0isize..).zip(row.iter_mut()) {
                let (before, after) = (at(x - n - 1), at(x + n + 1));
                *v = ((sum + part * (before + after)) * k).clamp(0.0, 1.0);
                sum += after - at(x - n);
            }
        }
    });
}
