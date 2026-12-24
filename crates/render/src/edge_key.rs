//! Remove Fringe: a key that solves its soft edge from the colours beside it.
//!
//! A first matte says which pixels are surely kept and which surely removed. Their colours are
//! gathered on a coarse grid and filled into every cell, which gives for each pixel what stays
//! (F) and what goes (B) near it. Near both, a pixel's coverage is where its colour lies between
//! the two, and the share of B is taken out of its colour. Edge Thin and Edge Feather then work on
//! the matte. Values above white are never clamped. A pixel the solve leaves fully solid keeps its
//! colour; one that Edge Thin or Edge Feather brings back takes the kept colour.
//!
//! F from the grid can be the colour of some larger object, which must not make a thin part
//! see-through. So where the distance from the key is about the same a few pixels around as farther
//! out, the pixel is also solved against the colour close by, and the more solid answer counts.
//! Across a soft edge the distance still rises farther out, and the grid's F stays. This looks in
//! every direction, so a part with something farther from the key anywhere within 16 pixels, along
//! itself or across a gap of a pixel or two, can still be see-through at its outline; in linear light a dark part
//! beside a much brighter one can almost disappear there. Luma Key takes a grey, a colour not far off the greys (a
//! brown or a muted tone, a dark green or teal too), or a darker tone of the brighter object's own colour, with a
//! brightness between Cutoff and Threshold near that object for its soft edge, and shows it brighter than it was. With Key Out Brights this is mirrored: a
//! light tone near a darker object is shown darker.
//!
//! Color Key solves in linear light. Luma Key solves in display values, has its own first matte,
//! reaches farther and has no Thin or Feather.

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
    let look = Look { backing, tol, reach: REACH, thin: f(e, "thin", cx), feather: f(e, "feather", cx), px_scale: cx.px_scale, by_brightness: None };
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
    let look = Look { backing, tol: cut.max(0.02), reach: LUMA_REACH, thin: 0.0, feather: 0.0, px_scale: cx.px_scale, by_brightness: Some(invert) };
    let first = |c: [f32; 3]| {
        let l = encode(table, luma709(c[0], c[1], c[2]).max(0.0));
        let l = if invert { 1.0 - l } else { l };
        // white and black can be a rounding away from exact, here and after an earlier step: at the ends of the
        // sliders they must still be surely kept or removed, or there is no edge to solve
        let a = if l <= cut + 1e-4 {
            0.0
        } else if l >= th.max(cut + 1e-3) - 1e-4 {
            1.0
        } else {
            (l - cut) / (th - cut).max(1e-3)
        };
        (a, l.max(0.0))
    };
    solve(img, &look, first, |c| c.map(|v| encode(table, v)), |c| c.map(srgb_to_linear));
}

/// How far, in pixels of the source, the colour that stays is taken from close by, and how far out it is looked at to
/// tell a flat part from a soft edge.
const NEAR: f32 = 4.0;
const FAR: f32 = 16.0;
/// The side, in pixels, of the squares the colours close by are made for.
const TILE: usize = 128;
/// Distances from the key this close count as the same.
const SAME: f32 = 0.01;

/// What a square of 2 by 2 pixels holds of a flat part: its colour, the part's distance from the key, and its own
/// pixels' largest distance from it.
type Close = [f32; 5];

/// The mean colour of those of `of` whose flat part is about `most` from the key. The colours farthest from the key say
/// best what stays, so that a half covered pixel beside them hardly counts.
#[inline]
fn colour_of(of: impl Iterator<Item = Close> + Clone, most: f32) -> Option<[f32; 4]> {
    let of = of.filter(move |p| p[3] > 0.0 && (p[3] - most).abs() <= SAME);
    let own = of.clone().fold(0.0f32, |m, p| m.max(p[4]));
    if own <= 0.0 {
        return None;
    }
    let (mut sum, mut n) = ([0.0f32; 3], 0.0);
    for p in of {
        let square = (p[4] / own) * (p[4] / own);
        let weight = square * square * square * square;
        sum = std::array::from_fn(|k| sum[k] + p[k] * weight);
        n += weight;
    }
    Some([sum[0] / n, sum[1] / n, sum[2] / n, own])
}

/// What is known close by for a rectangle of pixels, one value for each square of 2 by 2.
struct Local {
    x: usize,
    y: usize,
    w: usize,
    squares: Vec<Close>,
    /// The distance of the flat part farthest from the key close by.
    near: Vec<f32>,
    /// How much the colour close by stands in for the one the grid gives.
    stands: Vec<f32>,
    /// How far "close by" goes, in squares.
    reach: usize,
}

impl Local {
    /// The colour close by the pixel at (x, y), and how much it stands in for the grid's colour. `grid` gives that
    /// colour's distance from the key where only a farther one than anything close by may be stood in for.
    #[inline]
    fn at(&self, x: usize, y: usize, grid: impl FnOnce() -> Option<f32>) -> Option<([f32; 3], f32)> {
        let (x, y) = (x.checked_sub(self.x)? / 2, y.checked_sub(self.y)? / 2);
        let i = y * self.w + x;
        let stands = *self.stands.get(i).filter(|&&s| x < self.w && s > 0.0)?;
        let near = self.near[i];
        let stands = stands * grid().map_or(1.0, |d| smoothstep(near, near + SAME / 4.0, d));
        if stands <= 0.0 {
            return None;
        }
        let (left, right) = (x.saturating_sub(self.reach), (x + self.reach + 1).min(self.w));
        let rows = y.saturating_sub(self.reach)..(y + self.reach + 1).min(self.stands.len() / self.w);
        let around = rows.flat_map(|y| self.squares[y * self.w + left..y * self.w + right].iter().copied());
        colour_of(around, near).map(|c| ([c[0], c[1], c[2]], stands))
    }
}

/// One step of growth, along the rows and then down the columns: each pixel of `open` takes the largest distance of
/// itself and its neighbours, the rest 0. Whole rows at a time, which the compiler can vectorise. `open` is 1 or 0.
fn grow_distances(v: &mut [f32], spare: &mut [f32], open: &[f32], w: usize) {
    for (out, row) in spare.chunks_mut(w).zip(v.chunks(w)) {
        out.copy_from_slice(row);
        for (o, &left) in out.iter_mut().skip(1).zip(row) {
            *o = o.max(left);
        }
        for (o, &right) in out.iter_mut().zip(row.iter().skip(1)) {
            *o = o.max(right);
        }
    }
    for (s, &open) in spare.iter_mut().zip(open) {
        *s *= open;
    }
    let h = v.len() / w;
    for (y, (out, open)) in v.chunks_mut(w).zip(open.chunks(w)).enumerate() {
        let [above, row, below] = [y.saturating_sub(1), y, (y + 1).min(h - 1)].map(|y| &spare[y * w..][..w]);
        for ((((o, &a), &b), &c), &open) in out.iter_mut().zip(above).zip(row).zip(below).zip(open) {
            *o = a.max(b).max(c) * open;
        }
    }
}

/// The planes `local_colours` works in, kept from one rectangle to the next.
#[derive(Default)]
struct Scratch {
    squares: Vec<f32>,
    open: Vec<f32>,
    grown: Vec<f32>,
    spare: Vec<f32>,
}

/// Luma Key's distance from its backing for a colour in display values.
fn brightness(shown: [f32; 3], invert: bool) -> f32 {
    let c = shown.map(srgb_to_linear);
    let l = encode(encode_table(), luma709(c[0], c[1], c[2]).max(0.0));
    if invert { 1.0 - l } else { l }
}

/// The colour that stays close by each pixel of the rectangle from (x0, y0) to (x1, y1). `dist` is each surely kept
/// pixel's distance from the key and 0 elsewhere. Only what fills a square of 2 by 2 counts, so that single noisy or
/// half covered pixels do not. What fills one is gathered by squares of 2 by 2, and its distance is grown `near` and
/// `far` of them through the squares that are not surely removed as a whole, so a gap of 1 or 2 pixels need not stop
/// it. The colour close by stands in where the two are about the same.
fn local_colours(
    img: &Image,
    dist: &[f32],
    matte: &[f32],
    [x0, y0, x1, y1]: [usize; 4],
    [near, far]: [usize; 2],
    into: impl Fn([f32; 3]) -> [f32; 3],
    scratch: &mut Scratch,
) -> Local {
    let Scratch { squares, open, grown, spare } = scratch;
    let (w, h) = (img.w, img.h);
    // the rectangle with what its growth can read, from an even row and column
    let (ax, ay) = (x0.saturating_sub(far * 2) & !1, y0.saturating_sub(far * 2) & !1);
    let (rw, rh) = ((x1 + far * 2).min(w) - ax, (y1 + far * 2).min(h) - ay);
    // the smallest of each square, by its top left pixel, from one above and left of the rectangle; then for each
    // pixel the largest of the four squares that hold it. Both in two halves, on whole rows
    let (bx, by) = (ax.saturating_sub(1), ay.saturating_sub(1));
    let (sw, sh) = (ax + rw - bx, ay + rh - by);
    squares.clear();
    squares.resize(sw * sh, 0.0);
    for (row, y) in squares.chunks_mut(sw).zip(by..) {
        let (top, bottom) = (&dist[y * w..][..w], &dist[(y + 1).min(h - 1) * w..][..w]);
        for ((o, &a), &b) in row.iter_mut().zip(&top[bx..]).zip(&bottom[bx..]) {
            *o = a.min(b);
        }
        let past = (bx + sw).min(w - 1);
        let past = top[past].min(bottom[past]);
        for i in 1..sw {
            row[i - 1] = row[i - 1].min(row[i]);
        }
        if let Some(last) = row.last_mut() {
            *last = last.min(past);
        }
    }
    for y in (1..sh).rev() {
        let (above, row) = squares.split_at_mut(y * sw);
        for (o, &a) in row.iter_mut().take(sw).zip(&above[(y - 1) * sw..]) {
            *o = o.max(a);
        }
    }
    for row in squares.chunks_mut(sw) {
        for i in (1..sw).rev() {
            row[i] = row[i].max(row[i - 1]);
        }
    }
    let (cw, ch) = (rw.div_ceil(2), rh.div_ceil(2));
    let mut v: Vec<Close> = vec![[0.0; 5]; cw * ch];
    open.clear();
    open.resize(cw * ch, 0.0);
    for (o, (v, open)) in v.iter_mut().zip(open.iter_mut()).enumerate() {
        let (x, y) = (ax + o % cw * 2, ay + o / cw * 2);
        // the square's pixels that are not surely removed: where each is, the largest of its squares and its distance
        let mut of = [(0, 0.0f32, 0.0f32); 4];
        let mut most = 0.0f32;
        for (k, of) in of.iter_mut().enumerate() {
            let (x, y) = (x + k % 2, y + k / 2);
            if x >= ax + rw || y >= ay + rh || matte[y * w + x] <= 0.0 {
                continue;
            }
            *open = 1.0;
            let (i, core) = (y * w + x, squares[(y - by) * sw + (x - bx)]);
            *of = (i, core, dist[i]);
            most = most.max(core);
        }
        if most <= 0.0 {
            continue;
        }
        let of_it = |core: f32| core > 0.0 && core >= most - SAME;
        let own = of.iter().filter(|p| of_it(p.1)).fold(0.0f32, |m, p| m.max(p.2));
        let (mut sum, mut n) = ([0.0f32; 3], 0.0);
        for &(i, _, far) in of.iter().filter(|p| of_it(p.1)) {
            if let Some(c) = straight(&img.px[i * 4..i * 4 + 4]) {
                let c = into(c);
                // as `colour_of` weighs them; alike in a flat patch, which is most of them
                let weight = if far == own { 1.0 } else { (far / own).powi(8) };
                sum = std::array::from_fn(|k| sum[k] + c[k] * weight);
                n += weight;
            }
        }
        if n > 0.0 {
            *v = [sum[0] / n, sum[1] / n, sum[2] / n, most, own];
        }
    }
    grown.clear();
    grown.extend(v.iter().map(|p| p[3]));
    spare.clear();
    spare.resize(cw * ch, 0.0);
    for _ in 0..near {
        grow_distances(grown, spare, open, cw);
    }
    let close = grown.clone();
    for _ in near..far {
        grow_distances(grown, spare, open, cw);
    }
    let stands = close.iter().zip(grown.iter()).map(|(&n, &f)| if n > 0.0 { 1.0 - smoothstep(SAME / 2.0, SAME * 1.5, f - n) } else { 0.0 }).collect();
    Local { x: ax, y: ay, w: cw, squares: v, near: close, stands, reach: near }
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
    /// Set where the distance from the key only rises from the backing to what stays, as brightness does, to whether it is
    /// darkness that rises. Then the grid's colour is a larger object's only where it is farther than anything close by.
    by_brightness: Option<bool>,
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
    // the distance of each surely kept pixel, 0 for the rest
    let mut dist = pool::take_f32_overwritten(w * h);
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
        .zip(dist.par_chunks_mut(w * cell))
        .for_each(|((((matte, cells), (solid, removed)), px), dist)| {
            cells.fill(0.0);
            for ((matte, px), dist) in matte.chunks_mut(w).zip(px.chunks(w * 4)).zip(dist.chunks_mut(w)) {
                // a cell's run of pixels at a time, its sums held close meanwhile
                let runs = matte.chunks_mut(cell).zip(dist.chunks_mut(cell)).zip(px.chunks(cell * 4));
                for (sides, ((matte, dist), px)) in cells.as_chunks_mut::<SIDES>().0.iter_mut().zip(runs) {
                    let mut stays: Side = [sides[0], sides[1], sides[2], sides[3], sides[4]];
                    let mut goes: Side = [sides[5], sides[6], sides[7], sides[8], sides[9]];
                    for ((m, kept), p) in matte.iter_mut().zip(dist).zip(px.as_chunks::<4>().0) {
                        let Some(c) = straight(p) else {
                            // the planes are used ones: every pixel is written
                            (*m, *kept) = (0.0, 0.0);
                            holes.store(true, Ordering::Relaxed);
                            continue;
                        };
                        let (a, d) = first(c);
                        *m = a;
                        *kept = if a >= 1.0 { d.min(4.0) } else { 0.0 };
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
        pool::recycle_f32(dist);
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
    let span = (TILE / cell).max(1);
    let across = cw.div_ceil(span);
    let steps = (NEAR * px_scale / 2.0).round().clamp(1.0, 8.0);
    let steps = [steps as usize, (FAR * px_scale / 2.0).round().clamp(steps + 1.0, 32.0) as usize];
    // The colours close by, for the squares that hold an edge, are made before pass 2 rewrites any colour, and
    // beside the grid's so that neither waits for the other
    let close_by = || -> Vec<Option<Local>> {
        (0..across * ch.div_ceil(span))
            .into_par_iter()
            .map_init(Scratch::default, |scratch, i| {
                let (left, top) = (i % across * span, i / across * span);
                let (mut lo, mut hi) = ([usize::MAX; 2], [0; 2]);
                for y in top..(top + span).min(ch) {
                    for x in left..(left + span).min(cw) {
                        if kinds[y * cw + x] == Cell::Edge {
                            lo = [lo[0].min(x), lo[1].min(y)];
                            hi = [hi[0].max(x + 1), hi[1].max(y + 1)];
                        }
                    }
                }
                (hi[0] > 0).then(|| {
                    let rect = [lo[0] * cell, lo[1] * cell, (hi[0] * cell).min(w), (hi[1] * cell).min(h)];
                    local_colours(img, &dist, &matte, rect, steps, &into, scratch)
                })
            })
            .collect()
    };
    let ((stays, goes), locals) = rayon::join(|| rayon::join(|| filled(0, &near_removed), || filled(5, &near_solid)), close_by);
    pool::recycle_f32(dist);
    // one value a cell, read as the coarse pictures are
    let near_removed = near_removed.as_chunks::<1>().0;
    let near_solid = near_solid.as_chunks::<1>().0;

    // pass 2: solve the edge and take the backing's share out of its colour
    let per_cell = 1.0 / cell as f32;
    // the coverage of one pixel; its colour is rewritten, its own coverage left as it was
    let pixel = |x: usize, y: usize, p: &mut [f32], m: f32| -> f32 {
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
        let mut front = at.read(&stays.px);
        // the coverage against `front`, the colour's share of the way from B to it before the ends are trimmed, and how
        // far the colour is one of those between the two
        let solve_for = |front: [f32; 4]| {
            let (mut a, mut share, mut like) = (m, 0.0, 1.0);
            if band > 0.0 && front[3] > 0.0 {
                let fb: [f32; 3] = std::array::from_fn(|k| front[k] - back[k]);
                let vb: [f32; 3] = std::array::from_fn(|k| v[k] - back[k]);
                let len = fb[0] * fb[0] + fb[1] * fb[1] + fb[2] * fb[2];
                if len > 1e-4 {
                    let s = ((vb[0] * fb[0] + vb[1] * fb[1] + vb[2] * fb[2]) / len).clamp(0.0, 1.0);
                    // how far the colour lies off the line from B to F: far off, it is something else
                    let off = ((0..3).map(|k| (vb[k] - s * fb[k]).powi(2)).sum::<f32>() / len).sqrt();
                    like = 1.0 - smoothstep(0.12, 0.35, off);
                    share = s;
                    let s = ((s - 0.02) / 0.96).clamp(0.0, 1.0);
                    a = m + (s - m) * like * band;
                }
            }
            (a, share, like)
        };
        let (mut a, mut share, mut like) = solve_for(front);
        // the colour close by counts only where it makes the pixel more solid: it is there for a part the grid gives a
        // larger object's colour, and must not make the darker parts of a textured subject see-through
        if band > 0.0
            && m > 0.0
            && a < 1.0
            && let Some((close, stands)) = locals[y / (span * cell) * across + x / (span * cell)]
                .as_ref()
                .and_then(|l| l.at(x, y, || look.by_brightness.map(|invert| brightness([front[0], front[1], front[2]], invert))))
        {
            let mixed: [f32; 4] = std::array::from_fn(|k| if k == 3 { 1.0 } else { front[k] + (close[k] - front[k]) * stands });
            let (other, other_share, other_like) = solve_for(mixed);
            if other > a {
                (front, a, share, like) = (mixed, other, other_share, other_like);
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
            // matte multiplies the division away, but only for colours solved in linear light. Solved in display
            // values, `out` turns a large quotient linear and so far larger, which the matte does not take back:
            // there the division stands only as far as the pixel is at an edge.
            let unmixed = match look.by_brightness {
                None => 1.0,
                Some(_) if front[3] > 0.0 => band,
                Some(_) => 0.0,
            };
            // by brightness, a colour off the line is neither divided nor mixed with what stays
            let like = if look.by_brightness.is_some() { like } else { 1.0 };
            let (to, lean) = match front[3] > 0.0 {
                true => ([front[0], front[1], front[2]], if post { thin_part } else { thin_part * band }),
                false => (v, if post { thin_part } else { 0.0 }),
            };
            std::array::from_fn(|k| {
                let mut u = ((v[k] - (1.0 - a) * back[k]) / a.max(1e-3)).max(0.0);
                // a colour off the line from B to F has a small coverage, and the division would lift one of its
                // channels far above both what it was and what stays. Trimming the ends of the share lets an honest
                // edge go a little above F, hence the ratio
                if look.by_brightness.is_some() {
                    u = u.min(v[k].max(front[k] * (share / a.max(1e-3)).max(1.0)));
                }
                let u = v[k] + (u - v[k]) * unmixed * like;
                u + (to[k] - u) * lean * like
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
        // the blur's running sum leaves a solid matte a rounding short of 1
        if a < 1.0 - 1e-6 && p[3] > 0.0 {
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
