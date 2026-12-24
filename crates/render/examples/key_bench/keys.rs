//! The four keys as the app renders them (`effects::apply`), their sliders, and a coarse search.

use filmcraft_project::effect::{find_effect, ultra_key_setting};
use filmcraft_project::{EffectInstance, ParamValue};
use filmcraft_render::Image;
use filmcraft_render::effects::{FxCtx, apply};
use filmcraft_time::Tick;

use crate::measure::{Truth, score};

pub fn render(src: &Image, e: &EffectInstance) -> Image {
    render_at(src, e, 1.0)
}

/// The key on a picture that is `px_scale` times the size of its source.
pub fn render_at(src: &Image, e: &EffectInstance, px_scale: f32) -> Image {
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

pub fn set(e: &mut EffectInstance, id: &str, v: ParamValue) {
    if let Some(p) = e.param_mut(id) {
        p.value = v;
    }
}

/// The parameters that give a key its newer look. An instance without them renders as a project
/// saved before them does.
pub const NEW_LOOK: [&str; 3] = ["fringe", "ultra_key_screen_model", "logo_keeps_color"];

/// `e` as a project saved before the newer look holds it.
pub fn before(e: &EffectInstance) -> EffectInstance {
    let mut e = e.clone();
    for id in NEW_LOOK {
        e.params.remove(id);
    }
    e
}

/// A key at its defaults with `picked` as its key colour, and with its newer look, which a new Luma Key has switched off.
pub fn fresh(id: &str, picked: [f32; 3]) -> Option<EffectInstance> {
    let mut e = find_effect(id)?.instance();
    let c = ParamValue::Color([picked[0], picked[1], picked[2], 1.0]);
    match id {
        "ultra_key" => set(&mut e, "key_color", c),
        "color_key" => set(&mut e, "color", c),
        "luma_key" => set(&mut e, "fringe", ParamValue::Bool(true)),
        "logo_cutout" => {
            set(&mut e, "background", ParamValue::Choice(2));
            set(&mut e, "color", c);
        }
        _ => {}
    }
    Some(e)
}

type Axis = (&'static str, Vec<ParamValue>);

fn floats(id: &'static str, v: &[f64]) -> Axis {
    (id, v.iter().map(|&x| ParamValue::Float(x)).collect())
}
fn bools(id: &'static str) -> Axis {
    (id, vec![ParamValue::Bool(false), ParamValue::Bool(true)])
}
fn steps(from: i32, to: i32, step: usize) -> Vec<f64> {
    (from..=to).step_by(step).map(f64::from).collect()
}

fn axes(id: &str) -> Vec<Axis> {
    match id {
        "ultra_key" => vec![
            floats("tolerance", &[0.0, 10.0, 25.0, 40.0, 50.0, 60.0, 75.0, 90.0, 100.0]),
            floats("transparency", &[0.0, 15.0, 30.0, 45.0, 60.0, 80.0, 100.0]),
            floats("pedestal", &[0.0, 5.0, 10.0, 20.0, 35.0, 50.0, 70.0]),
            floats("highlight", &[0.0, 10.0, 30.0, 60.0, 100.0]),
            floats("shadow", &[0.0, 25.0, 50.0, 75.0, 100.0]),
            floats("choke", &[0.0, 5.0, 10.0, 20.0, 40.0]),
            floats("soften", &[0.0, 2.0, 5.0, 10.0, 20.0]),
            floats("contrast", &[0.0, 10.0, 30.0, 60.0]),
            floats("mid_point", &[30.0, 50.0, 70.0]),
            floats("spill", &[0.0, 25.0, 50.0, 75.0, 100.0]),
            floats("desaturate", &[0.0, 25.0, 50.0, 100.0]),
            floats("range", &[0.0, 50.0, 100.0]),
            floats("spill_luma", &[0.0, 50.0, 100.0]),
        ],
        "color_key" => vec![
            floats("tolerance", &steps(0, 250, 10)),
            floats("feather", &[0.0, 2.0, 5.0, 10.0, 15.0, 20.0, 30.0, 40.0, 50.0]),
            floats("thin", &[-5.0, 0.0, 5.0]),
        ],
        "luma_key" => vec![floats("threshold", &steps(0, 100, 5)), floats("cutoff", &steps(0, 100, 5)), bools("invert")],
        _ => vec![
            floats("threshold", &[0.0, 1.0, 2.0, 5.0, 10.0, 20.0, 35.0, 50.0, 70.0]),
            floats("softness", &[0.0, 5.0, 10.0, 25.0, 50.0, 75.0, 90.0, 100.0]),
            bools("unmultiply"),
            bools("invert"),
            ("background", (0..3).map(ParamValue::Choice).collect()),
        ],
    }
}

fn try_one(src: &Image, t: &Truth, e: EffectInstance, best: &mut (f32, EffectInstance)) {
    let s = score(&render(src, &e), t);
    if s < best.0 - 1e-4 {
        *best = (s, e);
    }
}

/// Coarse search over the key's own sliders: a full grid over the first two sliders and the switches
/// of the small keys, then one slider at a time; the large one also starts from its three settings.
pub fn search(src: &Image, t: &Truth, start: &EffectInstance) -> EffectInstance {
    let mut start = start.clone();
    let ultra = start.effect == "ultra_key";
    if ultra {
        set(&mut start, "setting", ParamValue::Choice(3));
    }
    let mut best = (score(&render(src, &start), t), start.clone());
    let axes = axes(&start.effect);
    if ultra {
        for setting in 0..3 {
            let mut e = start.clone();
            for &(id, v) in ultra_key_setting(setting).unwrap_or_default() {
                set(&mut e, id, ParamValue::Float(v));
            }
            try_one(src, t, e, &mut best);
        }
    } else {
        // the two sliders that shape the matte, every pair, for every position of the switches
        let mut starts = vec![start.clone()];
        for (id, values) in axes.iter().filter(|(_, v)| matches!(v.first(), Some(ParamValue::Bool(_)))) {
            starts = starts
                .iter()
                .flat_map(|e| {
                    values.iter().map(move |v| {
                        let mut e = e.clone();
                        set(&mut e, id, v.clone());
                        e
                    })
                })
                .collect();
        }
        for from in &starts {
            for a in &axes[0].1 {
                for b in &axes[1].1 {
                    let mut e = from.clone();
                    set(&mut e, axes[0].0, a.clone());
                    set(&mut e, axes[1].0, b.clone());
                    try_one(src, t, e, &mut best);
                }
            }
        }
    }
    for _pass in 0..if ultra { 3 } else { 2 } {
        let before = best.0;
        for (id, values) in &axes {
            for v in values {
                let mut e = best.1.clone();
                set(&mut e, id, v.clone());
                try_one(src, t, e, &mut best);
            }
        }
        if best.0 >= before {
            break;
        }
    }
    best.1
}

/// The settings that differ from the defaults, for the report.
pub fn changed(e: &EffectInstance) -> String {
    let Some(def) = find_effect(&e.effect) else { return String::new() };
    let base = def.instance();
    let list: Vec<String> = e
        .params
        .iter()
        .filter(|(id, p)| !matches!(p.value, ParamValue::Color(_)) && base.params.get(*id).is_none_or(|q| q.value != p.value))
        .map(|(id, p)| match &p.value {
            ParamValue::Float(v) => format!("{id}={v}"),
            ParamValue::Bool(v) => format!("{id}={v}"),
            ParamValue::Choice(v) => format!("{id}={v}"),
            _ => id.clone(),
        })
        .collect();
    if list.is_empty() { "defaults".into() } else { list.join(" ") }
}
