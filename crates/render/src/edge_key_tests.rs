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
    for (p, s) in old.px.as_chunks::<4>().0.iter().zip(src.px.as_chunks::<4>().0) {
        for k in 0..3 {
            assert!((p[k] - s[k] * p[3]).abs() < 1e-6, "{p:?} is not {s:?} scaled");
        }
    }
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
    assert_eq!(thin(0.0).px, none.px);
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
    for thin in [0.0, 3.0] {
        let e = key(SCREEN, &[("thin", ParamValue::Float(thin))]);
        let full = half(&keyed(&src, &e));
        let small = keyed_at(&half(&src), &e, 0.5);
        let apart = full.px.iter().zip(&small.px).map(|(a, b)| (a - b).abs()).sum::<f32>() / small.px.len() as f32;
        assert!(apart < 0.02, "Edge Thin {thin}: {apart}");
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
