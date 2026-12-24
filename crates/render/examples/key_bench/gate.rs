//! `--gate`: each step's targets as caps, one line per check, and a non-zero exit when one is
//! missed or a time could not be measured. The figures of the keys before the newer looks come from the same run.

use std::time::Instant;

use filmcraft_project::ParamValue;
use filmcraft_render::Image;
use rayon::prelude::*;

use crate::keys::{before, fresh, render, render_at, set};
use crate::measure::{DARK, EDGE, INSIDE, OUTSIDE, PHOTO, Report, Truth, WHITE, diff, edge_and_rest, finish, report, seams};
use crate::scene::{H, Rgb, Scene, Store, W, enc, lin};
use crate::{Case, case, extra, pick, store, study};

/// The camera scenes the Color Key's mean edge error is taken over.
const CAMERA: [&str; 16] = [
    "a_edges",
    "a420_edges",
    "a420s_edges",
    "b_hair",
    "b420_hair",
    "b420s_hair",
    "c_motion",
    "d_glass",
    "e_uneven",
    "f_blue",
    "g_greens",
    "ha_noisy_edges",
    "hb_noisy_hair",
    "he_noisy_uneven",
    "t_stripes",
    "t420s_stripes",
];

/// The key as the targets set it: the parameters a new instance has, but for the named settings.
pub fn gated(key: &str, c: &Case) -> Option<filmcraft_project::EffectInstance> {
    let mut e = fresh(key, c.picked)?;
    match key {
        "color_key" => set(&mut e, "tolerance", ParamValue::Float(60.0)),
        "luma_key" => {
            set(&mut e, "threshold", ParamValue::Float(40.0));
            set(&mut e, "cutoff", ParamValue::Float(20.0));
            // Key Out Brights where the backing is bright
            set(&mut e, "invert", ParamValue::Bool(c.picked.iter().sum::<f32>() > 1.5));
        }
        _ => {}
    }
    Some(e)
}

fn keyed(c: &Case, key: &str, params: &[(&str, ParamValue)]) -> Image {
    let Some(mut e) = gated(key, c) else { return c.src.clone() };
    for (id, v) in params {
        set(&mut e, id, v.clone());
    }
    render(&c.src, &e)
}

fn keyed_before(c: &Case, key: &str) -> Image {
    gated(key, c).map_or_else(|| c.src.clone(), |e| render(&c.src, &before(&e)))
}

fn get<'a>(cases: &'a [Case], name: &str) -> Option<&'a Case> {
    cases.iter().find(|c| c.scene.name == name)
}

#[derive(Default)]
struct Checks {
    missed: usize,
    all: usize,
}

impl Checks {
    fn line(&mut self, ok: bool, step: u8, name: &str, value: f32, sign: &str, limit: f32) {
        self.all += 1;
        self.missed += usize::from(!ok);
        println!("{} step {step} | {name}: {value:.3} {sign} {limit:.3}", if ok { "PASS" } else { "FAIL" });
    }
    fn at_most(&mut self, step: u8, name: &str, value: f32, cap: f32) {
        self.line(value <= cap, step, name, value, "<=", cap);
    }
    fn at_least(&mut self, step: u8, name: &str, value: f32, floor: f32) {
        self.line(value >= floor, step, name, value, ">=", floor);
    }
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

fn answer(s: &Scene) -> Image {
    Image { w: W, h: H, px: s.fg.iter().zip(&s.alpha).flat_map(|(f, &a)| [f[0] * a, f[1] * a, f[2] * a, a]).collect() }
}

/// The bench itself: the answer scores nothing, a hole and a wrong colour score a lot, and today's
/// Ultra Key has the figures it had on the study's scenes. 42 of the 44 agree within 0.2; fcs (0.47)
/// and tcs (0.24) differ because of the app's chroma decode, so that check fails.
fn bench(checks: &mut Checks, cases: &[Case]) {
    let Some(c) = get(cases, "a_edges") else { return };
    let truth = answer(&c.scene);
    let [edge, rest] = edge_and_rest(&truth, &c.truth);
    checks.at_most(1, "the answer's picture error", edge.max(rest), 0.001);
    // the grey disc and the grey box are all that lies right of x = 462
    let mut holed = truth;
    for (i, p) in holed.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if i % W >= 462 {
            *p = [0.0; 4];
        }
    }
    let got = finish(&holed, &c.truth.backings[DARK]);
    let lost: Vec<f32> = (0..W * H).filter(|&i| i % W >= 462 && c.scene.alpha[i] >= 0.98).map(|i| diff(got[i], c.truth.dark[i])).collect();
    checks.at_least(1, "deleting the grey objects costs, over dark blue", mean(&lost), 10.0);
    let wrong = keyed(c, "color_key", &[("color", ParamValue::Color([1.0, 0.0, 1.0, 1.0]))]);
    checks.at_least(1, "a key on the wrong colour, error off the edge", edge_and_rest(&wrong, &c.truth)[1], 20.0);
    let off: Vec<(f32, &str, [f32; 4], [f32; 4])> = study::BEFORE
        .par_iter()
        .map(|&(name, then)| {
            let now = get(cases, name).map_or([f32::INFINITY; 4], |c| {
                let r = report(&keyed_before(c, "ultra_key"), &c.scene, &c.truth);
                [r.matte[EDGE].mean, r.matte[INSIDE].mean, r.picture[WHITE].mean, r.picture[PHOTO].mean]
            });
            (now.iter().zip(then).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max), name, now, then)
        })
        .collect();
    for (d, name, now, then) in off.iter().filter(|o| o.0 > 0.2) {
        println!("     {name} is {d:.2} off: edge, inside, white, photo {now:.1?}, in the study {then:.1?}");
    }
    checks.at_most(1, "Ultra Key before the new look, furthest from the study's figures", off.iter().map(|o| o.0).fold(0.0, f32::max), 0.2);
}

/// Mean picture error of the whole frame over mid grey, which the soft-edge target was taken over.
fn over_grey(out: &Image, c: &Case) -> f32 {
    let grey = vec![lin([0.5; 3]); W * H];
    let truth = crate::scene::over(&c.scene.fg, &c.scene.alpha, &grey);
    mean(&finish(out, &grey).into_iter().zip(truth).map(|(a, b)| diff(a, b)).collect::<Vec<_>>())
}

fn logo_cutout(checks: &mut Checks, cases: &[Case]) {
    for (name, cap) in [("a_edges", 0.7), ("j_logo_white", 0.5), ("j_logo_black", 0.5), ("j_logo_yellow", 0.5)] {
        let Some(c) = get(cases, name) else { continue };
        let out = keyed(c, "logo_cutout", &[]);
        let r = report(&out, &c.scene, &c.truth);
        checks.at_most(3, &format!("Logo Cutout, {name}, colour error inside"), r.colour[1].mean, cap);
        if name == "a_edges" {
            checks.at_most(3, "Logo Cutout, a_edges, finished picture over mid grey", over_grey(&out, c), 2.0);
        }
    }
    let moved: usize = cases
        .par_iter()
        .map(|c| {
            let (new, old) = (keyed(c, "logo_cutout", &[]), keyed_before(c, "logo_cutout"));
            new.px.as_chunks::<4>().0.iter().zip(old.px.as_chunks::<4>().0).filter(|(a, b)| a[3].to_bits() != b[3].to_bits()).count()
        })
        .sum();
    checks.at_most(3, "Logo Cutout, pixels whose matte changed", moved as f32, 0.0);
}

/// A thin mid-tone bar beside a larger white block on the key's backing: the share of the bar lost, in percent. The
/// block must not lend the bar its colour, however near it stands.
fn thin_beside_bright(key: &str, backing: Rgb) -> f32 {
    let lost = [20, 60, 240].map(|gap| {
        let bar = |i: usize| (300 + gap..306 + gap).contains(&(i % W)) && (80..180).contains(&(i / W));
        let block = |i: usize| (100..300).contains(&(i % W)) && (80..180).contains(&(i / W));
        let px = (0..W * H)
            .flat_map(|i| {
                let c = lin(if block(i) {
                    [1.0; 3]
                } else if bar(i) {
                    [0.6; 3]
                } else {
                    backing
                });
                [c[0], c[1], c[2], 1.0]
            })
            .collect();
        let src = Image { w: W, h: H, px };
        let Some(mut e) = fresh(key, backing) else { return 100.0 };
        if key == "color_key" {
            set(&mut e, "tolerance", ParamValue::Float(60.0));
        }
        let out = render(&src, &e);
        let alpha: Vec<f32> = out.px.as_chunks::<4>().0.iter().enumerate().filter(|(i, _)| bar(*i)).map(|(_, p)| p[3]).collect();
        100.0 * (1.0 - mean(&alpha))
    });
    lost.into_iter().fold(0.0, f32::max)
}

/// The key picked at 12 places of the backing: the largest edge error.
fn worst_pick(c: &Case) -> f32 {
    let spots = [20, 250, 440, W - 20].iter().flat_map(|&x| [20, H / 2, H - 25].map(|y| (x, y)));
    spots
        .filter(|&(x, y)| (y - 5..y + 5).all(|v| (x - 5..x + 5).all(|u| c.scene.alpha[v * W + u] == 0.0)))
        .map(|(x, y)| {
            let Some(mut e) = fresh("color_key", pick(&c.src, x, y, 5)) else { return 0.0 };
            set(&mut e, "tolerance", ParamValue::Float(60.0));
            edge_and_rest(&render(&c.src, &e), &c.truth)[0]
        })
        .fold(0.0, f32::max)
}

/// Mean excess of green over the other channels on the edge of the result over mid grey.
fn tint(out: &Image, t: &Truth) -> f32 {
    let got = finish(out, &vec![lin([0.5; 3]); W * H]);
    let v: Vec<f32> = got.iter().zip(&t.region).filter(|&(_, &r)| r == EDGE).map(|(g, _)| enc(*g)).map(|e| (e[1] - e[0].max(e[2])).max(0.0) * 255.0).collect();
    mean(&v)
}

fn half(i: &Image) -> Image {
    let (w, h) = (i.w / 2, i.h / 2);
    let px = (0..w * h)
        .flat_map(|j| {
            let at = (j / w * 2) * i.w + j % w * 2;
            [0, 1, 2, 3].map(|k| [at, at + 1, at + i.w, at + i.w + 1].iter().map(|&p| i.px[p * 4 + k]).sum::<f32>() / 4.0)
        })
        .collect();
    Image { w, h, px }
}

/// Mean of the worst 1 % between the key on a half-size picture and the half-size of its result.
fn preview_apart(c: &Case) -> f32 {
    let Some(e) = gated("color_key", c) else { return 0.0 };
    let full = half(&render(&c.src, &e));
    let small = render_at(&half(&c.src), &e, 0.5);
    let bg: Vec<Rgb> = vec![lin(crate::measure::DARK_BLUE); full.w * full.h];
    let mut d: Vec<f32> = finish(&full, &bg).into_iter().zip(finish(&small, &bg)).map(|(a, b)| diff(a, b)).collect();
    d.sort_by(f32::total_cmp);
    mean(d.get(d.len() - d.len() / 100..).unwrap_or_default())
}

fn color_key(checks: &mut Checks, cases: &[Case]) {
    let edges: Vec<(&str, f32)> =
        CAMERA.par_iter().filter_map(|&n| get(cases, n).map(|c| (n, edge_and_rest(&keyed(c, "color_key", &[]), &c.truth)[0]))).collect();
    checks.at_most(4, "Color Key, mean edge error over the camera scenes", mean(&edges.iter().map(|e| e.1).collect::<Vec<_>>()), 7.5);
    for &(name, value) in &edges {
        let caps = [
            ("a_edges", 2.5),
            ("b_hair", 3.3),
            ("e_uneven", 2.5),
            ("f_blue", 2.5),
            ("b420_hair", 10.0),
            ("b420s_hair", 9.6),
            ("he_noisy_uneven", 5.0),
            ("d_glass", 24.4),
            ("c_motion", 14.5),
        ];
        if let Some((_, cap)) = caps.iter().find(|c| c.0 == name) {
            checks.at_most(4, &format!("Color Key, {name}, edge error"), value, *cap);
        }
    }
    // a wide soft edge, smoke, must not be cut into a solid part and a half covered one
    if let Some(c) = get(cases, "d_glass") {
        for ((part, ..), seam) in crate::measure::GLASS.iter().zip(seams(&keyed(c, "color_key", &[]), &c.truth)) {
            if *part == "smoke" {
                checks.at_most(4, "Color Key, smoke, seam", seam, 10.5);
            }
        }
    }
    let inside = |c: &Case, out: &Image| report(out, &c.scene, &c.truth).matte[INSIDE].mean;
    if let Some(c) = get(cases, "e_uneven") {
        let r = report(&keyed(c, "color_key", &[]), &c.scene, &c.truth);
        checks.at_most(4, "Color Key, uneven screen left standing %", r.matte[OUTSIDE].mean, 0.05);
        checks.at_most(4, "Color Key, uneven screen, picked at 12 places, worst edge error", worst_pick(c), 2.5);
    }
    for (name, cap) in [("g_greens", 0.05), ("t_stripes", 0.5), ("t420s_stripes", 0.5)] {
        if let Some(c) = get(cases, name) {
            checks.at_most(4, &format!("Color Key, {name}, matte error inside %"), inside(c, &keyed(c, "color_key", &[])), cap);
        }
    }
    if let Some(c) = get(cases, "a_edges") {
        let answer: f32 = c.scene.alpha.iter().sum();
        let kept = |thin: f64| keyed(c, "color_key", &[("thin", ParamValue::Float(thin))]).px.as_chunks::<4>().0.iter().map(|p| p[3]).sum::<f32>() / answer;
        let all: Vec<f32> = (-5..=5).map(|t| kept(f64::from(t))).collect();
        let rises = all.windows(2).filter(|w| w.first() <= w.last()).count();
        checks.at_most(4, "Edge Thin -5..+5, steps at which the kept area does not fall", rises as f32, 0.0);
        checks.at_least(4, "Edge Thin -5, kept area", kept(-5.0), 1.10);
        checks.at_least(4, "Edge Thin -2, kept area", kept(-2.0), 1.04);
        checks.at_most(4, "Edge Thin +2, kept area", kept(2.0), 0.97);
        checks.at_most(4, "Edge Thin +5, kept area", kept(5.0), 0.90);
    }
    for name in ["e_uneven", "g_greens"] {
        let Some(c) = get(cases, name) else { continue };
        let soft = keyed(c, "color_key", &[("feather", ParamValue::Float(10.0))]);
        checks.at_most(4, &format!("Edge Feather 10, {name}, inside %"), inside(c, &soft), 0.2);
        // green clothes are green at their edges in the true picture too: only what comes on top of that is the screen's
        let own = tint(&answer(&c.scene), &c.truth);
        println!("     Edge Feather 10, {name}: the answer itself has {own:.3} green in the edge");
        checks.at_most(4, &format!("Edge Feather 10, {name}, green in the edge above the answer's"), tint(&soft, &c.truth) - own, 1.0);
        checks.at_most(4, &format!("Edge Feather 40, {name}, inside %"), inside(c, &keyed(c, "color_key", &[("feather", ParamValue::Float(40.0))])), 6.1);
    }
    let card = case(extra::lettering_on_grey(), &crate::scene::photo());
    for (name, c) in [("black picked", get(cases, "i_white_on_black")), ("white picked", get(cases, "i_black_on_white")), ("grey picked", Some(&card))] {
        if let Some(c) = c {
            checks.at_most(4, &format!("Color Key, {name}, lettering inside %"), inside(c, &keyed(c, "color_key", &[])), 0.05);
        }
    }
    for (name, cap) in [("a_edges", 2.5), ("b_hair", 16.0)] {
        if let Some(c) = get(cases, name) {
            checks.at_most(4, &format!("Color Key, {name}, half-size preview against export, worst 1 %"), preview_apart(c), cap);
        }
    }
}

fn luma_key(checks: &mut Checks, cases: &[Case]) {
    let caps = [
        ("i_white_on_black_srgb", 10.5),
        ("i_white_on_black", 12.5),
        ("i_black_on_white_srgb", 5.5),
        ("i_black_on_white", 8.8),
        ("j_logo_white_srgb", 3.0),
        ("j_logo_white", 5.0),
        ("j_logo_yellow_srgb", 4.0),
        ("j_logo_yellow", 4.0),
        ("j_logo_black_srgb", 3.9),
        ("j_logo_black", 5.0),
    ];
    for (name, cap) in caps {
        if let Some(c) = get(cases, name) {
            checks.at_most(5, &format!("Luma Key, {name}, edge error"), edge_and_rest(&keyed(c, "luma_key", &[]), &c.truth)[0], cap);
        }
    }
    let graphics: Vec<f32> = cases
        .par_iter()
        .filter(|c| c.scene.name.starts_with("i_") || c.scene.name.starts_with("j_") || c.scene.name.starts_with("k_"))
        .map(|c| edge_and_rest(&keyed(c, "luma_key", &[]), &c.truth).iter().sum())
        .collect();
    checks.at_least(5, "Luma Key, graphics scenes measured", graphics.len() as f32, 14.0);
    checks.at_most(5, "Luma Key, mean over the graphics scenes, edge plus rest", mean(&graphics), 23.5);
}

/// The largest change a key makes to a picture laid over a copy of its own clip, and how many
/// pixels it leaves fully opaque but not as they were.
fn over_itself(c: &Case, spill: f64) -> (f32, usize) {
    let out = keyed(c, "ultra_key", &[("setting", ParamValue::Choice(3)), ("spill", ParamValue::Float(spill))]);
    let under: Vec<Rgb> = c.src.px.as_chunks::<4>().0.iter().map(|p| [p[0], p[1], p[2]]).collect();
    let most = finish(&out, &under).into_iter().zip(&under).map(|(a, &b)| diff(a, b)).fold(0.0, f32::max);
    let touched =
        out.px.as_chunks::<4>().0.iter().zip(c.src.px.as_chunks::<4>().0).filter(|(a, b)| a[3] >= 1.0 && a.map(f32::to_bits) != b.map(f32::to_bits)).count();
    (most, touched)
}

fn ultra_key(checks: &mut Checks, cases: &[Case]) {
    if let Some(c) = get(cases, "g_greens") {
        let (new, old) = (keyed(c, "ultra_key", &[]), keyed_before(c, "ultra_key"));
        let at = |out: &Image, x: usize, y: usize| {
            // the mean coverage of the painted object around the point
            let v: Vec<f32> = (0..W * H)
                .filter(|&i| (i % W).abs_diff(x) <= 30 && (i / W).abs_diff(y) <= 60 && extra::greens_cover(i % W, i / W))
                .map(|i| out.px[i * 4 + 3])
                .collect();
            mean(&v)
        };
        for (name, x, y) in extra::GREENS {
            let floor = if name == "olive" || name == "teal" { 0.99 } else { at(&old, x, y) - 0.005 };
            checks.at_least(6, &format!("Ultra Key, {name} clothes, coverage"), at(&new, x, y), floor);
        }
    }
    let pairs: Vec<(&str, Report, Report)> = study::BEFORE
        .par_iter()
        .filter_map(|&(name, _)| {
            get(cases, name).map(|c| (name, report(&keyed(c, "ultra_key", &[]), &c.scene, &c.truth), report(&keyed_before(c, "ultra_key"), &c.scene, &c.truth)))
        })
        .collect();
    checks.at_least(6, "study scenes measured", pairs.len() as f32, 44.0);
    let worse = |v: &dyn Fn(&Report) -> f32| pairs.iter().filter(|p| p.0 != "fbc" && p.0 != "navyH").map(|p| v(&p.1) - v(&p.2)).fold(f32::MIN, f32::max);
    let inside = pairs.iter().map(|p| p.1.matte[INSIDE].mean - p.2.matte[INSIDE].mean).fold(f32::MIN, f32::max);
    checks.at_most(6, "matte error inside, most over today's on any scene", inside, 0.2);
    let average = |v: &dyn Fn(&Report) -> f32| mean(&pairs.iter().map(|p| v(&p.1)).collect::<Vec<_>>());
    checks.at_most(6, "mean matte edge %", average(&|r| r.matte[EDGE].mean), 9.0);
    checks.at_most(6, "mean over white", average(&|r| r.picture[WHITE].mean), 4.5);
    checks.at_most(6, "mean over the photo", average(&|r| r.picture[PHOTO].mean), 2.8);
    checks.at_most(6, "mean worst 1 % over white", average(&|r| r.picture[WHITE].worst), 75.0);
    for (name, cap) in [("c_motion", 8.0), ("b420_hair", 10.5)] {
        if let Some(p) = pairs.iter().find(|p| p.0 == name) {
            checks.at_most(6, &format!("{name}, matte edge %"), p.1.matte[EDGE].mean, cap);
        }
    }
    checks.at_most(6, "over white, most over today's on any scene but two", worse(&|r| r.picture[WHITE].mean), 0.3);
    checks.at_most(6, "over the photo, most over today's on any scene but two", worse(&|r| r.picture[PHOTO].mean), 0.3);
    for (name, white, photo) in [("fbc", 8.6, 5.9), ("navyH", 9.1, 6.0)] {
        if let Some(p) = pairs.iter().find(|p| p.0 == name) {
            checks.at_most(6, &format!("{name}, over white"), p.1.picture[WHITE].mean, white);
            checks.at_most(6, &format!("{name}, over the photo"), p.1.picture[PHOTO].mean, photo);
        }
    }
    if let Some(c) = get(cases, "d_glass") {
        let (new, old) = (seams(&keyed(c, "ultra_key", &[]), &c.truth), seams(&keyed_before(c, "ultra_key"), &c.truth));
        for ((part, ..), (new, old)) in crate::measure::GLASS.iter().zip(new.into_iter().zip(old)) {
            checks.at_most(6, &format!("glass and smoke, seam in {part}"), new, old);
        }
    }
    for name in ["a_edges", "has_noisy_edges", "c_motion", "d_glass", "g_greens", "sas"] {
        let Some(c) = get(cases, name) else { continue };
        checks.at_most(6, &format!("{name} over its own clip, Spill 0, largest change"), over_itself(c, 0.0).0, 0.005);
        checks.at_most(6, &format!("{name}, Spill 50, opaque pixels changed"), over_itself(c, 50.0).1 as f32, 0.0);
    }
}

/// The load of the machine, for reading times by.
fn load() -> String {
    let out = std::process::Command::new("sysctl").args(["-n", "vm.loadavg"]).output().ok().filter(|o| o.status.success());
    out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .or_else(|| std::fs::read_to_string("/proc/loadavg").ok().map(|s| s.trim().to_string()))
        .unwrap_or_else(|| "unknown".into())
}

/// How far from 1 the time of a key against itself may be for its time check to say anything.
const CONTROL: f32 = 0.1;

/// Median times of 15 runs on a 1920x1080 4:2:0 frame: the key before the newer look, the key as it
/// is, and the key before once more as a control, taken in turn, each going first in a third of the
/// rounds. Returns for each key the ratio of the key as it is to the key before, and of the control
/// to the key before, which is 1 on a machine whose load holds still.
pub fn times(cases: &[Case]) -> Vec<(&'static str, f32, f32)> {
    const FW: usize = 1920;
    const FH: usize = 1080;
    let Some(c) = cases.iter().find(|c| c.scene.name == "he_noisy_uneven").or_else(|| cases.first()) else { return Vec::new() };
    // the same scene three times as large
    let small = c.scene.composite();
    let big: Vec<Rgb> = (0..FW * FH).map(|i| small[(i / FW / 3) * W + (i % FW) / 3]).collect();
    let src = store::decode(&store::store_sized(&big, FW, FH, Store::Yuv420));
    println!(
        "\nTIME per 1920x1080 frame, {} threads, load average {}; before the newer look / now / before again (control), taken in turn",
        rayon::current_num_threads(),
        load()
    );
    let timed = |e: &filmcraft_project::EffectInstance| {
        // `render` copies the source; take that copy's own time away
        let t = Instant::now();
        let copy = src.clone();
        let copied = t.elapsed().as_secs_f64();
        std::hint::black_box(&copy);
        let t = Instant::now();
        std::hint::black_box(render(&src, e));
        ((t.elapsed().as_secs_f64() - copied).max(0.0) * 1000.0) as f32
    };
    ["ultra_key", "color_key", "luma_key", "logo_cutout"]
        .into_iter()
        .filter_map(|key| {
            let e = gated(key, c)?;
            let runs = [before(&e), e.clone(), before(&e)];
            let mut taken = [Vec::new(), Vec::new(), Vec::new()];
            for round in 0..15 {
                for i in (0..3).map(|k| (round + k) % 3) {
                    taken[i].push(timed(&runs[i]));
                }
            }
            for t in &mut taken {
                t.sort_by(f32::total_cmp);
            }
            let [old, new, again] = &taken;
            let (o, n, c) = (*old.get(7)?, *new.get(7)?, *again.get(7)?);
            println!("{key:11} {o:6.1} ms (best {:.1}) / {n:6.1} ms (best {:.1}) / {c:6.1} ms (best {:.1})", old.first()?, new.first()?, again.first()?);
            if key == "color_key" {
                for id in ["thin", "feather"] {
                    let mut with = e.clone();
                    set(&mut with, id, ParamValue::Float(5.0));
                    let mut t: Vec<f32> = (0..15).map(|_| timed(&with)).collect();
                    t.sort_by(f32::total_cmp);
                    println!("{key:11} with {id} 5: {:6.1} ms (best {:.1})", t.get(7)?, t.first()?);
                }
            }
            Some((key, n / o.max(0.001), c / o.max(0.001)))
        })
        .collect()
}

/// Run the checks of `step` (every step when `None`); true when all pass.
pub fn run(cases: &[Case], step: Option<u8>) -> bool {
    let wanted = |s: u8| step.is_none_or(|w| w == s);
    let mut checks = Checks::default();
    println!("\nGATE");
    if wanted(1) {
        bench(&mut checks, cases);
    }
    if wanted(3) {
        logo_cutout(&mut checks, cases);
    }
    if wanted(4) {
        color_key(&mut checks, cases);
        for (name, backing) in [("black", [0.0; 3]), ("green", [0.18, 0.66, 0.27])] {
            checks.at_most(4, &format!("Color Key, {name} picked, thin bar beside a white block, lost %"), thin_beside_bright("color_key", backing), 0.1);
        }
    }
    if wanted(5) {
        luma_key(&mut checks, cases);
        checks.at_most(5, "Luma Key, thin bar beside a white block, lost %", thin_beside_bright("luma_key", [0.0; 3]), 0.1);
    }
    if wanted(6) {
        ultra_key(&mut checks, cases);
    }
    let ratios = times(cases);
    let mut unmeasured = 0;
    for (key, step, cap) in [("color_key", 4, 1.7), ("luma_key", 5, 3.5), ("ultra_key", 6, 1.2)] {
        if let Some(r) = ratios.iter().find(|r| r.0 == key).filter(|_| wanted(step)) {
            if (r.2 - 1.0).abs() > CONTROL {
                unmeasured += 1;
                println!("SKIP step {step} | {key}, time against the key before: not measured (the key against itself gave {:.3})", r.2);
            } else {
                checks.at_most(step, &format!("{key}, time against the key before"), r.1, cap);
            }
        }
    }
    println!("\n{} checks, {} missed, {unmeasured} time checks not measured", checks.all, checks.missed);
    checks.all > 0 && checks.missed == 0 && unmeasured == 0
}
