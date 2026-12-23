//! A bench for the four colour keys (Ultra Key, Color Key, Luma Key, Logo Cutout): generated
//! footage whose true matte and colour are known, each key run through the function the app renders
//! with, its errors measured, its sliders checked, and pictures written to look at.
//!
//!     cargo run --release -p filmcraft-render --example key_bench -- [OUTPUT FOLDER] [SCENE FILTER]
//!     cargo run --release -p filmcraft-render --example key_bench -- --gate[=STEP]
//!
//! The first prints tables to compare before and after a change and asserts nothing. `--gate`
//! prints every scene at its settings, checks the targets of the planned changes (all, or those of
//! one step: 1, 3, 4, 5 or 6) and ends with a failure when one is missed.

mod extra;
mod gate;
mod keys;
mod measure;
mod scene;
mod sheet;
mod store;
mod study;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use filmcraft_project::effect::find_effect;
use filmcraft_project::{EffectInstance, ParamKind, ParamValue};
use filmcraft_render::Image;
use rayon::prelude::*;

use crate::keys::{changed, fresh, render, search, set};
use crate::measure::{DARK, EDGE, GLASS, INSIDE, OUTSIDE, PHOTO, REGIONS, Report, Truth, WHITE, objects, report, seams};
use crate::scene::{H, Rgb, Scene, W, enc};

/// The keys an editor might reach for on a scene.
fn keys_for(name: &str) -> &'static [&'static str] {
    match name.as_bytes().first() {
        Some(b'i') => &["luma_key", "logo_cutout"],
        Some(b'j') => &["logo_cutout", "color_key", "luma_key"],
        Some(b'k') => &["color_key", "ultra_key", "logo_cutout"],
        _ => &["ultra_key", "color_key", "logo_cutout"],
    }
}

/// The colour an eyedropper click gives: the mean of a 5x5 window of the half-size picture, here
/// the 10x10 full-size pixels around (x, y). `half` 0 takes the one pixel.
fn pick(src: &Image, x: usize, y: usize, half: usize) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let mut n = 0.0;
    for v in y.saturating_sub(half)..(y + half).max(y + 1) {
        for u in x.saturating_sub(half)..(x + half).max(x + 1) {
            let p = src.get_clamped(u as isize, v as isize);
            let e = enc([p[0], p[1], p[2]]);
            sum = std::array::from_fn(|k| sum[k] + e[k]);
            n += 1.0;
        }
    }
    sum.map(|v| (v / n * 255.0).round() / 255.0)
}

fn row(scene: &str, key: &str, setting: &str, r: &Report, params: &str) -> String {
    let m = r.matte.map(|s| format!("{:5.1}/{:5.1}", s.mean, s.worst)).join(" ");
    let c = r.colour.map(|s| format!("{:5.1}/{:5.1}", s.mean, s.worst)).join(" ");
    let p = r.picture.map(|s| format!("{:5.1}/{:5.1}", s.mean, s.worst)).join(" ");
    let d = r.dark.map(|s| format!("{:5.1}", s.mean)).join(" ");
    format!("{scene:24} {key:11} {setting:4} | {m} {:5.1} | {c} | {p} | {d} | {params}", r.partial)
}

const HEADER: &str = "scene                    key         set  | matte edge   inside      outside     partly | colour edge  inside      | over dark    white       photo       black       | dark by edge in out | settings changed";

/// The row of one output, and under it its solid objects and, for the glass scene, its seams.
fn lines(c: &Case, key: &str, setting: &str, out: &Image, params: &str) -> Vec<String> {
    let mut v = vec![row(c.scene.name, key, setting, &report(out, &c.scene, &c.truth), params)];
    let solid: Vec<String> = objects(out, &c.scene.alpha).iter().map(|(x, y, mean, low)| format!("({x},{y}) {mean:.3}/{low:.2}")).collect();
    if !solid.is_empty() {
        v.push(format!("    solid objects, mean/lowest coverage: {}", solid.join(" ")));
    }
    if c.scene.name.starts_with("d_glass") || c.scene.name.starts_with("dn") {
        let all: Vec<String> = GLASS.iter().zip(seams(out, &c.truth)).map(|((part, ..), s)| format!("{part} {s:.1}")).collect();
        v.push(format!("    seams over dark blue: {}", all.join(" ")));
    }
    v
}

pub struct Case {
    scene: Scene,
    truth: Truth,
    src: Image,
    /// The colour an eyedropper click on the backing gives.
    picked: [f32; 3],
}

fn case(scene: Scene, photo: &[Rgb]) -> Case {
    let truth = Truth::new(&scene, photo);
    let src = store::decode(&store::store(&scene.composite(), scene.store));
    // top right corner: backing in every scene
    let picked = pick(&src, W - 20, 20, 5);
    Case { scene, truth, src, picked }
}

struct Run {
    key: &'static str,
    default: EffectInstance,
    best: EffectInstance,
}

fn run_case(c: &Case, out: &std::path::Path) -> Vec<String> {
    let picked = c.picked;
    let runs: Vec<Run> = keys_for(c.scene.name)
        .iter()
        .filter_map(|&key| {
            let default = fresh(key, picked)?;
            let best = search(&c.src, &c.truth, &default);
            Some(Run { key, default, best })
        })
        .collect();
    let dir = out.join(c.scene.name);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("cannot make {}: {e}", dir.display());
    }
    let source = sheet::picture(&measure::finish(&c.src, &c.truth.backings[DARK]));
    let answer_matte = sheet::matte(c.scene.alpha.iter().copied());
    let answer = [sheet::picture(&c.truth.dark), sheet::picture(&c.truth.white), sheet::picture(&c.truth.photo)];
    sheet::save(&dir.join("source.png"), &source);
    sheet::save(&dir.join("answer_matte.png"), &answer_matte);
    sheet::save(&dir.join("answer_dark.png"), &answer[0]);
    let mut rows = vec![vec![source.clone(), answer_matte.clone(), answer[0].clone(), answer[1].clone(), answer[2].clone()]];
    let mut out_lines = Vec::new();
    let mut zoom = vec![answer[0].clone()];
    for r in &runs {
        for (setting, e) in [("def", &r.default), ("best", &r.best)] {
            let img = render(&c.src, e);
            out_lines.extend(lines(c, r.key, setting, &img, &changed(e)));
            let m = sheet::matte(img.px.as_chunks::<4>().0.iter().map(|p| p[3]));
            let [dark, white, photo] = [DARK, WHITE, PHOTO].map(|b| sheet::picture(&measure::finish(&img, &c.truth.backings[b])));
            sheet::save(&dir.join(format!("{}_{setting}_matte.png", r.key)), &m);
            sheet::save(&dir.join(format!("{}_{setting}_result.png", r.key)), &dark);
            if setting == "best" {
                zoom.push(dark.clone());
            }
            rows.push(vec![source.clone(), m, dark, white, photo]);
        }
    }
    // rows: truth, then each key at its defaults and at its best, in the order of `keys_for`
    sheet::sheet(&dir.join("sheet.png"), &rows);
    if let Some(first) = zoom.get(1) {
        // columns: the answer, then each key at its best
        let at = sheet::worst_window(&zoom[0], first);
        sheet::crops(&dir.join("zoom_best.png"), at, &zoom);
    }
    out_lines
}

/// The rows of every key that fits the scene, each at the settings the targets are set for.
fn settled(c: &Case) -> Vec<String> {
    keys_for(c.scene.name)
        .iter()
        .chain(["luma_key"].iter().filter(|_| !keys_for(c.scene.name).contains(&"luma_key")))
        .filter_map(|&key| gate::gated(key, c).map(|e| (key, e)))
        .flat_map(|(key, e)| lines(c, key, "gate", &render(&c.src, &e), &changed(&e)))
        .collect()
}

/// The largest change, in 8-bit steps over dark blue, and the share of pixels that changed.
fn difference(a: &Image, b: &Image, grey: &[Rgb]) -> (u8, f32) {
    let (a, b) = (sheet::picture(&measure::finish(a, grey)), sheet::picture(&measure::finish(b, grey)));
    let d: Vec<u8> = a.iter().zip(&b).map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0)).collect();
    (d.iter().copied().max().unwrap_or(0), d.iter().filter(|&&v| v > 0).count() as f32 * 100.0 / d.len().max(1) as f32)
}

/// Move every slider of every key alone, to both ends of its range, and compare pictures.
fn sliders(cases: &[Case]) {
    println!("\nSLIDERS moved alone to each end of the range from a starting point: largest change (8-bit steps over dark blue) / most pixels changed (%)");
    let probes = ["ha_noisy_edges", "d_glass", "g_greens", "k_flat_colour", "i_white_on_black", "j_logo_yellow"];
    // Luma Key and Color Key also start from a working setting: at their defaults one slider can
    // hide another.
    let starts: [(&str, &str, &[(&str, ParamValue)]); 6] = [
        ("ultra_key", "defaults (Setting = Default)", &[]),
        ("ultra_key", "Setting = Custom, contrast 30", &[("setting", ParamValue::Choice(3)), ("contrast", ParamValue::Float(30.0))]),
        ("color_key", "defaults", &[]),
        ("color_key", "tolerance 60, feather 10", &[("tolerance", ParamValue::Float(60.0)), ("feather", ParamValue::Float(10.0))]),
        ("luma_key", "threshold 60, cutoff 20", &[("threshold", ParamValue::Float(60.0)), ("cutoff", ParamValue::Float(20.0))]),
        ("logo_cutout", "defaults + picked Custom colour", &[]),
    ];
    for (key, label, params) in starts {
        let Some(def) = find_effect(key) else { continue };
        println!("-- {key}, from {label}");
        for p in &def.params {
            let values: Vec<ParamValue> = match &p.kind {
                ParamKind::Float { min, max, .. } => vec![ParamValue::Float(*min), ParamValue::Float(*max)],
                ParamKind::Angle => vec![ParamValue::Float(90.0)],
                ParamKind::Bool => vec![ParamValue::Bool(false), ParamValue::Bool(true)],
                ParamKind::Choice(c) => (0..c.len() as u32).map(ParamValue::Choice).collect(),
                ParamKind::Color => vec![ParamValue::Color([1.0, 0.0, 1.0, 1.0])],
                _ => Vec::new(),
            };
            let (mut most, mut share) = (0u8, 0.0f32);
            for c in cases.iter().filter(|c| probes.contains(&c.scene.name)) {
                let Some(mut base) = fresh(key, pick(&c.src, W - 20, 20, 5)) else { continue };
                for (id, v) in params {
                    set(&mut base, id, v.clone());
                }
                let before = render(&c.src, &base);
                for v in &values {
                    let mut e = base.clone();
                    set(&mut e, p.id, v.clone());
                    let (m, s) = difference(&before, &render(&c.src, &e), &c.truth.backings[DARK]);
                    (most, share) = (most.max(m), share.max(s));
                }
            }
            println!("{:14} {most:3} / {share:5.1}{}", p.id, if most == 0 { "   DOES NOTHING" } else { "" });
        }
    }
}

/// The same key picked from different places of a noisy or uneven screen.
fn picks(cases: &[Case]) {
    println!("\nPICKS from 9 places of the backing: matte error at the key's defaults (Color Key: tolerance 60 feather 10), mean %, best..worst place");
    for c in cases.iter().filter(|c| ["a_edges", "ha_noisy_edges", "e_uneven", "he_noisy_uneven"].contains(&c.scene.name)) {
        // windows of 10x10 that hold backing only, spread over the frame
        let spots: Vec<(usize, usize)> = [20, W / 2, W - 20].iter().flat_map(|&x| [20, H / 2, H - 20].map(|y| (x, y))).collect();
        let spots: Vec<(usize, usize)> = spots
            .into_iter()
            .map(|(mut x, y)| {
                let free = |x: usize| (y - 5..y + 5).all(|v| (x - 5..x + 5).all(|u| c.scene.alpha[v * W + u] == 0.0));
                while x > 10 && !free(x) {
                    x -= 10;
                }
                (x, y)
            })
            .collect();
        for key in ["ultra_key", "color_key"] {
            for (label, half) in [("one pixel", 0), ("eyedropper 5x5", 5)] {
                let results: Vec<(Report, [f32; 3])> = spots
                    .iter()
                    .filter_map(|&(x, y)| {
                        let colour = pick(&c.src, x, y, half);
                        let mut e = fresh(key, colour)?;
                        if key == "color_key" {
                            set(&mut e, "tolerance", ParamValue::Float(60.0));
                            set(&mut e, "feather", ParamValue::Float(10.0));
                        }
                        Some((report(&render(&c.src, &e), &c.scene, &c.truth), colour))
                    })
                    .collect();
                let range = |r: usize| {
                    let v = results.iter().map(|(x, _)| x.matte[r].mean);
                    format!("{} {:5.1}..{:5.1}", REGIONS[r], v.clone().fold(f32::MAX, f32::min), v.fold(0.0, f32::max))
                };
                let green = results.iter().map(|(_, p)| p[1] * 255.0);
                println!(
                    "{:17} {key:11} {label:15} {}  {}  {}  (picked G {:.0}..{:.0})",
                    c.scene.name,
                    range(OUTSIDE),
                    range(INSIDE),
                    range(EDGE),
                    green.clone().fold(f32::MAX, f32::min),
                    green.fold(0.0, f32::max)
                );
            }
        }
    }
}

fn main() -> ExitCode {
    let start = Instant::now();
    let (flags, args): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let gate = flags.iter().find_map(|f| f.strip_prefix("--gate"));
    let mut args = args.into_iter();
    let out = args.next().map_or_else(|| PathBuf::from("target/key_bench"), PathBuf::from);
    let filter = args.next().unwrap_or_default();
    let photo = scene::photo();
    let first = scene::scenes();
    let listed: Vec<&str> = first.iter().map(|s| s.name).collect();
    let cases: Vec<Case> =
        extra::all(first).into_iter().filter(|s| s.name.contains(&filter)).collect::<Vec<_>>().into_par_iter().map(|s| case(s, &photo)).collect();
    if let Some(step) = gate {
        println!("RESULTS {W}x{H}, each key at the settings of its targets. Matte error % (mean/worst 1%), colour and picture error in 8-bit steps.\n{HEADER}");
        let all: Vec<Vec<String>> = cases.par_iter().map(settled).collect();
        for l in all.iter().flatten() {
            println!("{l}");
        }
        let passed = gate::run(&cases, step.strip_prefix('=').and_then(|s| s.parse().ok()));
        println!("whole run {:.0} s", start.elapsed().as_secs_f32());
        return if passed { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    // the scenes of the first set are searched for their best settings, the rest shown as set
    let (searched, more): (Vec<Case>, Vec<Case>) = cases.into_iter().partition(|c| listed.contains(&c.scene.name));
    gate::times(&searched);
    sliders(&searched);
    picks(&searched);
    println!("\nRESULTS {W}x{H}. Matte error % (mean/worst 1%), colour error of what stays and picture error in 8-bit steps.\n{HEADER}");
    let mut all: Vec<Vec<String>> = searched.par_iter().map(|c| run_case(c, &out)).collect();
    all.extend(more.par_iter().map(settled).collect::<Vec<_>>());
    for l in all.iter().flatten() {
        println!("{l}");
    }
    println!("\npictures: {}\nwhole run {:.0} s", out.display(), start.elapsed().as_secs_f32());
    ExitCode::SUCCESS
}
