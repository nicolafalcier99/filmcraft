//! Colour, keying and matte effects.

use filmcraft_color::{Matrix, hsl_to_rgb, rgb_to_hsl, rgb_to_ycbcr};
use filmcraft_project::EffectInstance;
use filmcraft_project::effect::LIGHT_IDS;
use rayon::prelude::*;

use super::logo_edges::{self, Px};
use super::{Affine, FxCtx, Image, Vec2, blur_plane, bv, chv, cv, dec, enc, fv, lin, luma, pv, smoothstep};

/// Lighting Effects: up to five directional / omni / spot lights, ambience, gloss and a bump map
/// from the layer's own luminance.
pub fn lighting(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    struct L {
        kind: u32,
        color: [f32; 3],
        c: Vec2,
        major: f64,
        minor: f64,
        rot: (f64, f64),
        intensity: f32,
        focus: f32,
    }
    let diag = (img.w as f64).hypot(img.h as f64);
    let lights: Vec<L> = LIGHT_IDS
        .iter()
        .map(|ids| L {
            kind: chv(e, ids[0]),
            color: lin(cv(e, ids[1], cx)),
            c: pv(e, ids[2], cx, img),
            major: (fv(e, ids[3], cx) as f64 / 100.0 * diag).max(1.0),
            minor: (fv(e, ids[4], cx) as f64 / 100.0 * diag).max(1.0),
            rot: (fv(e, ids[5], cx) as f64).to_radians().sin_cos(),
            intensity: fv(e, ids[6], cx) / 20.0,
            focus: fv(e, ids[7], cx) / 100.0,
        })
        .filter(|l| l.kind != 0)
        .collect();
    let amb = lin(cv(e, "ambient_color", cx)).map(|v| v * fv(e, "ambient", cx) / 100.0);
    let gloss = fv(e, "gloss", cx) / 100.0;
    let material = (fv(e, "material", cx) / 100.0 + 1.0) / 2.0;
    let exposure = 2f32.powf(fv(e, "exposure", cx) / 100.0 * 2.0);
    let bump = fv(e, "bump_height", cx) / 100.0 * 4.0;
    let white_high = bv(e, "white_high");
    let src = img.clone();
    let lum = |x: isize, y: isize| {
        let p = src.get_clamped(x, y);
        let l = luma(Image::unpremul(p));
        if white_high { l } else { 1.0 - l }
    };
    let w = img.w;
    img.px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let p = &mut row[x * 4..x * 4 + 4];
            if p[3] <= 1e-6 {
                continue;
            }
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let (gx, gy) = if bump != 0.0 {
                (
                    (lum(x as isize + 1, y as isize) - lum(x as isize - 1, y as isize)) * bump,
                    (lum(x as isize, y as isize + 1) - lum(x as isize, y as isize - 1)) * bump,
                )
            } else {
                (0.0, 0.0)
            };
            let mut light = amb;
            let mut spec = [0.0f32; 3];
            for l in &lights {
                let (dx, dy) = (px - l.c.x, py - l.c.y);
                let (s, c) = l.rot;
                let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
                let fall = match l.kind {
                    1 => 1.0,
                    2 => {
                        let d = ((dx * dx + dy * dy).sqrt() / l.major) as f32;
                        (1.0 - d).max(0.0).powi(2)
                    }
                    _ => {
                        let d = ((u / l.major).powi(2) + (v / l.minor).powi(2)).sqrt() as f32;
                        1.0 - smoothstep(l.focus * 0.95, 1.0, d)
                    }
                };
                // bump shading: light direction in the image plane (towards the light), tilted 45°
                let (lx, ly) = if l.kind == 1 { (l.rot.1 as f32, l.rot.0 as f32) } else { (-dx as f32, -dy as f32) };
                let ln = (lx * lx + ly * ly).sqrt().max(1e-6);
                let shade = (1.0 - (gx * lx + gy * ly) / ln).max(0.0);
                for k in 0..3 {
                    light[k] += l.color[k] * l.intensity * fall * shade;
                    spec[k] += l.color[k] * gloss.max(0.0) * fall.powi(8) * l.intensity.max(0.0);
                }
            }
            let c = Image::unpremul([p[0], p[1], p[2], p[3]]);
            for k in 0..3 {
                let s = spec[k] * (1.0 - material) + spec[k] * c[k] * material;
                let v = ((c[k] * light[k] + s) * exposure).max(0.0);
                p[k] = v * p[3];
            }
        }
    });
}

/// ASC CDL (v1.2): clamp(in × slope + offset)^power per channel, then saturation (Rec. 709 luma),
/// on display-encoded values (`gpufx::FxOp::AscCdl`).
pub(crate) fn cdl(c: [f32; 3], s: [f32; 3], o: [f32; 3], p: [f32; 3], sat: f32) -> [f32; 3] {
    let mut v = [0.0; 3];
    for k in 0..3 {
        v[k] = (c[k] * s[k] + o[k]).clamp(0.0, 1.0).powf(p[k].max(0.0));
    }
    let l = luma(v);
    v.map(|q| (l + sat * (q - l)).clamp(0.0, 1.0))
}

#[allow(unused_imports)]
pub(crate) use crate::gpufx::limit;

/// Logo Cutout: removes a flat white/black/custom background by un-multiplying it — the alpha of
/// a pixel is how far it is from the background towards the gamut edge, and the colour is
/// recovered as if it had been composited over that background (Remove Fringe).
///
/// With Keep Logo Colors as well, only partly transparent pixels lose their share of the background, and narrow edges
/// take the colour of the part beside them ([`logo_edges`]); a solid pixel inside stays as it came, values above white
/// included. An instance saved without that switch has it off.
pub fn logo_cutout(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let bg = match chv(e, "background") {
        0 => [1.0; 3],
        1 => [0.0; 3],
        _ => {
            let c = cv(e, "color", cx);
            [c[0], c[1], c[2]]
        }
    };
    let th = fv(e, "threshold", cx) / 100.0;
    let soft = (fv(e, "softness", cx) / 100.0).max(1e-3);
    let unmult = bv(e, "unmultiply");
    let invert = bv(e, "invert");
    let alpha = |far: f32| ((far - th) / ((1.0 - th).max(1e-3) * soft)).clamp(0.0, 1.0);
    // the background's share taken out of `v`, which holds `share` of logo
    let unmixed = |v: [f32; 3], share: f32| [0, 1, 2].map(|k| (bg[k] + (v[k] - bg[k]) / share).clamp(0.0, 1.0));
    let keeps = e.param("keep_colors").and_then(|p| p.value.as_bool()) == Some(true);
    if keeps && unmult && !invert {
        let (w, h) = (img.w, img.h);
        let px: Vec<Px> = img
            .px
            .par_chunks(4)
            .map(|p| {
                if p[3] <= 1e-6 {
                    return Px::default();
                }
                let v = enc(Image::unpremul([p[0], p[1], p[2], p[3]]));
                let far = logo_edges::distance(v, bg);
                Px { v, far, alpha: alpha(far) }
            })
            .collect();
        let own = |p: &Px| if p.alpha < 1.0 && p.far > 1e-4 { unmixed(p.v, p.alpha.max(p.far)) } else { p.v };
        // at Threshold 0 and Softness 100 the alpha is the distance, and each pixel's own share is right
        let edges = if th <= 0.0 && soft >= 1.0 { vec![None; px.len()] } else { logo_edges::colours(w, h, &px, bg, cx.px_scale, own) };
        img.px.par_chunks_mut(4).zip(&px).zip(edges).for_each(|((p, q), edge)| {
            if p[3] <= 1e-6 || (q.alpha >= 1.0 && edge.is_none()) {
                return;
            }
            let mut col = own(q);
            if let Some((c, share)) = edge {
                col = [0, 1, 2].map(|k| col[k] + (c[k] - col[k]) * share);
            }
            let l = dec(col);
            let na = q.alpha * p[3];
            p.copy_from_slice(&[l[0] * na, l[1] * na, l[2] * na, na]);
        });
        return;
    }
    img.px.par_chunks_mut(4).for_each(|p| {
        if p[3] <= 1e-6 {
            return;
        }
        let v = enc(Image::unpremul([p[0], p[1], p[2], p[3]]));
        let a0 = logo_edges::distance(v, bg);
        let mut a = alpha(a0);
        if invert {
            a = 1.0 - a;
        }
        let col = if unmult && a0 > 1e-4 && !invert { unmixed(v, a0) } else { v };
        let l = dec(col);
        let na = a * p[3];
        p.copy_from_slice(&[l[0] * na, l[1] * na, l[2] * na, na]);
    });
}

/// Ultra Key: a colour-difference keyer working in Y′CbCr against the key colour's chroma, with
/// Premiere's matte generation, cleanup, spill suppression and colour correction stages.
pub fn ultra_key(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let kc = cv(e, "key_color", cx);
    let k = rgb_to_ycbcr(kc[0], kc[1], kc[2], Matrix::Bt709);
    let kmag2 = (k[1] * k[1] + k[2] * k[2]).max(1e-6);
    let setting = chv(e, "setting");
    let preset = filmcraft_project::effect::ultra_key_setting(setting);
    // a preset gives the sliders its values, except those the user animated
    let animated = |id: &str| e.param(id).is_some_and(filmcraft_project::Param::is_animated);
    let row = |id: &str| preset?.iter().find(|(k, _)| *k == id).map(|(_, v)| *v as f32);
    let pf = |id: &str, own: f32| if animated(id) { own } else { row(id).unwrap_or(own) };
    let transparency = pf("transparency", fv(e, "transparency", cx)) / 100.0;
    let highlight = pf("highlight", fv(e, "highlight", cx)) / 100.0;
    let shadow = pf("shadow", fv(e, "shadow", cx)) / 100.0;
    let tol = 0.08 + pf("tolerance", fv(e, "tolerance", cx)) / 100.0 * 0.5;
    let pedestal = (pf("pedestal", fv(e, "pedestal", cx)) / 100.0 * 0.3).min(0.9);
    let gain = 1.0 + 2.0 * transparency;
    let output = chv(e, "output");
    let dom = if kc[1] >= kc[0] && kc[1] >= kc[2] {
        1
    } else if kc[2] >= kc[0] {
        2
    } else {
        0
    };
    // matte
    let n = img.w * img.h;
    let mut alpha = vec![1.0f32; n];
    alpha.par_iter_mut().zip(img.px.par_chunks(4)).for_each(|(a, p)| {
        if p[3] <= 1e-6 {
            *a = 0.0;
            return;
        }
        let v = enc(Image::unpremul([p[0], p[1], p[2], p[3]]));
        let y = rgb_to_ycbcr(v[0], v[1], v[2], Matrix::Bt709);
        let proj = (y[1] * k[1] + y[2] * k[2]) / kmag2;
        let perp = ((y[1] - proj * k[1]).powi(2) + (y[2] - proj * k[2]).powi(2)).sqrt() / kmag2.sqrt();
        let keyness = proj.clamp(0.0, 1.5) * (1.0 - smoothstep(0.0, tol, perp));
        let mut m = (1.0 - keyness * gain).clamp(0.0, 1.0);
        m += (y[0] - k[0]).max(0.0) * highlight * 2.0 * keyness.min(1.0);
        m += (k[0] - y[0]).max(0.0) * shadow * 2.0 * keyness.min(1.0);
        *a = ((m.clamp(0.0, 1.0) - pedestal) / (1.0 - pedestal)).clamp(0.0, 1.0);
    });
    // cleanup
    let spill = pf("spill", fv(e, "spill", cx)) / 100.0;
    let choke = pf("choke", fv(e, "choke", cx)) / 100.0;
    let soften = pf("soften", fv(e, "soften", cx)) / 100.0;
    let contrast = pf("contrast", fv(e, "contrast", cx)) / 100.0;
    let mid = pf("mid_point", fv(e, "mid_point", cx)) / 100.0;
    // the blur of Choke and Soften thins the matte along the border of the picture too, where nothing is screen
    let unblurred = (spill > 0.0 && (choke > 0.0 || soften > 0.0)).then(|| alpha.clone());
    // Choke takes away what is under its level
    let choked = |a: f32| ((a - choke * 0.5) / (1.0 - choke * 0.5)).clamp(0.0, 1.0);
    if choke > 0.0 {
        let r = (choke * 4.0 * cx.px_scale).max(0.5);
        let b = blur_plane(&alpha, img.w, img.h, r);
        alpha.par_iter_mut().zip(b.par_iter()).for_each(|(a, &bb)| *a = a.min(choked(bb)));
    }
    if soften > 0.0 {
        alpha = blur_plane(&alpha, img.w, img.h, soften * 10.0 * cx.px_scale);
    }
    // Contrast can make a pixel opaque that the key thinned: its colour is still part screen
    let thinned = (contrast > 0.0 && spill > 0.0).then(|| alpha.clone());
    let contrasted = |a: f32| if contrast > 0.0 { ((a - mid) * (1.0 + contrast * 4.0) + mid).clamp(0.0, 1.0) } else { a };
    if contrast > 0.0 {
        alpha.par_iter_mut().for_each(|a| *a = contrasted(*a));
    }
    // spill suppression + colour correction on the foreground
    let desat = pf("desaturate", fv(e, "desaturate", cx)) / 100.0;
    let range = pf("range", fv(e, "range", cx)) / 100.0;
    let sluma = pf("spill_luma", fv(e, "spill_luma", cx)) / 100.0;
    let (cc_s, cc_h, cc_l) = (fv(e, "cc_saturation", cx) / 100.0, fv(e, "cc_hue", cx) / 360.0, fv(e, "cc_luminance", cx) / 100.0);
    let cc = (cc_s - 1.0).abs() > 1e-4 || cc_h.abs() > 1e-6 || (cc_l - 1.0).abs() > 1e-4;
    // what is left of a pixel where the matte and the levels of Choke and Contrast removed it, not only the
    // blur of Choke and Soften
    let left = |i: usize| unblurred.as_ref().map_or(alpha[i], |u| alpha[i].max(contrasted(choked(u[i]))));
    let near = if spill > 0.0 { NearRemoved::new(img, left, cx) } else { None };
    let w = img.w.max(1);
    img.px.par_chunks_mut(w * 4).zip(alpha.par_chunks(w)).enumerate().for_each(|(y, (row, matte))| {
        for (x, (p, &a)) in row.as_chunks_mut::<4>().0.iter_mut().zip(matte).enumerate() {
            let src_a = p[3];
            if output == 1 {
                let g = filmcraft_color::srgb_to_linear(a);
                p.copy_from_slice(&[g * src_a, g * src_a, g * src_a, src_a]);
                continue;
            }
            // the share of the picture's own coverage that stays
            let kept = if output == 2 { 1.0 } else { a };
            let na = kept * src_a;
            if na <= 0.0 {
                p.fill(0.0);
                continue;
            }
            // spill goes only where the key took part of a pixel away, before Contrast or after it,
            // next to what it or a key before it removed: not at all where the pixel was opaque all along, fully from
            // 2 % removed, as the fringe of a screen is green long before the matte takes much of it
            let least = thinned.as_ref().and_then(|t| t.get(y * w + x)).map_or(a, |t| t.min(a));
            let weight = match &near {
                Some(near) if least < 1.0 => ((1.0 - least) * 50.0).min(1.0) * near.at(x, y),
                _ => 0.0,
            };
            if weight <= 0.0 && !cc {
                // the colour is not touched: scale the premultiplied value, above white and all
                for c in &mut p[..3] {
                    *c *= kept;
                }
                p[3] = na;
                continue;
            }
            let mut v = enc(Image::unpremul([p[0], p[1], p[2], p[3]]));
            let (o1, o2) = (v[(dom + 1) % 3], v[(dom + 2) % 3]);
            let limit = o1.max(o2) * (1.0 - range) + (o1 + o2) * 0.5 * range;
            let excess = (v[dom] - limit).max(0.0);
            if excess > 0.0 && weight > 0.0 {
                // Luma gives back brightness, and no channel more than white or what the footage had
                let top = v[0].max(v[1]).max(v[2]).max(1.0);
                let l0 = luma(v);
                v[dom] -= excess * spill * weight;
                let lm = luma(v);
                v = v.map(|q| lm + (q - lm) * (1.0 - desat * weight * (excess * 4.0).min(1.0)));
                let comp = (l0 - lm) * sluma;
                v = v.map(|q| (q + comp).min(top));
            }
            let l = if cc {
                let mut h = rgb_to_hsl(v[0].clamp(0.0, 1.0), v[1].clamp(0.0, 1.0), v[2].clamp(0.0, 1.0));
                h[0] = (h[0] + cc_h).rem_euclid(1.0);
                h[1] = (h[1] * cc_s).clamp(0.0, 1.0);
                h[2] = (h[2] * cc_l).clamp(0.0, 1.0);
                dec(hsl_to_rgb(h[0], h[1], h[2]))
            } else {
                v.map(|q| filmcraft_color::srgb_to_linear(q.max(0.0)))
            };
            p.copy_from_slice(&[l[0] * na, l[1] * na, l[2] * na, na]);
        }
    });
}

/// How close each pixel is to a part the key removed, on a coarse grid over the picture. The reach is
/// the same share of the picture at every resolution of a shot; the grid is not, as its cells are whole
/// pixels.
struct NearRemoved {
    /// About 1 at the rim of a removed part, falling evenly with the distance to 0 at the part's reach. That
    /// is the side of the largest square that fits into the part, about, and up to one and a half times as
    /// much beside a long narrow one: a few removed leaves must not dull all the green around them.
    near: Vec<f32>,
    w: usize,
    h: usize,
    cell: usize,
}

impl NearRemoved {
    /// Cells along the picture's longer side, about: each is a whole number of pixels wide, 4 at 1920
    /// and 8 at 3840.
    const CELLS: usize = 480;
    /// How far the largest removed parts reach from their rim, as a share of the longer side: 160 pixels at
    /// 1920, for a square as large. The suppression works in full to half of it, past the middle of an edge that motion or defocus
    /// spreads over 200 pixels.
    const REACH: f32 = 1.0 / 12.0;
    /// From one size of square looked for to the next: small steps, so that the reach grows with the removed
    /// part and not in jumps. Each size costs one more [`spread`].
    const NEXT_SIDE: f32 = 1.25;
    /// The removed area, as a share of the square's, for it to count at all and to count in full: some
    /// pixels of a grainy screen stay, and a part a little smaller than the square counts in part.
    const FILLED: (f32, f32) = (0.7, 0.95);
    /// The same for the smallest square, a single cell, that finds the parts too small for any other: a quarter
    /// of it is as good as all of it, as a hole of a few pixels has a fringe like any other. One noisy
    /// pixel does less where a cell has more than four.
    const SPECK_FILLED: (f32, f32) = (0.0, 0.25);
    /// The reach of such a part, in cells.
    const SPECK_REACH: f32 = 2.0;

    /// From what the key leaves of each pixel of `img` (`left`); `None` when nothing was removed. A pixel
    /// counts as removed when less than an eighth of it stays, in full at three quarters of an eighth, and
    /// only to the share the picture takes of the effect there ([`FxCtx::reach`]): outside a mask it stays.
    /// One that was transparent before counts only when a key can have removed it ([`FxCtx::after_key`]), and
    /// whatever the effect's own masks cover; the source's own transparency does not count otherwise.
    fn new(img: &Image, left: impl Fn(usize) -> f32 + Sync, cx: &FxCtx) -> Option<Self> {
        let long = img.w.max(img.h);
        let cell = (long as f32 / Self::CELLS as f32).round().max(1.0) as usize;
        let (w, h) = (img.w.div_ceil(cell), img.h.div_ceil(cell));
        let mut gone = vec![0.0f32; w * h];
        gone.par_chunks_mut(w.max(1)).enumerate().for_each(|(gy, row)| {
            for (gx, out) in row.iter_mut().enumerate() {
                let (mut sum, mut n) = (0.0f32, 0u32);
                for y in gy * cell..((gy + 1) * cell).min(img.h) {
                    for x in gx * cell..((gx + 1) * cell).min(img.w) {
                        let i = y * img.w + x;
                        if img.px[i * 4 + 3] > 1e-6 {
                            let part = (4.0 - 32.0 * left(i)).clamp(0.0, 1.0);
                            sum += if part > 0.0 { part * cx.reach.at(i) } else { 0.0 };
                        } else if cx.after_key {
                            sum += cx.reach.transparent(i);
                        }
                        n += 1;
                    }
                }
                *out = sum / n.max(1) as f32;
            }
        });
        if gone.iter().all(|v| *v <= 0.0) {
            return None;
        }
        let largest = Self::REACH * long as f32 / cell as f32;
        let sides = std::iter::successors(Some(largest), |s| Some(s / Self::NEXT_SIDE)).take_while(|s| *s >= 2.0);
        let mut squares: Vec<_> = sides.map(|s| (s, s, Self::FILLED)).collect();
        squares.push((1.0, Self::SPECK_REACH, Self::SPECK_FILLED));
        let sums = sums(&gone, w, h);
        let near =
            squares.par_iter().filter_map(|&(side, reach, filled)| Self::near_squares(&gone, &sums, w, h, side, reach, filled)).reduce_with(|mut a, b| {
                a.iter_mut().zip(&b).for_each(|(a, b)| *a = a.max(*b));
                a
            })?;
        Some(Self { near, w, h, cell })
    }

    /// `near` of the removed squares of `side` cells, which reach `reach` cells, from the share that is `gone`
    /// of each cell and its [`sums`]; `None` when there are none. A square counts from the first share of
    /// `filled` on, in full from the second.
    fn near_squares(gone: &[f32], sums: &[f64], w: usize, h: usize, side: f32, reach: f32, filled: (f32, f32)) -> Option<Vec<f32>> {
        // A removed square seldom lies on whole cells, but a window at least one cell larger holds all of it wherever it
        // lies. These are the windows that touch the picture, by their last column and row; only those with
        // their middle in the picture count, and of these the part inside: a screen does not end at the border.
        let window = side.ceil() as usize + 1;
        let (cols, rows) = (w + window - 1, h + window - 1);
        let inside = |end: usize, len: usize| {
            let twice = 2 * (end + 1);
            (window..=2 * len + window).contains(&twice).then(|| ((end + 1).saturating_sub(window), (end + 1).min(len)))
        };
        let across: Vec<_> = (0..cols).map(|x| inside(x, w)).collect();
        let larger = (window * window) as f32 / (side * side);
        let mut squares = vec![0.0f32; cols * rows];
        squares.par_chunks_mut(cols).enumerate().for_each(|(y, row)| {
            let Some((y0, y1)) = inside(y, h) else { return };
            for (out, across) in row.iter_mut().zip(&across) {
                let Some((x0, x1)) = *across else { continue };
                let at = |x: usize, y: usize| sums[y * (w + 1) + x];
                let share = (at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0)) as f32 * larger / ((x1 - x0) * (y1 - y0)) as f32;
                *out = ((share - filled.0) / (filled.1 - filled.0)).clamp(0.0, 1.0);
            }
        });
        if squares.iter().all(|v| *v <= 0.0) {
            return None;
        }
        // for each cell the best of the windows it lies in
        squares.par_chunks_mut(cols).for_each(|row| best_ahead(row, 1, window));
        best_ahead(&mut squares, cols, window);
        // The rim lies inside its cell, as far in as the cell is removed: half a cell from the middle of a
        // whole one. So the distance does not jump by a cell when the picture moves by a pixel.
        let mut near: Vec<f32> = squares
            .chunks(cols)
            .zip(gone.chunks(w))
            .flat_map(|(best, gone)| best.iter().zip(gone).map(|(b, g)| if *b > 0.0 && *g > 0.0 { (b + (g - 0.5) / reach).max(0.0) } else { 0.0 }))
            .collect();
        spread(&mut near, w, h, 1.0 / reach);
        Some(near)
    }

    /// The share of the suppression at a pixel: 1 up to half the reach of a removed part, 0 from the reach
    /// on.
    #[inline]
    fn at(&self, x: usize, y: usize) -> f32 {
        let fx = ((x as f32 + 0.5) / self.cell as f32 - 0.5).clamp(0.0, (self.w - 1) as f32);
        let fy = ((y as f32 + 0.5) / self.cell as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let s = |x: usize, y: usize| self.near[y * self.w + x];
        let top = s(x0, y0) + (s(x1, y0) - s(x0, y0)) * tx;
        let bottom = s(x0, y1) + (s(x1, y1) - s(x0, y1)) * tx;
        ((top + (bottom - top) * ty) * 2.0).min(1.0)
    }
}

/// For every corner of the cells of a `w`×`h` plane, the sum of the values above and left of it, in rows of
/// `w + 1`.
fn sums(plane: &[f32], w: usize, h: usize) -> Vec<f64> {
    let mut sums = vec![0.0f64; (w + 1) * (h + 1)];
    for (y, row) in plane.chunks(w).enumerate() {
        let mut line = 0.0;
        for (x, v) in row.iter().enumerate() {
            line += f64::from(*v);
            sums[(y + 1) * (w + 1) + x + 1] = sums[y * (w + 1) + x + 1] + line;
        }
    }
    sums
}

/// Every value becomes the largest of itself and the `n - 1` that follow it in steps of `step`.
fn best_ahead(v: &mut [f32], step: usize, n: usize) {
    let mut have = 1;
    while have < n {
        let more = have.min(n - have);
        let mut rest = &mut *v;
        while rest.len() > more * step {
            let (here, ahead) = rest.split_at_mut(more * step);
            here.iter_mut().zip(ahead.iter()).for_each(|(a, b)| *a = a.max(*b));
            rest = ahead;
        }
        have += more;
    }
}

/// Every value of the `w`×`h` plane spread over its neighbourhood: each cell gets the largest of what
/// the others hold less `step` for every cell of distance (straight and diagonal steps, in two passes).
fn spread(plane: &mut [f32], w: usize, h: usize, step: f32) {
    let diagonal = step * std::f32::consts::SQRT_2;
    let mut pass = |order: &mut dyn Iterator<Item = usize>, back: bool| {
        for i in order {
            let (x, y) = (i % w, i / w);
            // the neighbours this pass has been to: the row before (after, on the way back) and the
            // cell beside
            let beside = if back { (x + 1 < w).then(|| i + 1) } else { (x > 0).then(|| i - 1) };
            let row = if back { (y + 1 < h).then(|| i + w) } else { (y > 0).then(|| i - w) };
            let mut best = plane[i];
            if let Some(j) = beside {
                best = best.max(plane[j] - step);
            }
            if let Some(j) = row {
                best = best.max(plane[j] - step);
                if x > 0 {
                    best = best.max(plane[j - 1] - diagonal);
                }
                if x + 1 < w {
                    best = best.max(plane[j + 1] - diagonal);
                }
            }
            plane[i] = best;
        }
    };
    pass(&mut (0..w * h), false);
    pass(&mut (0..w * h).rev(), true);
}

/// Track Matte Key: multiplies the layer by another video track's alpha or luma (sampled where
/// the layer lands in the frame).
pub fn track_matte(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let idx = chv(e, "matte") as usize;
    if idx == 0 {
        return;
    }
    let Some(env) = cx.env else { return };
    let Some(matte) = env.track(idx - 1) else { return };
    apply_matte(img, &matte, &env.layer_to_output(), chv(e, "composite") == 1, bv(e, "reverse"));
}

/// Multiply `img` (layer pixels) by `matte` (output pixels) mapped through `m`.
pub(crate) fn apply_matte(img: &mut Image, matte: &Image, m: &Affine, use_luma: bool, reverse: bool) {
    let w = img.w;
    img.px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let o = m.apply(Vec2::new(x as f64 + 0.5, y as f64 + 0.5));
            let s = matte.sample_bilinear(o.x as f32, o.y as f32);
            let mut v = if use_luma { filmcraft_color::linear_to_srgb(luma([s[0], s[1], s[2]]).clamp(0.0, 1.0)) } else { s[3] };
            if reverse {
                v = 1.0 - v;
            }
            for c in &mut row[x * 4..x * 4 + 4] {
                *c *= v.clamp(0.0, 1.0);
            }
        }
    });
}

/// Cineon Converter (Kodak Cineon printing-density model, film gamma 0.6, 0.002 density / code).
pub fn cineon(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let mode = chv(e, "conversion");
    let black = fv(e, "black10", cx);
    let white = fv(e, "white10", cx).max(black + 1.0);
    let ib = fv(e, "black_internal", cx) / 255.0;
    let iw = fv(e, "white_internal", cx) / 255.0;
    let gamma = fv(e, "gamma", cx).max(0.1);
    let roll = fv(e, "rolloff", cx) / 255.0;
    let cin = CineonParams { mode, black, white, ib, iw, gamma, roll };
    img.map_rgb(|c, _, _| dec(enc(c).map(|v| cineon_value(v, &cin))));
}

/// Cineon conversion settings: direction (`mode`), 10-bit black and white points, the internal
/// black and white, film gamma and highlight rolloff.
#[derive(Clone, Copy)]
pub(crate) struct CineonParams {
    pub mode: u32,
    pub black: f32,
    pub white: f32,
    pub ib: f32,
    pub iw: f32,
    pub gamma: f32,
    pub roll: f32,
}

pub(crate) fn cineon_value(v: f32, p: &CineonParams) -> f32 {
    let CineonParams { mode, black, white, ib, iw, gamma, roll } = *p;
    let k = 0.002 / 0.6;
    let offset = 10f32.powf((black - white) * k);
    match mode {
        0 => {
            let code = v * 1023.0;
            let linv = ((10f32.powf((code - white) * k) - offset) / (1.0 - offset)).max(0.0);
            let mut o = linv.powf(1.0 / gamma);
            o = ib + o * (iw - ib);
            let r0 = 1.0 - roll;
            if roll > 1e-4 && o > r0 {
                o = r0 + roll * (1.0 - (-(o - r0) / roll).exp());
            }
            o.clamp(0.0, 1.0)
        }
        1 => {
            let d = ((v - ib) / (iw - ib).max(1e-4)).clamp(0.0, 1.0);
            let linv = d.powf(gamma);
            let code = white + (linv * (1.0 - offset) + offset).max(1e-6).log10() / k;
            (code / 1023.0).clamp(0.0, 1.0)
        }
        _ => {
            let code = v * 1023.0;
            (((code - black) / (white - black)) * (685.0 - 95.0) + 95.0) / 1023.0
        }
    }
}

/// Noise (and Noise (Legacy)): per-frame random noise added in display space, with grain size.
pub fn noise(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let amt = fv(e, "amount", cx) / 100.0;
    if amt <= 0.0 {
        return;
    }
    let colored = bv(e, "color");
    let clip = bv(e, "clip");
    let grain = (fv(e, "grain_size", cx).max(1.0) * cx.px_scale).max(1.0);
    let frame = crate::effects::noise_frame_seed(cx);
    let w = img.w;
    img.px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let p = &mut row[x * 4..x * 4 + 4];
            let a = p[3];
            if a <= 0.0 {
                continue;
            }
            let (gx, gy) = ((x as f32 / grain) as usize, (y as f32 / grain) as usize);
            let h = |z: u64| crate::effects::hash3(gx, gy, z) - 0.5;
            let n0 = h(frame);
            let ns = if colored { [n0, h(frame + 7777), h(frame + 99_991)] } else { [n0; 3] };
            let c = enc([p[0] / a, p[1] / a, p[2] / a]);
            let mut o = [c[0] + ns[0] * amt, c[1] + ns[1] * amt, c[2] + ns[2] * amt];
            if clip {
                o = o.map(|v| v.clamp(0.0, 1.0));
            }
            let o = dec(o);
            p[0] = o[0] * a;
            p[1] = o[1] * a;
            p[2] = o[2] * a;
        }
    });
}
