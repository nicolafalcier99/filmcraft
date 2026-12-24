//! Remove Fringe: a key that solves its soft edge from the colours beside it.
//!
//! A first matte says which pixels are surely kept and which surely removed. Their colours are
//! gathered on a coarse grid and filled into every cell, which gives for each pixel what stays
//! (F) and what goes (B) near it. Near both, a pixel's coverage is where its colour lies between
//! the two, and the share of B is taken out of its colour. Edge Thin and Edge Feather then work on
//! the matte. Values above white are never clamped, and a pixel left fully solid is not touched.
//!
//! A kept pixel of a flat patch is not an edge and stays solid: F beside a thin part can be the colour of some
//! larger object, which must not make the part see-through.
//!
//! Color Key solves in linear light. Luma Key solves in display values, has its own first matte,
//! reaches farther and has no Thin or Feather.

use std::cell::LazyCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use filmcraft_color::{Matrix, linear_to_srgb, luma709, rgb_to_ycbcr, srgb_to_linear};
use filmcraft_frame::pool;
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

/// What the matte holds for a kept pixel of a flat patch until pass 2 has passed it over.
const FLAT: f32 = 2.0;
/// The largest difference, in display values, between the pixels of a flat patch: noise of one 8-bit step each way,
/// well under the step from one pixel to the next in a soft edge.
const FLAT_STEP: f32 = 2.5 / 255.0;

/// Whether the pixel at (x, y) lies in a square of 2 by 2 pixels of one colour.
fn flat(px: &[f32], w: usize, x: usize, y: usize, table: &[f32; 1026]) -> bool {
    let h = px.len() / 4 / w;
    let at = |x: usize, y: usize| px.get((y * w + x) * 4..(y * w + x) * 4 + 4);
    let shown = |p: &[f32]| straight(p).map(|c| c.map(|v| encode(table, v)));
    let Some(own) = at(x, y) else { return false };
    // graphics repeat a pixel bit for bit, which needs no curve
    let curved = LazyCell::new(|| shown(own));
    let same = |x: usize, y: usize| {
        at(x, y).is_some_and(|p| p == own || (*curved).zip(shown(p)).is_some_and(|(a, b)| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= FLAT_STEP)))
    };
    let beside = |v: usize, len: usize| [v.checked_sub(1), Some(v + 1).filter(|&v| v < len)];
    beside(x, w).into_iter().flatten().any(|nx| same(nx, y) && beside(y, h).into_iter().flatten().any(|ny| same(x, ny) && same(nx, ny)))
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
        // pure white is common in graphics, and the table's last entry is what the curve gives it
        return if v == 1.0 { table[1024] } else { linear_to_srgb(v.max(0.0)) };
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

/// One side of one cell: the weighted colour sums, the sum of the weights and the number of pixels.
type Side = [f32; 5];

/// The values a cell holds: what stays, then what goes.
const SIDES: usize = 10;

#[inline]
fn add(side: &mut Side, c: [f32; 3], weight: f32) {
    for k in 0..3 {
        side[k] += c[k] * weight;
    }
    side[3] += weight;
    side[4] += 1.0;
}

/// A side's mean colour, weighted by its share of the cell and by its distance from the other side.
fn weighted(side: &Side, area: f32, near_other: f32) -> [f32; 4] {
    let [r, g, b, total, count] = *side;
    if total.is_nan() || total <= 0.0 {
        return [0.0; 4];
    }
    let w = count / area * (0.02 + 0.98 * (1.0 - near_other).powi(2));
    [r / total * w, g / total * w, b / total * w, w]
}

/// Where a point reads a coarse picture: the four cells around it and how far it is between them.
#[derive(Clone, Copy)]
struct At {
    cells: [usize; 4],
    tx: f32,
    ty: f32,
}

impl At {
    /// The same for every coarse picture of `w` by `h` cells.
    #[inline]
    fn new(w: usize, h: usize, x: f32, y: f32) -> At {
        let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        At { cells: [y0 * w + x0, y0 * w + x1, y1 * w + x0, y1 * w + x1], tx: x - x0 as f32, ty: y - y0 as f32 }
    }

    #[inline]
    fn read<const N: usize>(&self, px: &[[f32; N]]) -> [f32; N] {
        let [a, b, c, d] = self.cells.map(|i| px[i]);
        std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * self.tx;
            let bottom = c[k] + (d[k] - c[k]) * self.tx;
            top + (bottom - top) * self.ty
        })
    }
}

/// A coarse picture, read bilinearly.
struct Field {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Field {
    /// `cells` (colour times weight, and the weight) with every cell given a colour: sums are
    /// added down a halving pyramid, and on the way up a cell of little weight takes the coarser
    /// colour. The fourth value of the result is above 0 where there is a colour.
    fn filled(cells: Vec<[f32; 4]>, w: usize, h: usize) -> Self {
        let mut levels = Vec::new();
        let (mut top, mut tw, mut th) = (cells, w, h);
        // down to one cell, so that every cell gets a colour as soon as the frame has one: a cell left without reads as
        // black mixed into its neighbour's colour
        while tw > 1 || th > 1 {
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
                    let (x, y) = (((i % lw) as f32 + 0.5) / 2.0 - 0.5, ((i / lw) as f32 + 0.5) / 2.0 - 0.5);
                    let c = At::new(field.w, field.h, x, y).read(&field.px);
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
/// Every value of `v` starts at 0 or 1.
pub(crate) fn spread(v: &mut [f32], w: usize, h: usize, cells: f32) {
    let step = 1.0 / cells.max(1.0);
    // the rows a 1 can reach: each row crossed takes at least one step off it
    let (mut rest, mut reach) = (1.0f32, 0);
    while rest > 0.0 && reach < h {
        rest -= step;
        reach += 1;
    }
    // Bands of rows side by side, each on its own copy with the rows that can reach into it
    let band = (h / rayon::current_num_threads()).max(4 * reach).max(32);
    if band >= h {
        return sweep(v, w, step);
    }
    let from = v.to_vec();
    v.par_chunks_mut(band * w).enumerate().for_each(|(i, core)| {
        let first = i * band;
        let top = first.saturating_sub(reach);
        let end = (first + core.len() / w + reach).min(h);
        let mut own = from[top * w..end * w].to_vec();
        sweep(&mut own, w, step);
        core.copy_from_slice(&own[(first - top) * w..][..core.len()]);
    });
}

/// `spread` over the rows of `v`: down and to the right, then the same from the other end.
pub(crate) fn sweep(v: &mut [f32], w: usize, step: f32) {
    let diagonal = step * std::f32::consts::SQRT_2;
    // what the finished row before gives, all cells of a row at once
    let from_row = |row: &mut [f32], done: &[f32]| {
        for (v, &o) in row.iter_mut().zip(done) {
            *v = v.max(o - step);
        }
        for (v, &o) in row.iter_mut().skip(1).zip(done) {
            *v = v.max(o - diagonal);
        }
        for (v, &o) in row.iter_mut().zip(done.iter().skip(1)) {
            *v = v.max(o - diagonal);
        }
    };
    let h = v.len() / w;
    for y in 0..h {
        let (done, rest) = v.split_at_mut(y * w);
        let row = &mut rest[..w];
        if y > 0 {
            from_row(row, &done[(y - 1) * w..]);
        }
        let mut last = f32::MIN;
        for v in row {
            last = v.max(last - step);
            *v = last;
        }
    }
    for y in (0..h).rev() {
        let (rest, done) = v.split_at_mut((y + 1) * w);
        let row = &mut rest[y * w..];
        if y + 1 < h {
            from_row(row, &done[..w]);
        }
        let mut last = f32::MIN;
        for v in row.iter_mut().rev() {
            last = v.max(last - step);
            *v = last;
        }
    }
}

/// Whether a cell's pixels can be read with a band above 0: a cell at or beside it is near what was
/// surely kept, and one near what was surely removed.
fn at_edge(near_removed: &[f32], near_solid: &[f32], w: usize, h: usize, i: usize) -> bool {
    let (x, y) = (i % w, i / w);
    let mut most = [0.0f32; 2];
    for y in y.saturating_sub(1)..=(y + 1).min(h - 1) {
        let near = y * w + x.saturating_sub(1)..=y * w + (x + 1).min(w - 1);
        for (&r, &s) in near_removed[near.clone()].iter().zip(&near_solid[near]) {
            most = [most[0].max(r), most[1].max(s)];
        }
    }
    most[0] > 0.0 && most[1] > 0.0
}

/// What pass 2 has to do with a cell of the grid.
#[derive(Clone, Copy, PartialEq)]
enum Cell {
    /// Every pixel surely kept and none near an edge: they stay as they are.
    Solid,
    /// Every pixel surely removed, none near an edge and nothing to bring one back.
    Removed,
    /// Near both what is kept and what is removed: the edge is solved here.
    Edge,
    /// Anything else: pixels that are neither surely kept nor surely removed, or can be brought back.
    Mixed,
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
    let mut matte = pool::take_f32_overwritten(w * h);
    let mut cells = pool::take_f32_overwritten(cw * ch * SIDES);
    let mut near_solid = vec![0.0f32; cw * ch];
    let mut near_removed = vec![0.0f32; cw * ch];
    // whether some pixel has no colour of its own, as beside a Crop: Thin and Feather must not read those as removed
    let holes = AtomicBool::new(false);
    matte
        .par_chunks_mut(w * cell)
        .zip(cells.par_chunks_mut(cw * SIDES))
        .zip(near_solid.par_chunks_mut(cw).zip(near_removed.par_chunks_mut(cw)))
        .zip(img.px.par_chunks(w * 4 * cell))
        .for_each(|(((matte, cells), (solid, removed)), px)| {
            cells.fill(0.0);
            for (matte, px) in matte.chunks_mut(w).zip(px.chunks(w * 4)) {
                // a cell's run of pixels at a time, its sums held close meanwhile
                for ((sides, matte), px) in cells.as_chunks_mut::<SIDES>().0.iter_mut().zip(matte.chunks_mut(cell)).zip(px.chunks(cell * 4)) {
                    let mut stays: Side = [sides[0], sides[1], sides[2], sides[3], sides[4]];
                    let mut goes: Side = [sides[5], sides[6], sides[7], sides[8], sides[9]];
                    for (m, p) in matte.iter_mut().zip(px.as_chunks::<4>().0) {
                        let Some(c) = straight(p) else {
                            // the matte is a used one: every pixel is written
                            *m = 0.0;
                            holes.store(true, Ordering::Relaxed);
                            continue;
                        };
                        let (a, d) = first(c);
                        *m = a;
                        if a >= 1.0 {
                            // the colours farthest from the key say best what stays
                            add(&mut stays, into(c), d.min(4.0).powi(4));
                        } else if a <= 0.0 {
                            add(&mut goes, into(c), (1.0 - d / look.tol).max(0.02).powi(2));
                        }
                    }
                    let (first_half, second_half) = sides.split_at_mut(5);
                    first_half.copy_from_slice(&stays);
                    second_half.copy_from_slice(&goes);
                }
            }
            for ((sides, solid), removed) in cells.as_chunks::<SIDES>().0.iter().zip(solid).zip(removed) {
                *solid = f32::from(sides[4] > 0.0);
                *removed = f32::from(sides[9] > 0.0);
            }
        });

    let sigma = 0.2 * look.feather.max(0.0) * px_scale;
    let post = look.thin != 0.0 || sigma > 0.0;
    let sides = cells.as_chunks::<SIDES>().0;
    // a frame that is all kept or all removed has no edge to solve
    let counted = |k: usize| sides.iter().map(|c| c[k] as usize).sum::<usize>();
    let all_kept = sigma <= 0.0 && counted(4) == w * h;
    let all_removed = !post && counted(9) == w * h;
    if all_kept || all_removed {
        if all_removed {
            img.px.par_chunks_mut(w * 4).zip(matte.par_chunks(w)).for_each(|(px, matte)| {
                for (p, &m) in px.as_chunks_mut::<4>().0.iter_mut().zip(matte) {
                    for v in p {
                        *v *= m;
                    }
                }
            });
        }
        pool::recycle_f32(matte);
        pool::recycle_f32(cells);
        return;
    }
    let reach = (look.reach * px_scale).max(3.0 * sigma) / cell as f32 + 1.0;
    rayon::join(|| spread(&mut near_solid, cw, ch, reach), || spread(&mut near_removed, cw, ch, reach));
    let kinds: Vec<Cell> = sides
        .par_iter()
        .enumerate()
        .with_min_len(4096)
        .map(|(i, c)| {
            let pixels = (w - i % cw * cell).min(cell) * (h - i / cw * cell).min(cell);
            if at_edge(&near_removed, &near_solid, cw, ch, i) {
                Cell::Edge
            } else if c[4] as usize == pixels {
                Cell::Solid
            } else if !post && c[9] as usize == pixels {
                Cell::Removed
            } else {
                Cell::Mixed
            }
        })
        .collect();
    let area = (cell * cell) as f32;
    let filled = |side: usize, near_other: &[f32]| {
        let weigh = |(c, &n): (&[f32; SIDES], &f32)| weighted(&[c[side], c[side + 1], c[side + 2], c[side + 3], c[side + 4]], area, n);
        Field::filled(sides.par_iter().zip(near_other).with_min_len(4096).map(weigh).collect(), cw, ch)
    };
    let (stays, goes) = rayon::join(|| filled(0, &near_removed), || filled(5, &near_solid));
    // one value a cell, read as the coarse pictures are
    let near_removed = near_removed.as_chunks::<1>().0;
    let near_solid = near_solid.as_chunks::<1>().0;

    // marked before pass 2 rewrites any colour, since a patch reaches into the cells beside it
    let table = encode_table();
    matte.par_chunks_mut(w).enumerate().for_each(|(y, matte)| {
        let kinds = &kinds[y / cell * cw..][..cw];
        for (i, (matte, _)) in matte.chunks_mut(cell).zip(kinds).enumerate().filter(|(_, (_, k))| **k == Cell::Edge) {
            for (x, m) in matte.iter_mut().enumerate() {
                if *m >= 1.0 && flat(&img.px, w, i * cell + x, y, table) {
                    *m = FLAT;
                }
            }
        }
    });

    // pass 2: solve the edge and take the backing's share out of its colour
    let per_cell = 1.0 / cell as f32;
    // the coverage of one pixel; its colour is rewritten, its own coverage left as it was
    let pixel = |x: usize, y: usize, p: &mut [f32], m: f32| -> f32 {
        if m >= FLAT {
            return 1.0;
        }
        let Some(linear) = straight(p) else { return m };
        let (gx, gy) = ((x as f32 + 0.5) * per_cell - 0.5, (y as f32 + 0.5) * per_cell - 0.5);
        let at = At::new(cw, ch, gx, gy);
        let band = (at.read(near_removed)[0].min(at.read(near_solid)[0]) * 2.0).min(1.0);
        // away from the edge a solid pixel stays, and a removed one too unless Thin or Feather can bring it back
        if band <= 0.0 && (m >= 1.0 || (m <= 0.0 && !post)) {
            return m;
        }
        let v = into(linear);
        let back = at.read(&goes.px);
        let back = if back[3] > 0.0 { [back[0], back[1], back[2]] } else { look.backing };
        let front = at.read(&stays.px);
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
        // a pixel that is emptied keeps only the signs of its colour, which needs no curve
        if !post && a == 0.0 && front[3] > 0.0 && p[3] < 1e6 && front.iter().all(|v| v.abs() < 1e6) {
            for k in 0..3 {
                p[k] = 0.0f32.copysign(front[k]);
            }
            return a;
        }
        let colour: [f32; 3] = if a <= 0.0 && front[3] > 0.0 {
            // grown or feathered back, it shows what stays and not the backing
            [front[0], front[1], front[2]]
        } else {
            let thin_part = 1.0 - (a / 0.3).min(1.0);
            // Thin and Feather can raise this pixel's matte later, so the division by a small `a` must not stand
            // anywhere: it leans on what stays, or on the pixel's own colour where nothing does. Without them the
            // matte multiplies the division away, away from the edge too.
            let (to, lean) = match front[3] > 0.0 {
                true => ([front[0], front[1], front[2]], if post { thin_part } else { thin_part * band }),
                false => (v, if post { thin_part } else { 0.0 }),
            };
            std::array::from_fn(|k| {
                let u = ((v[k] - (1.0 - a) * back[k]) / a.max(1e-3)).max(0.0);
                u + (to[k] - u) * lean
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
        let kinds = &kinds[y / cell * cw..][..cw];
        for (i, ((px, matte), &kind)) in px.chunks_mut(cell * 4).zip(matte.chunks_mut(cell)).zip(kinds).enumerate() {
            let pixels = px.as_chunks_mut::<4>().0.iter_mut().zip(matte);
            match kind {
                Cell::Solid => {}
                Cell::Removed => {
                    for (p, m) in pixels {
                        for v in p {
                            *v *= *m;
                        }
                    }
                }
                Cell::Edge | Cell::Mixed => {
                    let edge = kind == Cell::Edge;
                    for (x, (p, m)) in pixels.enumerate() {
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
            }
        }
    };
    img.px.par_chunks_mut(w * 4).zip(matte.par_chunks_mut(w)).enumerate().for_each(|(y, (px, matte))| row(y, px, matte));
    if !post {
        pool::recycle_f32(matte);
        pool::recycle_f32(cells);
        return;
    }
    filter_covered(&mut matte, w, h, look.thin * px_scale, sigma, holes.into_inner().then_some(&img.px));
    img.px.par_chunks_mut(4).zip(matte.par_iter()).for_each(|(p, &a)| {
        if a < 1.0 && p[3] > 0.0 {
            for v in p {
                *v *= a;
            }
        }
    });
    pool::recycle_f32(matte);
    pool::recycle_f32(cells);
}

/// Thin, then Feather, on the matte. `holes`, the picture's pixels when some of them have no coverage, keeps those
/// out of both: they were transparent before the key, so no edge of the key lies there.
fn filter_covered(matte: &mut [f32], w: usize, h: usize, t: f32, sigma: f32, holes: Option<&Vec<f32>>) {
    let Some(px) = holes else {
        thin(matte, w, h, t);
        blur(matte, w, h, sigma);
        return;
    };
    let set = |matte: &mut [f32], value: f32| {
        matte.par_iter_mut().zip(px.par_chunks(4)).for_each(|(m, p)| {
            if straight(p).is_none() {
                *m = value;
            }
        });
    };
    // neutral for the smallest when shrinking, for the largest when growing
    set(matte, if t > 0.0 { 1.0 } else { 0.0 });
    thin(matte, w, h, t);
    if sigma.is_nan() || sigma <= 0.0 {
        return;
    }
    // the blur of the covered pixels' matte over the blur of the coverage
    set(matte, 0.0);
    let mut cover = pool::take_f32_overwritten(w * h);
    cover.par_iter_mut().zip(px.par_chunks(4)).for_each(|(c, p)| *c = f32::from(straight(p).is_some()));
    blur(matte, w, h, sigma);
    blur(&mut cover, w, h, sigma);
    matte.par_iter_mut().zip(cover.par_iter()).for_each(|(m, &c)| *m = if c > 0.0 { (*m / c).min(1.0) } else { 0.0 });
    pool::recycle_f32(cover);
}

/// Writes `m` into `out` with its rows as columns, a few at a time so that each row read is used for
/// all of them.
fn turn(m: &[f32], out: &mut [f32], w: usize, h: usize) {
    const BLOCK: usize = 16;
    out.par_chunks_mut(h * BLOCK).enumerate().for_each(|(i, columns)| {
        for (y, row) in m.chunks_exact(w).enumerate() {
            for (column, &v) in columns.chunks_exact_mut(h).zip(&row[i * BLOCK..]) {
                column[y] = v;
            }
        }
    });
}

/// The rows a filter takes at once.
const ROWS: usize = 16;

/// Runs `rows` over every row of `m`, `ROWS` of them at a time, then over every column.
fn both_ways<T: Default + Send>(m: &mut [f32], w: usize, h: usize, rows: impl Fn(&mut [f32], usize, &mut T) + Sync) {
    let pass = |m: &mut [f32], w: usize| m.par_chunks_mut(w * ROWS).for_each_init(T::default, |kept, r| rows(r, w, kept));
    pass(m, w);
    let mut columns = pool::take_f32_overwritten(m.len());
    turn(m, &mut columns, w, h);
    pass(&mut columns, h);
    turn(&columns, m, h, w);
    pool::recycle_f32(columns);
}

/// Shrinks (t > 0) or grows (t < 0) the matte by |t| pixels, fractions included.
fn thin(m: &mut [f32], w: usize, h: usize, t: f32) {
    let r = t.abs().min(1024.0);
    if r.is_nan() || r <= 0.0 {
        return;
    }
    let (n, part) = (r as usize, r.fract());
    let pick = move |a: f32, b: f32| if t > 0.0 { a.min(b) } else { a.max(b) };
    both_ways(m, w, h, |rows, w, kept: &mut (Vec<f32>, Vec<f32>)| {
        let (old, wider) = kept;
        for row in rows.chunks_mut(w) {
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
                wider.clear();
                wider.extend_from_slice(row);
                ring(wider, n + 1);
                for (v, &u) in row.iter_mut().zip(wider.iter()) {
                    *v += (u - *v) * part;
                }
            }
        }
    });
}

/// A Gaussian of `sigma` pixels as three running box means each way, their width a fraction. The
/// rows are worked side by side, each keeping its own running sum.
fn blur(m: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma.is_nan() || sigma <= 0.0 {
        return;
    }
    let r = (((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).min(4096.0);
    let (n, part) = (r as isize, r.fract());
    let k = 1.0 / (2.0 * r + 1.0);
    both_ways(m, w, h, |rows, w, kept: &mut (Vec<[f32; ROWS]>, Vec<[f32; ROWS]>)| {
        let (old, new) = kept;
        // the rows interleaved; where there are fewer than `ROWS` the rest stay empty
        old.clear();
        old.resize(w, [0.0; ROWS]);
        new.clear();
        new.resize(w, [0.0; ROWS]);
        for (lane, row) in rows.chunks(w).enumerate() {
            for (o, &v) in old.iter_mut().zip(row) {
                o[lane] = v;
            }
        }
        let last = w as isize - 1;
        for _ in 0..3 {
            let at = |i: isize| old[i.clamp(0, last) as usize];
            let mut sum: [f32; ROWS] = std::array::from_fn(|l| (-n..=n).map(|i| at(i)[l]).sum());
            for (x, v) in (0isize..).zip(new.iter_mut()) {
                let (before, after, gone) = (at(x - n - 1), at(x + n + 1), at(x - n));
                for l in 0..ROWS {
                    v[l] = ((sum[l] + part * (before[l] + after[l])) * k).clamp(0.0, 1.0);
                    sum[l] += after[l] - gone[l];
                }
            }
            std::mem::swap(old, new);
        }
        for (lane, row) in rows.chunks_mut(w).enumerate() {
            for (v, o) in row.iter_mut().zip(old.iter()) {
                *v = o[lane];
            }
        }
    });
}
