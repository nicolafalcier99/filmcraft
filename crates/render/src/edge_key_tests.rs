//! Color Key with Remove Fringe: the edge solved from the colours beside it.

use super::*;
use crate::effects::{FxCtx, apply};
use filmcraft_color::srgb_to_linear;
use filmcraft_project::{EffectInstance, find_effect};

const W: usize = 96;
const H: usize = 64;

fn lin(c: [f32; 3]) -> [f32; 3] {
    c.map(srgb_to_linear)
}

const SCREEN: [f32; 3] = [0.1, 0.7, 0.2];
const SKIN: [f32; 3] = [0.85, 0.62, 0.5];
const BEHIND: [f32; 3] = [0.15, 0.17, 0.5];

fn picture(w: usize, h: usize, at: impl Fn(usize, usize) -> [f32; 4]) -> Image {
    Image { w, h, px: (0..w * h).flat_map(|i| at(i % w, i / w)).collect() }
}

fn opaque(c: [f32; 3]) -> [f32; 4] {
    let c = lin(c);
    [c[0], c[1], c[2], 1.0]
}

/// The share of `fg` at (x, y): a disc with a soft edge 6 pixels wide.
fn disc(x: usize, y: usize) -> f32 {
    let d = ((x as f32 - 48.0).powi(2) + (y as f32 - 32.0).powi(2)).sqrt();
    ((23.0 - d) / 6.0).clamp(0.0, 1.0)
}

/// `fg` with coverage `cover` over `bg`, mixed in linear light.
fn over(fg: [f32; 3], bg: [f32; 3], cover: impl Fn(usize, usize) -> f32) -> Image {
    let (f, b) = (lin(fg), lin(bg));
    picture(W, H, |x, y| {
        let a = cover(x, y);
        [f[0] * a + b[0] * (1.0 - a), f[1] * a + b[1] * (1.0 - a), f[2] * a + b[2] * (1.0 - a), 1.0]
    })
}

fn key(picked: [f32; 3], params: &[(&str, ParamValue)]) -> EffectInstance {
    let mut e = find_effect("color_key").unwrap().instance();
    e.param_mut("color").unwrap().value = ParamValue::Color([picked[0], picked[1], picked[2], 1.0]);
    for (id, v) in params {
        e.param_mut(id).unwrap().value = v.clone();
    }
    e
}

/// `key(picked, params)` as a project saved before Remove Fringe holds it.
fn saved(picked: [f32; 3], params: &[(&str, ParamValue)]) -> EffectInstance {
    let mut e = key(picked, params);
    e.params.remove("fringe");
    e
}

fn keyed_at(src: &Image, e: &EffectInstance, px_scale: f32) -> Image {
    let cx = FxCtx {
        t: Tick::ZERO,
        px_scale,
        mask_scale: 1.0,
        seconds: 0.0,
        timecode: "",
        clip_name: "",
        project: None,
        env: None,
        frame_rate: 25.0,
        speed: 1.0,
        after_key: false,
        reach: Default::default(),
        working: filmcraft_color::WorkingSpace::Rec709,
    };
    let mut out = src.clone();
    apply(&mut out, e, &cx);
    out
}

fn keyed(src: &Image, e: &EffectInstance) -> Image {
    keyed_at(src, e, 1.0)
}

fn pixel(i: &Image, x: usize, y: usize) -> [f32; 4] {
    let at = (y * i.w + x) * 4;
    [i.px[at], i.px[at + 1], i.px[at + 2], i.px[at + 3]]
}

fn kept(i: &Image) -> f32 {
    i.px.as_chunks::<4>().0.iter().map(|p| p[3]).sum()
}

/// Mean distance of `got` over a new background from the true picture, where the edge is soft.
fn edge_error(got: &Image, fg: [f32; 3]) -> f32 {
    let (f, b) = (lin(fg), lin(BEHIND));
    let (mut sum, mut n) = (0.0, 0.0);
    for y in 0..H {
        for x in 0..W {
            let a = disc(x, y);
            if a <= 0.0 || a >= 1.0 {
                continue;
            }
            let p = pixel(got, x, y);
            for k in 0..3 {
                sum += (filmcraft_color::linear_to_srgb((p[k] + b[k] * (1.0 - p[3])).max(0.0)) - filmcraft_color::linear_to_srgb(f[k] * a + b[k] * (1.0 - a)))
                    .abs();
                n += 1.0;
            }
        }
    }
    sum / n
}

#[test]
fn a_saved_color_key_scales_each_pixel_as_before_and_the_switch_off_is_the_same() {
    let src = over(SKIN, SCREEN, disc);
    let settings = [("tolerance", ParamValue::Float(30.0)), ("feather", ParamValue::Float(40.0)), ("thin", ParamValue::Float(3.0))];
    let old = keyed(&src, &saved(SCREEN, &settings));
    let mut off = settings.to_vec();
    off.push(("fringe", ParamValue::Bool(false)));
    assert_eq!(old.px, keyed(&src, &key(SCREEN, &off)).px);
    // the old ramp on the distance to the picked colour, from Tolerance 30 and Feather 40
    let ycc = |c: [f32; 3]| filmcraft_color::rgb_to_ycbcr(c[0], c[1], c[2], filmcraft_color::Matrix::Bt709);
    let picked = ycc(SCREEN);
    let (tol, soft) = (30.0 / 255.0 * 0.6 + 0.01, 40.0 / 50.0 * 0.2 + 0.01);
    for (p, s) in old.px.as_chunks::<4>().0.iter().zip(src.px.as_chunks::<4>().0) {
        let c = ycc([0, 1, 2].map(|k| filmcraft_color::linear_to_srgb(s[k])));
        let d = (c[1] - picked[1]).hypot(c[2] - picked[2]) + (c[0] - picked[0]).abs() * 0.15;
        let a = ((d - tol) / soft).clamp(0.0, 1.0);
        for k in 0..4 {
            assert!((p[k] - s[k] * a).abs() < 1e-5, "{p:?} is not {s:?} times {a}");
        }
    }
    // saved without its tolerance too, it keys as at 0, as its default was then
    let mut bare = saved(SCREEN, &settings);
    bare.params.remove("tolerance");
    let mut zero = settings.to_vec();
    zero[0] = ("tolerance", ParamValue::Float(0.0));
    assert_eq!(keyed(&src, &bare).px, keyed(&src, &saved(SCREEN, &zero)).px);
}

#[test]
fn a_new_color_key_removes_the_colour_it_is_given_and_leaves_solid_pixels_as_they_were() {
    let src = over(SKIN, SCREEN, disc);
    let out = keyed(&src, &key(SCREEN, &[]));
    assert_eq!(pixel(&out, 2, 2), [0.0; 4]);
    assert_eq!(pixel(&out, 48, 32).map(f32::to_bits), pixel(&src, 48, 32).map(f32::to_bits));
}

#[test]
fn remove_fringe_brings_a_soft_edge_nearer_the_true_picture() {
    let src = over(SKIN, SCREEN, disc);
    let new = edge_error(&keyed(&src, &key(SCREEN, &[])), SKIN);
    let old = edge_error(&keyed(&src, &saved(SCREEN, &[("tolerance", ParamValue::Float(60.0))])), SKIN);
    assert!(new < old * 0.6, "{new} against {old}");
}

#[test]
fn edge_thin_shrinks_and_grows_and_a_grown_edge_keeps_the_screen_out() {
    let src = over(SKIN, SCREEN, disc);
    let thin = |v: f64| keyed(&src, &key(SCREEN, &[("thin", ParamValue::Float(v))]));
    let none = keyed(&src, &key(SCREEN, &[]));
    assert!(kept(&thin(2.0)) < kept(&none));
    assert!(kept(&thin(-2.0)) > kept(&none));
    // every half step takes some more away
    let steps: Vec<f32> = (-4..=4).map(|t| kept(&thin(f64::from(t) / 2.0))).collect();
    assert!(steps.windows(2).all(|w| w[0] > w[1]), "{steps:?}");
    // a pixel outside the disc that growing brings in has the disc's colour, not the screen's
    let grown = thin(-4.0);
    let p = pixel(&grown, 48 + 24, 32);
    assert!(p[3] > 0.2 && p[0] > p[1], "{p:?}");
}

#[test]
fn edge_feather_softens_the_edge_and_leaves_the_middle_solid() {
    let grey = [0.6, 0.6, 0.6];
    let src = over(grey, SCREEN, disc);
    let soft = keyed(&src, &key(SCREEN, &[("feather", ParamValue::Float(10.0))]));
    let sharp = keyed(&src, &key(SCREEN, &[]));
    assert_eq!(pixel(&soft, 48, 32), pixel(&src, 48, 32));
    assert!(pixel(&soft, 48 + 24, 32)[3] > pixel(&sharp, 48 + 24, 32)[3]);
    assert!(pixel(&soft, 48 + 17, 32)[3] < pixel(&sharp, 48 + 17, 32)[3]);
}

#[test]
fn white_picked_keeps_black_lettering() {
    let letters = |x: usize, y: usize| if (20..26).contains(&x) && (10..50).contains(&y) { 1.0 } else { 0.0 };
    let src = over([0.0; 3], [1.0; 3], letters);
    let out = keyed(&src, &key([1.0; 3], &[]));
    assert_eq!(pixel(&out, 22, 30), pixel(&src, 22, 30));
    assert_eq!(pixel(&out, 60, 30)[3], 0.0);
}

#[test]
fn a_half_size_preview_is_close_to_the_full_result_halved() {
    let src = over(SKIN, SCREEN, disc);
    let half = |i: &Image| {
        picture(i.w / 2, i.h / 2, |x, y| {
            let p = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| pixel(i, x * 2 + dx, y * 2 + dy));
            [0, 1, 2, 3].map(|k| p.iter().map(|p| p[k]).sum::<f32>() / 4.0)
        })
    };
    let apart = |src: &Image, e: &EffectInstance| {
        let full = half(&keyed(src, e));
        let small = keyed_at(&half(src), e, 0.5);
        full.px.iter().zip(&small.px).map(|(a, b)| (a - b).abs()).sum::<f32>() / small.px.len() as f32
    };
    for thin in [0.0, 3.0] {
        let got = apart(&src, &key(SCREEN, &[("thin", ParamValue::Float(thin))]));
        assert!(got < 0.02, "Edge Thin {thin}: {got}");
    }
    let got = apart(&src, &key(SCREEN, &[("feather", ParamValue::Float(10.0))]));
    assert!(got < 0.005, "Edge Feather 10: {got}");
    let got = apart(&over(WHITE, BLACK, stroke), &luma(&[]));
    // as built about 0.001; a preview drawn with another edge, such as the old ramp's, gives 0.017
    assert!(got < 0.003, "Luma Key: {got}");

    // soft edges wherever they end: every pixel of a narrower one, and of a wide one, whose worst pixels move by about
    // 0.2 with the position, the mean over the edge (about 0.05 at its worst position)
    let e = key(SCREEN, &[]);
    for wide in [12, 24, 48] {
        let (mut most, mut mean) = (0.0f32, 0.0f32);
        for end in 68..108 {
            let src = picture(160, H, |x, _| {
                let a = ((end as f32 - x as f32) / wide as f32).clamp(0.0, 1.0);
                over([0.5; 3], SCREEN, |_, _| a).px[..4].try_into().unwrap()
            });
            let (full, small) = (half(&keyed(&src, &e)), keyed_at(&half(&src), &e, 0.5));
            let apart: Vec<f32> = full.px.as_chunks::<4>().0.iter().zip(small.px.as_chunks::<4>().0).map(|(a, b)| (a[3] - b[3]).abs()).collect();
            most = apart.iter().copied().fold(most, f32::max);
            // over the pixels of the edge itself
            mean = mean.max(apart.iter().sum::<f32>() / (wide / 2 * H / 2) as f32);
        }
        if wide < 48 {
            assert!(most <= 0.1, "a {wide} px soft edge: the matte differs by {most}");
        } else {
            assert!(mean <= 0.06, "a {wide} px soft edge: the matte differs by {mean} on average");
        }
    }

    // a thin line beside a white block, on an even and on an odd position
    for at in [60, 61] {
        for (by, e, backing) in [("Color Key", key(SCREEN, &[]), SCREEN), ("Luma Key", luma(&[]), BLACK)] {
            let line = |x: usize| (at..at + 3).contains(&x);
            let src = picture(W, H, |x, _| {
                opaque(if x < at - 20 {
                    WHITE
                } else if line(x) {
                    [0.6; 3]
                } else {
                    backing
                })
            });
            let sum = |i: &Image, from: usize| (from..i.w).map(|x| pixel(i, x, i.h / 2)[3]).sum::<f32>();
            let full = sum(&half(&keyed(&src, &e)), at / 2 - 3);
            let small = sum(&keyed_at(&half(&src), &e, 0.5), at / 2 - 3);
            assert!((full - small).abs() <= 0.2 * full, "{by}, a 3 px line at {at}: {small} in the preview against {full}");
        }
    }
}

#[test]
fn values_above_white_survive_and_a_keyed_bright_edge_is_not_clipped() {
    let bright = [3.0, 2.5, 2.0, 1.0];
    let s = lin(SCREEN);
    let src = picture(W, H, |x, _| {
        let a = ((x as f32 - 40.0) / 6.0).clamp(0.0, 1.0);
        [0, 1, 2, 3].map(|k| if k == 3 { 1.0 } else { bright[k] * a + s[k] * (1.0 - a) })
    });
    let out = keyed(&src, &key(SCREEN, &[]));
    assert_eq!(pixel(&out, 80, 30), bright);
    assert!((41..46).any(|x| {
        let p = pixel(&out, x, 30);
        p[3] > 0.0 && p[3] < 1.0 && p[0] > p[3]
    }));
}

#[test]
fn odd_frames_give_no_panic_and_no_nan() {
    let e = key(SCREEN, &[("thin", ParamValue::Float(-5.0)), ("feather", ParamValue::Float(50.0))]);
    let sizes = [(0, 0), (0, 4), (4, 0), (1, 1), (7, 1), (1, 7), (33, 17)];
    for (w, h) in sizes {
        for c in [SCREEN, SKIN] {
            for px_scale in [0.01, 1.0, 4.0] {
                let out = keyed_at(&picture(w, h, |_, _| opaque(c)), &e, px_scale);
                assert!(out.px.iter().all(|v| v.is_finite()), "{w}x{h} at {px_scale}");
            }
        }
    }
    let holes = picture(9, 9, |x, _| {
        if x < 3 {
            [0.0; 4]
        } else if x < 6 {
            [f32::NAN, f32::INFINITY, 1.0, 1.0]
        } else {
            opaque(SKIN)
        }
    });
    let out = keyed(&holes, &e);
    assert!(pixel(&out, 8, 4).iter().all(|v| v.is_finite()));
}

#[test]
fn an_all_screen_frame_is_emptied_and_one_without_screen_is_left_as_it_was() {
    let skin = picture(W, H, |_, _| opaque(SKIN));
    let screen = picture(W, H, |_, _| opaque(SCREEN));
    for thin in [0.0, 2.0] {
        let e = key(SCREEN, &[("thin", ParamValue::Float(thin))]);
        assert_eq!(keyed(&skin, &e).px, skin.px, "Edge Thin {thin}");
        assert!(keyed(&screen, &e).px.iter().all(|v| *v == 0.0), "Edge Thin {thin}");
    }
}

#[test]
fn a_frame_keys_the_same_whatever_was_keyed_before_it() {
    // large enough for the key to work in buffers it has used before, and a size no other test has
    let (w, h) = (331, 203);
    let soft: [f32; 3] = std::array::from_fn(|k| (lin(SKIN)[k] + lin(SCREEN)[k]) / 2.0);
    let holes = picture(w, h, |x, y| match (x / 7 + y / 5) % 6 {
        0 => [0.0; 4],
        1 => [f32::NAN, 0.5, 0.5, 1.0],
        2 => [1e-7, 0.0, 0.0, 1e-7],
        3 => opaque(SKIN),
        4 => [soft[0], soft[1], soft[2], 1.0],
        _ => opaque(SCREEN),
    });
    let bits = |i: &Image| i.px.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    for thin in [0.0, 2.0] {
        let e = key(SCREEN, &[("thin", ParamValue::Float(thin))]);
        // one kept whole and one removed in part, in colours the picture does not have
        let after = [[0.9, 0.1, 0.1], [0.2, 0.62, 0.3]].map(|c| {
            keyed(&picture(w, h, |x, _| opaque(if x < w / 2 { c } else { SKIN })), &e);
            bits(&keyed(&holes, &e))
        });
        assert_eq!(after[0], after[1], "Edge Thin {thin}");
    }
}

#[test]
fn a_grid_spread_in_bands_is_the_grid_spread_whole() {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(8).build().unwrap();
    let (w, h) = (23, 600);
    for cells in [3.0, 5.0, 9.0, 17.0, 33.0] {
        // one seed every so often, at every distance from a border between bands
        for first in 0..151 {
            let seeds: Vec<f32> = (0..w * h).map(|i| if i % w == 11 && (i / w) % 151 == first { 1.0 } else { 0.0 }).collect();
            let mut whole = seeds.clone();
            crate::edge_key::sweep(&mut whole, w, 1.0 / cells);
            let mut bands = seeds;
            pool.install(|| crate::edge_key::spread(&mut bands, w, h, cells));
            assert!(whole.iter().zip(&bands).all(|(a, b)| a.to_bits() == b.to_bits()), "{cells} cells, seeds from row {first}");
        }
    }
}

/// The pyramid that fills the colours in must reach every cell, whatever multiple of 256 px an edge lies at.
#[test]
fn a_colour_brought_back_on_a_wide_frame_is_the_subjects_wherever_the_edge_lies() {
    let skin = lin(SKIN);
    for edge in [1000, 1024, 1100, 1280] {
        let src = picture(1920, 48, |x, _| opaque(if x < edge { SKIN } else { SCREEN }));
        for params in [("feather", ParamValue::Float(10.0)), ("thin", ParamValue::Float(-5.0))] {
            let out = keyed(&src, &key(SCREEN, std::slice::from_ref(&params)));
            for beyond in [1, 4] {
                let p = pixel(&out, edge + beyond, 24);
                assert!(p[3] > 0.0, "{params:?}, edge {edge}, {beyond} out: {p:?}");
                for k in 0..3 {
                    let got = filmcraft_color::linear_to_srgb(p[k] / p[3]);
                    let want = filmcraft_color::linear_to_srgb(skin[k]);
                    assert!((got - want).abs() < 2.0 / 255.0, "{params:?}, edge {edge}, {beyond} out, channel {k}: {got} against {want}");
                }
            }
        }
    }
}

#[test]
fn key_out_brights_leaves_flat_grey_flat_far_from_white_on_a_wide_frame() {
    let grey = [0.7; 3];
    let src = picture(1920, 48, |x, _| opaque(if x < 200 { WHITE } else { grey }));
    let out = keyed(&src, &luma(&[("invert", ParamValue::Bool(true))]));
    let want = pixel(&out, 1900, 24);
    for x in 300..1920 {
        let p = pixel(&out, x, 24);
        assert!(p.iter().zip(want).all(|(a, b)| (a - b).abs() < 2e-3), "at {x}: {p:?} against {want:?}");
    }
}

/// A green screen whose far corner just reaches the first matte's ramp, with noise of one step.
fn noisy_screen(w: usize, h: usize, subject: bool) -> Image {
    let ycc = |c: [f32; 3]| filmcraft_color::rgb_to_ycbcr(c[0], c[1], c[2], filmcraft_color::Matrix::Bt709);
    let distance = |c: [f32; 3]| {
        let (c, p) = (ycc(c), ycc(SCREEN));
        (c[1] - p[1]).hypot(c[2] - p[2]) + (c[0] - p[0]).abs() * 0.15
    };
    let at = |t: f32| [SCREEN[0] + 0.5 * t, SCREEN[1], SCREEN[2] + t];
    // Tolerance 60, and part of the way up its ramp
    let most = 60.0 / 255.0 * 0.6 + 0.01 + 0.004;
    let far = (1..2000).map(|i| i as f32 / 2000.0).take_while(|&t| distance(at(t)) <= most).last().unwrap();
    picture(w, h, |x, y| {
        if subject && x < 40 {
            return opaque(SKIN);
        }
        let noise = [-1.0, 0.0, 1.0][(x * 7 + y * 13 + x * y) % 3] / 255.0;
        let corner = (x as f32 / (w - 1) as f32) * (y as f32 / (h - 1) as f32);
        let c = at(far * corner);
        opaque([c[0] + noise, c[1] - noise, c[2] + noise])
    })
}

#[test]
fn growing_or_feathering_a_noisy_screen_makes_nothing_brighter_than_it_was() {
    for subject in [false, true] {
        let src = noisy_screen(640, 96, subject);
        let brightest = |i: &Image| i.px.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).fold(0.0, f32::max);
        for params in [("thin", ParamValue::Float(-2.0)), ("feather", ParamValue::Float(10.0))] {
            let out = keyed(&src, &key(SCREEN, std::slice::from_ref(&params)));
            assert!(brightest(&out) <= brightest(&src) + 1e-4, "{params:?}, subject {subject}: {} against {}", brightest(&out), brightest(&src));
        }
    }
}

#[test]
fn edge_thin_and_feather_leave_the_border_of_a_cropped_picture_alone() {
    // no screen colour anywhere, and a transparent strip as a Crop leaves
    let src = picture(W, H, |x, _| if x < 20 { [0.0; 4] } else { opaque(SKIN) });
    for params in [("feather", ParamValue::Float(10.0)), ("thin", ParamValue::Float(5.0)), ("thin", ParamValue::Float(-5.0))] {
        assert_eq!(keyed(&src, &key(SCREEN, std::slice::from_ref(&params))).px, src.px, "{params:?}");
    }
    // screen beside the strip is still removed
    let cut = picture(W, H, |x, _| {
        if x < 20 {
            [0.0; 4]
        } else if x < 50 {
            opaque(SKIN)
        } else {
            opaque(SCREEN)
        }
    });
    let out = keyed(&cut, &key(SCREEN, &[("feather", ParamValue::Float(10.0))]));
    assert_eq!(pixel(&out, 20, 30), pixel(&cut, 20, 30));
    // up to what the blur's running sum leaves behind
    assert!(pixel(&out, 90, 30)[3] < 1e-6);
}

// Luma Key with Remove Fringe.

const WHITE: [f32; 3] = [1.0; 3];
const BLACK: [f32; 3] = [0.0; 3];
const MID: [f32; 3] = [0.5; 3];

/// An upright bar with soft sides, as a stroke of lettering.
fn stroke(x: usize, _: usize) -> f32 {
    let d = (x as f32 + 0.5 - 48.0).abs();
    ((16.0 - d) / 4.0).clamp(0.0, 1.0)
}

fn luma(params: &[(&str, ParamValue)]) -> EffectInstance {
    let mut e = find_effect("luma_key").unwrap().instance();
    e.param_mut("fringe").unwrap().value = ParamValue::Bool(true);
    for (id, v) in params {
        e.param_mut(id).unwrap().value = v.clone();
    }
    e
}

/// The lowest and highest channel of `got` laid over `MID`.
fn over_mid(got: &Image) -> (f32, f32) {
    let b = lin(MID);
    got.px
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [0, 1, 2].map(|k| p[k] + b[k] * (1.0 - p[3])))
        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// Remove Fringe can brighten a grey that touches a brighter part, as in a logo of two greys, so a new Luma Key leaves
/// every solid colour alone until the switch is turned on.
#[test]
fn a_new_luma_key_keeps_the_grey_part_of_a_logo_beside_its_white_part() {
    let logo = picture(200, 120, |x, y| {
        let inside = (20..180).contains(&x);
        opaque(if inside && (20..60).contains(&y) {
            [0.96; 3]
        } else if inside && (60..100).contains(&y) {
            [0.5; 3]
        } else {
            BLACK
        })
    });
    let out = keyed(&logo, &find_effect("luma_key").unwrap().instance());
    for y in 60..100 {
        for x in 20..180 {
            assert_eq!(pixel(&out, x, y), pixel(&logo, x, y), "{x}, {y}");
        }
    }
    assert_eq!(pixel(&out, 5, 5), [0.0; 4], "the black is gone");
}

#[test]
fn a_saved_luma_key_scales_each_pixel_as_before_and_the_switch_off_is_the_same() {
    let src = over(SKIN, BLACK, stroke);
    let mut old = luma(&[]);
    old.params.remove("fringe");
    let got = keyed(&src, &old);
    assert_eq!(got.px, keyed(&src, &luma(&[("fringe", ParamValue::Bool(false))])).px);
    for (p, s) in got.px.as_chunks::<4>().0.iter().zip(src.px.as_chunks::<4>().0) {
        let l = filmcraft_color::linear_to_srgb(filmcraft_color::luma709(s[0], s[1], s[2]));
        let a = ((l - 0.2) / 0.2).clamp(0.0, 1.0);
        for k in 0..4 {
            assert!((p[k] - s[k] * a).abs() < 1e-5, "{p:?} is not {s:?} times {a}");
        }
    }
    // saved without its thresholds too, it removes nothing, as its defaults did then
    old.params.remove("threshold");
    old.params.remove("cutoff");
    assert_eq!(keyed(&over(SKIN, [0.05; 3], stroke), &old).px, over(SKIN, [0.05; 3], stroke).px);
}

#[test]
fn white_lettering_keyed_off_black_has_no_dark_rim() {
    let src = over(WHITE, BLACK, stroke);
    let floor = lin(MID)[0] - 0.01;
    let mut old = luma(&[]);
    old.params.remove("fringe");
    assert!(over_mid(&keyed(&src, &old)).0 < floor, "the old key leaves the rim this test is about");
    // at Threshold 100 white must still count as surely kept, though it encodes to a rounding under 1
    let ends = [("threshold", ParamValue::Float(100.0)), ("cutoff", ParamValue::Float(0.0))];
    for params in [&[][..], &ends[..]] {
        let out = keyed(&src, &luma(params));
        assert!(over_mid(&out).0 >= floor, "{params:?}: darkest {}", over_mid(&out).0);
        assert_eq!(pixel(&out, 48, 32).map(f32::to_bits), pixel(&src, 48, 32).map(f32::to_bits), "{params:?}");
        assert_eq!(pixel(&out, 5, 5), [0.0; 4], "{params:?}");
    }
}

#[test]
fn key_out_brights_leaves_no_bright_rim_on_black_lettering() {
    let src = over(BLACK, WHITE, stroke);
    let ceiling = lin(MID)[0] + 0.01;
    let mut old = luma(&[("invert", ParamValue::Bool(true))]);
    old.params.remove("fringe");
    assert!(over_mid(&keyed(&src, &old)).1 > ceiling, "the old key leaves the rim this test is about");
    // at Cutoff 0 white must still count as surely removed
    let brights = ("invert", ParamValue::Bool(true));
    for params in [&[brights.clone()][..], &[brights.clone(), ("cutoff", ParamValue::Float(0.0))][..]] {
        let out = keyed(&src, &luma(params));
        assert!(over_mid(&out).1 <= ceiling, "{params:?}: brightest {}", over_mid(&out).1);
        assert_eq!(pixel(&out, 48, 32), pixel(&src, 48, 32), "{params:?}");
        assert_eq!(pixel(&out, 5, 5), [0.0; 4], "{params:?}");
    }
}

#[test]
fn luma_key_keeps_values_above_white_and_gives_no_nan_on_odd_frames() {
    let bright = [3.0, 2.5, 2.0, 1.0];
    let src = picture(W, H, |x, y| {
        let a = stroke(x, y);
        [bright[0] * a, bright[1] * a, bright[2] * a, 1.0]
    });
    let out = keyed(&src, &luma(&[]));
    assert_eq!(pixel(&out, 48, 32), bright);
    assert!((0..W).any(|x| {
        let p = pixel(&out, x, 30);
        p[3] > 0.0 && p[3] < 1.0 && p[0] > p[3]
    }));
    for (w, h) in [(0, 0), (0, 4), (4, 0), (1, 1), (7, 1), (1, 7), (33, 17)] {
        for c in [BLACK, SKIN] {
            for px_scale in [0.01, 1.0, 4.0] {
                let out = keyed_at(&picture(w, h, |_, _| opaque(c)), &luma(&[]), px_scale);
                assert!(out.px.iter().all(|v| v.is_finite()), "{w}x{h} at {px_scale}");
            }
        }
    }
    let holes = picture(9, 9, |x, _| {
        if x < 3 {
            [0.0; 4]
        } else if x < 6 {
            [f32::NAN, f32::INFINITY, 1.0, 1.0]
        } else {
            opaque(SKIN)
        }
    });
    assert!(pixel(&keyed(&holes, &luma(&[])), 8, 4).iter().all(|v| v.is_finite()));
}

/// A thin solid part is solid whatever else the frame holds: a larger, brighter object elsewhere must not lend it
/// its colour and so make it see-through.
#[test]
fn a_thin_part_stays_solid_beside_a_brighter_object() {
    let (w, h) = (800, 360);
    let block = |x: usize, y: usize| (100..300).contains(&x) && (80..180).contains(&y);
    // a 6 px bar at `gap` pixels right of the block
    let bar = |gap: usize| move |x: usize, y: usize| (300 + gap..306 + gap).contains(&x) && (80..180).contains(&y);
    let title = |x: usize, y: usize| (100..500).contains(&x) && (x - 100) % 80 < 36 && (80..180).contains(&y);
    let subtitle = |x: usize, y: usize| (100..500).contains(&x) && (x - 100) % 16 < 6 && (240..264).contains(&y);
    type Part<'a> = &'a dyn Fn(usize, usize) -> bool;
    let (near, middle, far) = (bar(20), bar(60), bar(240));
    let cases: [(&str, Part, Part, f32); 4] = [
        ("bar 20 px away", &block, &near, 0.6),
        ("bar 60 px away", &block, &middle, 0.6),
        ("bar 240 px away", &block, &far, 0.6),
        ("subtitle", &title, &subtitle, 0.5),
    ];
    let keys = [("Luma Key", luma(&[]), BLACK), ("Color Key, black", key(BLACK, &[]), BLACK), ("Color Key, green", key(SCREEN, &[]), SCREEN)];
    for (name, other, thin, grey) in cases {
        for (by, e, backing) in &keys {
            for with_other in [false, true] {
                let src = picture(w, h, |x, y| {
                    opaque(if with_other && other(x, y) {
                        WHITE
                    } else if thin(x, y) {
                        [grey; 3]
                    } else {
                        *backing
                    })
                });
                let out = keyed(&src, e);
                let part: Vec<f32> = (0..w * h).filter(|i| thin(i % w, i / w)).map(|i| pixel(&out, i % w, i / w)[3]).collect();
                let least = part.iter().copied().fold(1.0, f32::min);
                assert!(least > 0.999, "{by}, {name}, with the other object {with_other}: coverage down to {least}");
                assert_eq!(pixel(&out, 700, 30)[3], 0.0, "{by}, {name}: the backing stays");
            }
        }
    }
}

/// An 8-bit picture of `at`'s colour and coverage over `backing`, mixed in linear light, with noise of up to `noise`
/// steps in each channel.
fn stored(w: usize, h: usize, backing: [f32; 3], noise: u64, at: impl Fn(usize, usize) -> ([f32; 3], f32)) -> Image {
    let b = lin(backing);
    picture(w, h, |x, y| {
        let (colour, a) = at(x, y);
        let f = lin(colour);
        let c = [0, 1, 2].map(|k| {
            let v = filmcraft_color::linear_to_srgb(f[k] * a + b[k] * (1.0 - a)) * 255.0;
            let mut n = (x as u64 * 0x9e37_79b9 + y as u64 * 0x85eb_ca6b + k as u64 * 0xc2b2_ae35).wrapping_mul(0x2545_f491_4f6c_dd1d);
            n ^= n >> 29;
            let step = (n.wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 40) % (2 * noise + 1);
            (v.round() + step as f32 - noise as f32).clamp(0.0, 255.0) / 255.0
        });
        opaque(c)
    })
}

/// A wide soft edge, as motion blur or defocus leaves, stays a ramp: no part of it turns solid beside a pixel that is
/// half covered.
#[test]
fn a_wide_soft_edge_has_no_step_in_it() {
    let (w, h) = (160, 64);
    for noise in [0, 1] {
        let src = stored(w, h, SCREEN, noise, |x, _| ([0.5; 3], ((104.0 - x as f32) / 48.0).clamp(0.0, 1.0)));
        let out = keyed(&src, &key(SCREEN, &[]));
        let a = |x: usize, y: usize| pixel(&out, x, y)[3];
        let most = (0..h - 1)
            .flat_map(|y| (0..w - 1).map(move |x| (x, y)))
            .fold(0.0, |m: f32, (x, y)| m.max((a(x, y) - a(x + 1, y)).abs()).max((a(x, y) - a(x, y + 1)).abs()));
        assert!(most <= 0.15, "noise of {noise}: coverage steps by {most}");
    }
}

/// Noise and antialiasing do not let a larger, brighter object make a thin part see-through.
#[test]
fn a_noisy_or_antialiased_thin_part_is_kept_beside_a_brighter_object() {
    let (w, h) = (480, 200);
    let block = |x: usize, y: usize| (100..300).contains(&x) && (50..150).contains(&y);
    let keys = [("Luma Key", luma(&[]), BLACK), ("Color Key, green", key(SCREEN, &[]), SCREEN)];
    // the share of each column a part covers, from its left and right borders
    let share = |x: usize, from: f32, to: f32| (to.min(x as f32 + 1.0) - from.max(x as f32)).clamp(0.0, 1.0);
    let parts = [("6 px bar", 320.0, 326.0, 1), ("6 px bar", 320.0, 326.0, 2), ("3 px stroke", 320.5, 323.5, 0), ("4 px stroke", 320.5, 324.5, 0)];
    for (name, from, to, noise) in parts {
        for (by, e, backing) in &keys {
            // the mean coverage of the columns the part touches, and how much it varies
            let measured = |with_block: bool| {
                let src = stored(w, h, *backing, noise, |x, y| {
                    if with_block && block(x, y) { (WHITE, 1.0) } else { ([0.6; 3], if (50..150).contains(&y) { share(x, from, to) } else { 0.0 }) }
                });
                let out = keyed(&src, e);
                let v: Vec<f32> = (50..150).flat_map(|y| (from as usize..to.ceil() as usize).map(move |x| (x, y))).map(|(x, y)| pixel(&out, x, y)[3]).collect();
                let mean = v.iter().sum::<f32>() / v.len() as f32;
                (mean, (v.iter().map(|a| (a - mean).powi(2)).sum::<f32>() / v.len() as f32).sqrt())
            };
            let ((alone, spread_alone), (beside, spread_beside)) = (measured(false), measured(true));
            if noise > 0 {
                assert!(beside >= 0.97, "{by}, {name}, noise of {noise}: mean coverage {beside}, alone {alone}");
                assert!(spread_beside <= spread_alone + 0.01, "{by}, {name}, noise of {noise}: spread {spread_beside}, alone {spread_alone}");
            } else {
                assert!((beside - alone).abs() <= 0.1 * alone, "{by}, {name}: mean coverage {beside}, alone {alone}");
            }
        }
    }
}

/// Away from an edge the solve only takes away: between Cutoff and Threshold nothing comes out brighter than it was.
#[test]
fn luma_key_brightens_nothing_away_from_an_edge() {
    for level in [0.205, 0.21, 0.22, 0.25, 0.3] {
        let grey = [level; 3];
        // alone, and in a wide frame far from both the white and the black
        let alone = picture(W, H, |_, _| opaque(grey));
        let wide = picture(1920, 48, |x, _| {
            opaque(if x < 100 {
                WHITE
            } else if x >= 1800 {
                [0.1; 3]
            } else {
                grey
            })
        });
        for (src, columns) in [(&alone, 0..W), (&wide, 400..1500)] {
            let out = keyed(src, &luma(&[]));
            for x in columns {
                let (p, s) = (pixel(&out, x, 24), pixel(src, x, 24));
                assert!((0..3).all(|k| p[k] <= s[k] + 1e-4), "grey {level} at {x} of {}: {p:?} from {s:?}", src.w);
            }
        }
    }
}

/// These strongly saturated colours lie far off the line from black to white: each gets a small coverage, which must
/// not be divided back, or mixed with the white, into any channel brighter than the source had. Colours nearer the
/// greys can come out brighter.
#[test]
fn luma_key_does_not_brighten_a_dark_colour_near_a_white_object() {
    let darks: [[f32; 3]; 5] = [[128.0, 0.0, 0.0], [160.0, 0.0, 0.0], [180.0, 0.0, 0.0], [120.0, 0.0, 120.0], [0.0, 0.0, 200.0]];
    for dark in darks.map(|c| c.map(|v| v / 255.0)) {
        let src = picture(W * 2, H, |x, _| {
            opaque(if x < 40 {
                WHITE
            } else if (60..100).contains(&x) {
                dark
            } else {
                BLACK
            })
        });
        let out = keyed(&src, &luma(&[]));
        for x in 60..100 {
            let (p, s) = (pixel(&out, x, H / 2), pixel(&src, x, H / 2));
            assert!((0..3).all(|k| p[k] <= s[k] + 0.01), "{dark:?} at {x}: {p:?} from {s:?}");
        }
    }
}

/// The sharp end of a soft edge, as at the corner of a blurred shape, does not harden the pixels beside it.
#[test]
fn a_soft_edge_with_a_sharp_end_has_no_step_in_it() {
    let (w, h) = (160, 96);
    let src = stored(w, h, SCREEN, 0, |x, y| {
        let a = ((104.0 - x as f32) / 48.0).clamp(0.0, 1.0);
        ([0.5; 3], if (24..72).contains(&y) { a } else { 0.0 })
    });
    let out = keyed(&src, &key(SCREEN, &[]));
    let a = |x: usize, y: usize| pixel(&out, x, y)[3];
    let most = (24..71)
        .flat_map(|y| (0..w - 1).map(move |x| (x, y)))
        .fold(0.0, |m: f32, (x, y)| m.max((a(x, y) - a(x + 1, y)).abs()).max((a(x, y) - a(x, y + 1)).abs()));
    assert!(most <= 0.15, "coverage steps by {most}");
}
