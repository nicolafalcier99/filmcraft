//! On-screen transform handles on the Program monitor (#639), driven headless through the control
//! channel: selecting Motion (or the Transform effect) in Effect Controls shows a box with handles
//! and the anchor point; dragging moves, scales, rotates and moves the anchor point, one undo
//! step per drag, keying the playhead when the stopwatch is on. Clicking an effect header selects
//! it and only its arrow twirls it; double-clicking a clip's picture selects its Motion.
//!
//! With `FILMCRAFT_UI_SHOTS=<dir>` the tests also render the UI with wgpu and write PNGs there.

use std::sync::mpsc::channel;

use crate::support::{Drive, demo_session, driver, save_settled_shot, start};
use filmcraft_project::{ClipId, ParamValue};
use filmcraft_time::Tick;
use filmcraft_ui_egui::FilmcraftApp;
use serde_json::{Value, json};

driver!(Driver);

impl Driver {
    fn demo() -> Self {
        let session = demo_session();
        let (tx, rx) = channel();
        let app = FilmcraftApp::new(session, &egui::Context::default()).with_control(rx);
        let shots = std::env::var_os("FILMCRAFT_UI_SHOTS").map(std::path::PathBuf::from);
        // frames 1/60 s apart, so that two clicks make a double-click
        let mut b = crate::support::harness().with_size(egui::vec2(1600.0, 980.0)).with_step_dt(1.0 / 60.0).with_max_steps(10_000);
        if shots.is_some() {
            b = b.wgpu().with_pixels_per_point(1.0);
        }
        let harness = b.build_eframe(move |cc| {
            filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
            app
        });
        let mut d = start(Driver { harness, tx });
        d.ok("ui.set", json!({"workspace": "Effects"}));
        d
    }
    fn find(&mut self, id: &str) -> Option<[f64; 4]> {
        self.element_rect(id)
    }
    fn rect(&mut self, id: &str) -> [f64; 4] {
        self.find(id).unwrap_or_else(|| panic!("no element {id}"))
    }
    fn center(&mut self, id: &str) -> (f64, f64) {
        let r = self.rect(id);
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }
    fn drag_from(&mut self, (x, y): (f64, f64), dx: f64, dy: f64) {
        self.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + dx, "y": y + dy}, "steps": 6}));
        self.frames(2);
    }
    fn drag(&mut self, id: &str, dx: f64, dy: f64) {
        let at = self.center(id);
        self.drag_from(at, dx, dy);
    }
    fn undo_len(&mut self) -> usize {
        self.exec("history.list", json!({}))["undo"].as_array().unwrap().len()
    }
    fn selected_effect(&mut self) -> Value {
        self.exec("state.inspect", json!({}))["selected_effect"].clone()
    }
    /// The first V1 clip, selected, with the playhead in its middle.
    fn first_clip(&mut self) -> (u64, i64) {
        let seq = self.exec("sequence.inspect", json!({}));
        let clip = &seq["video"][0]["items"][0];
        let (id, start, dur) = (clip["clip"].as_u64().unwrap(), clip["start"].as_i64().unwrap(), clip["duration"].as_i64().unwrap());
        self.exec("playhead.set", json!({"time": start + dur / 2}));
        self.exec("timeline.select", json!({"clips": [id]}));
        self.frames(3);
        (id, start + dur / 2)
    }
    /// A parameter of a clip's effect: its value at the playhead and its keyframe times.
    fn param(&self, clip: u64, effect: &str, param: &str) -> (ParamValue, Vec<Tick>) {
        let app = self.harness.state();
        let it = app.session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1;
        let mt = it.source_time_at(app.session.playhead());
        let p = it.effect(effect).unwrap().param(param).unwrap();
        (p.value_at(mt), p.keyframes.iter().map(|k| k.time).collect())
    }
    fn num(&self, clip: u64, effect: &str, param: &str) -> f64 {
        self.param(clip, effect, param).0.as_f64().unwrap()
    }
    fn point(&self, clip: u64, effect: &str, param: &str) -> (f64, f64) {
        match self.param(clip, effect, param).0 {
            ParamValue::Vec2(v) => (v.x, v.y),
            other => panic!("{param} is not a point: {other:?}"),
        }
    }
    fn shot(&mut self, name: &str) {
        save_settled_shot(self, &format!("{name}.png"));
    }
    /// A point outside the top-right corner of the box `key`, past the handle's reach, where a
    /// press rotates the box.
    fn beside_top_right(&mut self, key: &str) -> (f64, f64) {
        let (x, y) = self.center(&format!("{key}.handle.1"));
        (x + 16.0, y - 16.0)
    }
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1.5 && (a.1 - b.1).abs() < 1.5
}

/// The box's corner handles, clockwise from the top left.
const CORNERS: [&str; 4] = ["0", "1", "2", "3"];

const HANDLES: [&str; 12] = [
    "program.transform",
    "program.transform.box",
    "program.transform.anchor",
    "program.transform.rotate.1",
    "program.transform.handle.0",
    "program.transform.handle.1",
    "program.transform.handle.2",
    "program.transform.handle.3",
    "program.transform.handle.4",
    "program.transform.handle.5",
    "program.transform.handle.6",
    "program.transform.handle.7",
];

#[test]
fn motion_handles_move_scale_rotate_and_move_the_anchor() {
    let mut d = Driver::demo();
    let (clip, _) = d.first_clip();
    // half size, so the whole box and the corners' rotate zones are on the monitor
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
    d.frames(2);
    assert!(d.find("program.transform").is_none(), "no handles before Motion is selected");
    d.click("effectControls.effect.motion");
    assert_eq!(d.selected_effect(), json!({"clip": clip, "effect": "motion", "instance": 0}));
    for id in HANDLES {
        d.rect(id);
    }
    d.shot("transform-motion-selected");

    // a drag inside the box (away from the anchor point) moves the picture: one undo step
    let undo = d.undo_len();
    let p0 = d.point(clip, "motion", "position");
    let b = d.rect("program.transform.box");
    let pic = d.rect("program.picture");
    d.drag_from((b[0] + b[2] * 0.3, b[1] + b[3] * 0.3), 40.0, 20.0);
    let p1 = d.point(clip, "motion", "position");
    let k = 1920.0 / pic[2];
    assert!((p1.0 - p0.0 - 40.0 * k).abs() < 2.0 * k && (p1.1 - p0.1 - 20.0 * k).abs() < 2.0 * k, "{p0:?} → {p1:?} (×{k})");
    assert_eq!(d.num(clip, "motion", "scale"), 50.0);
    assert_eq!(d.undo_len(), undo + 1, "one undo step per drag");
    assert!(d.param(clip, "motion", "position").1.is_empty(), "the stopwatch is off: no keyframe");

    // a corner scales both axes about the anchor point (Uniform Scale is on); a press a few points
    // beside the handle's square, outside the box, still takes it
    let undo = d.undo_len();
    let (hx, hy) = d.center("program.transform.handle.2");
    d.drag_from((hx + 4.0, hy + 4.0), 30.0, 30.0);
    let s = d.num(clip, "motion", "scale");
    assert!(s > 55.0, "scale {s}");
    assert_eq!(d.point(clip, "motion", "position"), p1, "scaling keeps the position");
    assert_eq!(d.undo_len(), undo + 1);

    // outside the box rotates: down from the top-right corner's rotate spot turns clockwise (the
    // spot an automation press at `rotate.1` lands on, past the corner handle's reach)
    d.drag("program.transform.rotate.1", 0.0, 60.0);
    let r = d.num(clip, "motion", "rotation");
    assert!(r > 5.0, "rotation {r}");
    d.shot("transform-motion-rotated");

    // the anchor point moves over the picture, which stays where it is
    let corners: Vec<(f64, f64)> = CORNERS.iter().map(|n| d.center(&format!("program.transform.handle.{n}"))).collect();
    let (a0, p2) = (d.point(clip, "motion", "anchor"), d.point(clip, "motion", "position"));
    let at = d.center("program.transform.anchor");
    let undo = d.undo_len();
    d.drag("program.transform.anchor", 30.0, 20.0);
    assert!(near(d.center("program.transform.anchor"), (at.0 + 30.0, at.1 + 20.0)), "the anchor point follows the pointer");
    for (n, c) in CORNERS.iter().zip(&corners) {
        assert!(near(d.center(&format!("program.transform.handle.{n}")), *c), "corner {n} stays put");
    }
    assert_ne!(d.point(clip, "motion", "anchor"), a0);
    let p3 = d.point(clip, "motion", "position");
    assert!((p3.0 - p2.0 - 30.0 * k).abs() < 2.0 * k && (p3.1 - p2.1 - 20.0 * k).abs() < 2.0 * k, "position {p2:?} → {p3:?}");
    assert_eq!(d.undo_len(), undo + 1, "anchor and position change in one undo step");
    d.exec("edit.undo", json!({}));
    assert_eq!((d.point(clip, "motion", "anchor"), d.point(clip, "motion", "position")), (a0, p2));

    // Uniform Scale off: a side handle changes only the width, the top only the height
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "rotation", "value": 0.0}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "uniform_scale", "value": false}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale_width", "value": 50.0}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
    d.frames(2);
    d.drag("program.transform.handle.5", 30.0, 10.0);
    assert!(d.num(clip, "motion", "scale_width") > 55.0);
    assert_eq!(d.num(clip, "motion", "scale"), 50.0);
    let w = d.num(clip, "motion", "scale_width");
    d.drag("program.transform.handle.4", 10.0, -30.0);
    assert!(d.num(clip, "motion", "scale") > 55.0);
    assert_eq!(d.num(clip, "motion", "scale_width"), w);
    // a corner changes both, each by its own side
    d.drag("program.transform.handle.2", 30.0, 0.0);
    assert!(d.num(clip, "motion", "scale_width") > w + 3.0);
    d.shot("transform-motion-non-uniform");

    // a click outside the box lets go of it
    let b = d.rect("program.transform.box");
    d.ok("ui.click", json!({"x": b[0] - 40.0, "y": b[1] + b[3] / 2.0}));
    d.frames(2);
    assert_eq!(d.selected_effect(), Value::Null);
    assert!(d.find("program.transform").is_none());
}

#[test]
fn a_drag_keys_the_playhead_and_headers_select_while_arrows_twirl() {
    let mut d = Driver::demo();
    let (clip, mid) = d.first_clip();
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
    // stopwatch on at the middle of the clip, then a second further on
    d.exec("effects.toggleAnimation", json!({"clip": clip, "effect": "motion", "param": "position"}));
    let key0 = d.param(clip, "motion", "position").1;
    assert_eq!(key0.len(), 1);
    d.exec("playhead.set", json!({"time": mid + filmcraft_time::TICKS_PER_SECOND}));
    d.frames(2);
    // clicking a property (its name) selects Motion too
    let (sx, sy) = d.center("effectControls.motion.scale.stopwatch");
    d.ok("ui.click", json!({"x": sx + 30.0, "y": sy}));
    d.frames(2);
    assert_eq!(d.selected_effect(), json!({"clip": clip, "effect": "motion", "instance": 0}));
    let p0 = d.point(clip, "motion", "position");
    let undo = d.undo_len();
    let b = d.rect("program.transform.box");
    d.drag_from((b[0] + b[2] * 0.3, b[1] + b[3] * 0.3), -30.0, 15.0);
    let (moved, keys) = d.param(clip, "motion", "position");
    assert_eq!(keys.len(), 2, "a keyframe at the playhead: {keys:?}");
    assert!(keys.contains(&key0[0]));
    assert_ne!(moved, ParamValue::Vec2(filmcraft_geom::Vec2::new(p0.0, p0.1)));
    assert_eq!(d.undo_len(), undo + 1);
    // the first keyframe keeps its value
    d.exec("playhead.set", json!({"time": mid}));
    d.frames(2);
    assert_eq!(d.point(clip, "motion", "position"), p0);

    // the header selects without twirling; the arrow twirls without selecting
    d.exec("effects.select", json!({"none": true}));
    d.click("effectControls.effect.motion");
    assert_eq!(d.selected_effect(), json!({"clip": clip, "effect": "motion", "instance": 0}));
    assert!(d.find("effectControls.motion.position.stopwatch").is_some(), "Motion is still open");
    d.click("effectControls.effect.motion.twirl");
    assert!(d.find("effectControls.motion.position.stopwatch").is_none(), "the arrow folds Motion");
    assert_eq!(d.selected_effect(), json!({"clip": clip, "effect": "motion", "instance": 0}));
    d.click("effectControls.effect.motion.twirl");
    assert!(d.find("effectControls.motion.position.stopwatch").is_some(), "and opens it again");
    // selecting another effect hides the handles: Opacity has none
    d.click("effectControls.effect.opacity");
    assert_eq!(d.selected_effect(), json!({"clip": clip, "effect": "opacity", "instance": 0}));
    assert!(d.find("program.transform").is_none());
}

#[test]
fn transform_effect_handles_and_double_click_selection() {
    let mut d = Driver::demo();
    let (clip, _) = d.first_clip();
    d.exec("effects.apply", json!({"clips": [clip], "effect": "transform"}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "transform", "param": "scale_height", "value": 50.0}));
    d.frames(2);
    // fold the fixed effects so the Transform header is on screen
    for fx in ["motion", "opacity", "time_remap"] {
        d.click(&format!("effectControls.effect.{fx}.twirl"));
    }
    d.click("effectControls.effect.transform");
    assert_eq!(d.selected_effect(), json!({"clip": clip, "effect": "transform", "instance": 0}));
    for id in HANDLES {
        d.rect(id);
    }
    d.shot("transform-effect-selected");
    let motion = d.point(clip, "motion", "position");
    let p0 = d.point(clip, "transform", "position");
    let b = d.rect("program.transform.box");
    d.drag_from((b[0] + b[2] * 0.3, b[1] + b[3] * 0.3), 40.0, 0.0);
    let p1 = d.point(clip, "transform", "position");
    assert!(p1.0 > p0.0 + 20.0 && (p1.1 - p0.1).abs() < 1e-6, "{p0:?} → {p1:?}");
    assert_eq!(d.point(clip, "motion", "position"), motion, "Motion is left alone");
    d.drag("program.transform.handle.2", 30.0, 30.0);
    assert!(d.num(clip, "transform", "scale_height") > 55.0);
    let at = d.beside_top_right("program.transform");
    d.drag_from(at, 0.0, 60.0);
    assert!(d.num(clip, "transform", "rotation") > 5.0);
    d.exec("effects.setParam", json!({"clip": clip, "effect": "transform", "param": "rotation", "value": 0.0}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "transform", "param": "uniform_scale", "value": false}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "transform", "param": "scale_width", "value": 50.0}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "transform", "param": "scale_height", "value": 50.0}));
    d.frames(2);
    d.drag("program.transform.handle.7", -30.0, 0.0);
    assert!(d.num(clip, "transform", "scale_width") > 55.0);
    assert_eq!(d.num(clip, "transform", "scale_height"), 50.0);
    let corners: Vec<(f64, f64)> = CORNERS.iter().map(|n| d.center(&format!("program.transform.handle.{n}"))).collect();
    d.drag("program.transform.anchor", -25.0, 15.0);
    for (n, c) in CORNERS.iter().zip(&corners) {
        assert!(near(d.center(&format!("program.transform.handle.{n}")), *c), "corner {n} stays put");
    }

    // double-clicking a picture selects its clip's Motion: the overlay on V2, then V1 under it
    let seq = d.exec("sequence.inspect", json!({}));
    let overlay = seq["video"][1]["items"][0]["clip"].as_u64().unwrap();
    let start = seq["video"][1]["items"][0]["start"].as_i64().unwrap();
    d.exec("playhead.set", json!({"time": start + filmcraft_time::TICKS_PER_SECOND}));
    d.frames(3);
    let pic = d.rect("program.picture");
    d.ok("ui.click", json!({"x": pic[0] + pic[2] * 0.8, "y": pic[1] + pic[3] * 0.76, "count": 2}));
    d.frames(3);
    assert_eq!(d.selected_effect(), json!({"clip": overlay, "effect": "motion", "instance": 0}));
    let sel = d.exec("state.inspect", json!({}))["selection"].clone();
    assert!(sel.as_array().unwrap().contains(&json!(overlay)), "{sel}");
    d.rect("program.transform.anchor");
    d.shot("transform-double-click-overlay");
    // half a second later, or egui counts the next clicks as a triple click
    d.frames(30);
    d.ok("ui.click", json!({"x": pic[0] + pic[2] * 0.2, "y": pic[1] + pic[3] * 0.2, "count": 2}));
    d.frames(3);
    let under = d.exec("sequence.inspect", json!({}))["video"][0]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| {
            let (s, l) = (it["start"].as_i64().unwrap(), it["duration"].as_i64().unwrap());
            (s..s + l).contains(&(start + filmcraft_time::TICKS_PER_SECOND))
        })
        .unwrap()["clip"]
        .as_u64()
        .unwrap();
    assert_eq!(d.selected_effect(), json!({"clip": under, "effect": "motion", "instance": 0}));
}

/// Holds `handle` and moves it along the line to the anchor point, past it and back to the press
/// point, reading `effect`'s `param` after each move: past the anchor point the box keeps its
/// smallest size instead of flipping, and back at the press the value is the one at the press,
/// before the release, which leaves one undo step.
fn scale_through_the_anchor(d: &mut Driver, clip: u64, effect: &str, param: &str, handle: &str) {
    let s0 = d.num(clip, effect, param);
    let h = d.center(&format!("program.transform.handle.{handle}"));
    let a = d.center("program.transform.anchor");
    let at = |t: f64| (h.0 + (a.0 - h.0) * t, h.1 + (a.1 - h.1) * t);
    let undo = d.undo_len();
    d.ok("ui.click", json!({"x": h.0, "y": h.1, "hold": true}));
    d.frames(2);
    let read = |d: &mut Driver, t: f64| {
        let (x, y) = at(t);
        d.ok("ui.move", json!({"x": x, "y": y}));
        d.frames(2);
        d.num(clip, effect, param)
    };
    let half = read(d, 0.5);
    assert!(half < s0, "{param} shrinks on the way in: {s0} → {half}");
    let past: Vec<f64> = [1.3, 1.8, 1.3].iter().map(|&t| read(d, t)).collect();
    for s in &past {
        assert!(*s < 0.02 * s0, "{param} {s} past the anchor point stays at its smallest ({s0} at the press, {past:?})");
    }
    let back = read(d, 0.5);
    assert!(back > past[2] && (back - half).abs() <= 0.005 * s0, "{param} grows again under the pointer: {back} (was {half})");
    let end = read(d, 0.0);
    assert!((end - s0).abs() <= 0.005 * s0, "{param} {end} back at the press point, {s0} at the press");
    d.ok("ui.release", json!({"x": h.0, "y": h.1}));
    d.frames(2);
    assert!((d.num(clip, effect, param) - end).abs() <= 1e-9, "the release keeps the value");
    assert_eq!(d.undo_len(), undo + 1, "one undo step per drag");
}

/// A corner or side handle dragged through the anchor point and back keeps following the pointer
/// (Motion with Uniform Scale on and off, and the Transform effect).
#[test]
fn a_scale_handle_dragged_through_the_anchor_stops_there_and_follows_back() {
    let mut d = Driver::demo();
    let (clip, _) = d.first_clip();
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
    d.frames(2);
    d.click("effectControls.effect.motion");
    scale_through_the_anchor(&mut d, clip, "motion", "scale", "2");
    scale_through_the_anchor(&mut d, clip, "motion", "scale", "0");

    // Uniform Scale off: a side handle sets the width alone
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "uniform_scale", "value": false}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale_width", "value": 50.0}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
    d.frames(2);
    scale_through_the_anchor(&mut d, clip, "motion", "scale_width", "5");
    assert_eq!(d.num(clip, "motion", "scale"), 50.0);

    // the Transform effect inside a full-size Motion
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "uniform_scale", "value": true}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 100.0}));
    d.exec("effects.apply", json!({"clips": [clip], "effect": "transform"}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "transform", "param": "scale_height", "value": 50.0}));
    d.frames(2);
    for fx in ["motion", "opacity", "time_remap"] {
        d.click(&format!("effectControls.effect.{fx}.twirl"));
    }
    d.click("effectControls.effect.transform");
    assert_eq!(d.selected_effect(), json!({"clip": clip, "effect": "transform", "instance": 0}));
    scale_through_the_anchor(&mut d, clip, "transform", "scale_height", "2");
}

/// Backspace with an effect selected in Effect Controls removes that effect, not the clip (#1354);
/// Motion cannot be removed and the clip stays too.
#[test]
fn backspace_in_effect_controls_removes_the_selected_effect_not_the_clip() {
    let mut d = Driver::demo();
    let (clip, _) = d.first_clip();
    d.exec("effects.apply", json!({"clips": [clip], "effect": "transform"}));
    d.frames(2);
    for fx in ["motion", "opacity", "time_remap"] {
        d.click(&format!("effectControls.effect.{fx}.twirl"));
    }
    d.click("effectControls.effect.transform");
    assert_eq!(d.app().ui.focused, filmcraft_ui_egui::dock::PanelKind::EffectControls, "the click focused Effect Controls");
    let has = |d: &mut Driver, fx: &str| d.app().session.active_sequence().unwrap().find_item(ClipId(clip)).is_some_and(|(_, it)| it.effect(fx).is_some());
    assert!(has(&mut d, "transform"));
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(clip)).is_some(), "the clip stays");
    assert!(!has(&mut d, "transform"), "the selected effect is gone");
    // Motion is fixed: Backspace leaves both alone
    d.click("effectControls.effect.motion");
    assert_eq!(d.app().ui.focused, filmcraft_ui_egui::dock::PanelKind::EffectControls, "the click focused Effect Controls");
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert!(has(&mut d, "motion"));
    assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(clip)).is_some(), "the clip stays");
}

/// Backspace with a mask row selected in Effect Controls removes the mask (one undo step), not the clip.
#[test]
fn backspace_in_effect_controls_removes_the_selected_mask_not_the_clip() {
    let mut d = Driver::demo();
    let (clip, _) = d.first_clip();
    d.exec("effects.apply", json!({"clips": [clip], "effect": "transform"}));
    d.frames(2);
    for fx in ["motion", "opacity", "time_remap"] {
        d.click(&format!("effectControls.effect.{fx}.twirl"));
    }
    d.click("effectControls.effect.transform");
    assert_eq!(d.app().ui.focused, filmcraft_ui_egui::dock::PanelKind::EffectControls, "the click focused Effect Controls");
    d.exec("masks.add", json!({"clip": clip, "effect": "transform", "shape": "ellipse"}));
    d.frames(2);
    let st = |d: &mut Driver| {
        let a = d.app();
        let masks = a.session.active_sequence().unwrap().find_item(ClipId(clip)).map(|(_, it)| it.effect("transform").map_or(0, |e| e.masks.len()));
        (masks, a.session.state.selected_mask.is_some(), a.session.state.selected_effect.is_none())
    };
    assert_eq!(st(&mut d), (Some(1), true, true), "a mask row is selected, no effect");
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(clip)).is_some(), "the clip stays");
    assert_eq!(st(&mut d).0, Some(0), "the mask is gone");
    d.exec("edit.undo", json!({}));
    assert_eq!(st(&mut d).0, Some(1), "Undo brings the mask back");
}

/// Every key that reaches Clear or Ripple Delete, pressed with Effect Controls focused, leaves the clip
/// alone when nothing removable is selected, and after an effect or mask is gone a repeated press does
/// not fall through to `edit.clear` (#1354 review).
#[test]
fn clear_keys_in_effect_controls_never_fall_through_to_the_clip() {
    use filmcraft_ui_egui::dock::PanelKind;
    let mut d = Driver::demo();
    let (clip, _) = d.first_clip();
    let clip_there = |d: &mut Driver| d.app().session.active_sequence().unwrap().find_item(ClipId(clip)).is_some();
    let effects = |d: &mut Driver| d.app().session.active_sequence().unwrap().find_item(ClipId(clip)).map(|(_, it)| it.effects.len());
    let masks =
        |d: &mut Driver| d.app().session.active_sequence().unwrap().find_item(ClipId(clip)).map(|(_, it)| it.effect("transform").map_or(0, |e| e.masks.len()));
    let focus_transform = |d: &mut Driver| {
        d.click("effectControls.effect.transform");
        assert_eq!(d.app().ui.focused, PanelKind::EffectControls, "the click focused Effect Controls");
    };
    d.exec("effects.apply", json!({"clips": [clip], "effect": "transform"}));
    d.frames(2);
    for fx in ["motion", "opacity", "time_remap"] {
        d.click(&format!("effectControls.effect.{fx}.twirl"));
    }
    let base = effects(&mut d).unwrap() - 1;
    let keys = ["Backspace", "Delete", "Shift+Delete", "Shift+Backspace"];

    // (b) effect: the first press removes it, repeated presses of every key remove nothing else
    focus_transform(&mut d);
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert_eq!(effects(&mut d), Some(base), "the effect is gone");
    for k in keys {
        d.ok("ui.key", json!({"key": k}));
        d.frames(3);
        assert!(clip_there(&mut d), "{k} after the removal must not delete the clip");
        assert_eq!(effects(&mut d), Some(base), "{k} removed nothing else");
    }

    // (b) mask: same, one mask removed, then repeated presses
    d.exec("effects.apply", json!({"clips": [clip], "effect": "transform"}));
    d.frames(2);
    focus_transform(&mut d);
    d.exec("masks.add", json!({"clip": clip, "effect": "transform", "shape": "ellipse"}));
    d.frames(2);
    assert_eq!(masks(&mut d), Some(1));
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert_eq!(masks(&mut d), Some(0), "the mask is gone");
    for k in keys {
        d.ok("ui.key", json!({"key": k}));
        d.frames(3);
        assert!(clip_there(&mut d), "{k} after the mask removal must not delete the clip");
        assert_eq!(effects(&mut d), Some(base + 1), "{k} kept the effect");
    }

    // (a) Effect Controls focused with no selection at all
    focus_transform(&mut d);
    d.app().session.state.selected_effect = None;
    d.app().session.state.selected_mask = None;
    for k in keys {
        d.ok("ui.key", json!({"key": k}));
        d.frames(3);
        assert!(clip_there(&mut d), "{k} with nothing selected must not delete the clip");
        assert_eq!(effects(&mut d), Some(base + 1), "{k} removed no effect");
    }
}

/// An effect (or mask) selected on clip A, then clip B selected in the Timeline: Effect Controls
/// shows B, and Backspace must remove nothing — it must not reach clip A, and not delete a clip
/// (#1400 review).
#[test]
fn backspace_in_effect_controls_does_not_touch_a_clip_it_does_not_show() {
    let mut d = Driver::demo();
    let seq = d.exec("sequence.inspect", json!({}));
    let clips: Vec<u64> = seq["video"][0]["items"].as_array().unwrap().iter().map(|i| i["clip"].as_u64().unwrap()).collect();
    let (a, b) = (clips[0], clips[1]);
    d.exec("effects.apply", json!({"clips": [a], "effect": "transform"}));
    d.exec("timeline.select", json!({"clips": [a]}));
    d.frames(2);
    d.ok("ui.set", json!({"focused": "EffectControls"}));
    // A's Transform effect, its mask count; None once the effect is gone
    let fx = |d: &mut Driver| {
        d.app().session.active_sequence().unwrap().find_item(ClipId(a)).and_then(|(_, it)| it.effect("transform")).map_or(0, |e| e.masks.len())
    };
    let has_fx = |d: &mut Driver| d.app().session.active_sequence().unwrap().find_item(ClipId(a)).is_some_and(|(_, it)| it.effect("transform").is_some());
    let keys = ["Backspace", "Delete", "Shift+Delete"];

    // effect selected on A, clip B shown: no key removes A's effect or deletes any clip
    d.exec("effects.select", json!({"clip": a, "effect": "transform"}));
    assert!(d.app().session.state.selected_effect.is_some(), "the effect is selected");
    d.exec("timeline.select", json!({"clips": [b]}));
    d.frames(2);
    assert!(d.app().session.state.selected_effect.is_some(), "the stale effect selection is still stored");
    assert!(has_fx(&mut d), "A has the Transform effect");
    for k in keys {
        d.ok("ui.key", json!({"key": k}));
        d.frames(3);
        assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(a)).is_some(), "{k} must not delete clip A");
        assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(b)).is_some(), "{k} must not delete clip B");
        assert!(has_fx(&mut d), "{k} must not remove A's effect while B is shown");
    }

    // mask selected on A, clip B shown: same; back on A the mask is removed
    d.exec("timeline.select", json!({"clips": [a]}));
    d.frames(2);
    d.exec("masks.add", json!({"clip": a, "effect": "transform", "shape": "ellipse"}));
    d.frames(2);
    assert!(d.app().session.state.selected_mask.is_some(), "the mask is selected");
    d.exec("timeline.select", json!({"clips": [b]}));
    d.frames(2);
    assert!(d.app().session.state.selected_mask.is_some(), "the stale mask selection is still stored");
    for k in keys {
        d.ok("ui.key", json!({"key": k}));
        d.frames(3);
        assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(a)).is_some(), "{k} must not delete clip A");
        assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(b)).is_some(), "{k} must not delete clip B");
        assert_eq!(fx(&mut d), 1, "{k} must not remove A's mask while B is shown");
    }
    d.exec("timeline.select", json!({"clips": [a]}));
    d.frames(2);
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert_eq!(fx(&mut d), 0, "with A shown, Backspace removes the mask");
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert_eq!(fx(&mut d), 0, "and a repeated press removes nothing else");
    assert!(has_fx(&mut d), "A keeps its effect");
    assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(a)).is_some(), "A stays");

    // (review follow-up) the panel also shows the audio of the selected video clip: an effect
    // selected on that audio clip IS shown, so Backspace must remove it
    let audio = {
        let seq = d.exec("sequence.inspect", json!({}));
        let v = &seq["video"][0]["items"][0];
        seq["audio"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["items"].as_array().unwrap().clone())
            .find(|i| i["link"] == v["link"])
            .expect("the demo's first video clip has linked audio")["clip"]
            .as_u64()
            .unwrap()
    };
    d.exec("timeline.select", json!({"clips": [a]}));
    d.frames(2);
    d.exec("effects.apply", json!({"clips": [a], "effect": "parametric_eq"}));
    d.frames(2);
    assert_eq!(
        d.app().session.active_sequence().unwrap().find_item(ClipId(audio)).map(|(_, it)| it.effects.iter().any(|e| e.effect == "parametric_eq")),
        Some(true),
        "Parametric EQ is on the linked audio"
    );
    d.exec("effects.select", json!({"clip": audio, "effect": "parametric_eq"}));
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert_eq!(
        d.app().session.active_sequence().unwrap().find_item(ClipId(audio)).map(|(_, it)| it.effects.iter().any(|e| e.effect == "parametric_eq")),
        Some(false),
        "Backspace removes the shown audio effect"
    );
    assert!(d.app().session.active_sequence().unwrap().find_item(ClipId(a)).is_some(), "the video clip stays");
}

/// Clear (Backspace) with a transition shown in Effect Controls removes the transition, as from the
/// Timeline, leaving its clips; Ripple Delete is consumed (#1400 review).
#[test]
fn clear_in_effect_controls_removes_a_shown_transition() {
    let mut d = Driver::demo();
    let trn = {
        let q = d.exec("sequence.inspect", json!({}));
        let x = q["video"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["transitions"].as_array().unwrap().clone())
            .find(|x| x["from"].as_u64().is_some() && x["to"].as_u64().is_some())
            .expect("the demo has a transition between two clips");
        x["id"].as_u64().unwrap()
    };
    d.click(&format!("timeline.transition.{trn}"));
    d.frames(2);
    d.ok("ui.set", json!({"focused": "EffectControls"}));
    assert_eq!(d.app().ui.focused, filmcraft_ui_egui::dock::PanelKind::EffectControls);
    d.ok("ui.key", json!({"key": "Shift+Delete"}));
    d.frames(3);
    assert!(
        d.app().session.active_sequence().unwrap().all_tracks().flat_map(|t| t.transitions.iter()).any(|x| x.id == filmcraft_project::TransitionId(trn)),
        "Ripple Delete is consumed, the transition stays"
    );
    d.ok("ui.key", json!({"key": "Backspace"}));
    d.frames(3);
    assert!(
        !d.app().session.active_sequence().unwrap().all_tracks().flat_map(|t| t.transitions.iter()).any(|x| x.id == filmcraft_project::TransitionId(trn)),
        "Clear removes the transition"
    );
    let clips = d.app().session.active_sequence().unwrap().all_tracks().flat_map(|t| t.items.iter()).count();
    assert!(clips > 1, "the clips stay");
}

/// Corner Pin gets a handle on each corner while it is the selected effect, on the corners of the
/// picture; dragging one moves only that corner, and dragging inside the outline moves all four,
/// each drag in one undo step (#776).
#[test]
fn corner_pin_handles_move_its_corners() {
    let mut d = Driver::demo();
    let (clip, _) = d.first_clip();
    // half size, so every corner is on the monitor
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
    d.exec("effects.apply", json!({"clips": [clip], "effect": "corner_pin"}));
    d.frames(2);
    d.click("effectControls.effect.motion");
    let box_corners: Vec<(f64, f64)> = CORNERS.iter().map(|n| d.center(&format!("program.transform.handle.{n}"))).collect();
    assert!(d.find("program.cornerPin").is_none(), "no corner handles while Motion is selected");
    d.exec("effects.select", json!({"clip": clip, "effect": "corner_pin"}));
    d.frames(2);
    assert!(d.find("program.transform").is_none(), "Corner Pin has no transform box");
    for (n, c) in CORNERS.iter().zip(&box_corners) {
        let at = d.center(&format!("program.cornerPin.handle.{n}"));
        assert!(near(at, *c), "corner {n} starts on the picture's corner: {at:?} vs {c:?}");
    }
    d.shot("corner-pin-selected");

    let others: Vec<(f64, f64)> = ["upper_right", "lower_right", "lower_left"].iter().map(|p| d.point(clip, "corner_pin", p)).collect();
    let undo = d.undo_len();
    let at = d.center("program.cornerPin.handle.0");
    d.drag("program.cornerPin.handle.0", 40.0, 20.0);
    assert!(near(d.center("program.cornerPin.handle.0"), (at.0 + 40.0, at.1 + 20.0)), "the handle follows the pointer");
    let ul = d.point(clip, "corner_pin", "upper_left");
    assert!(ul.0 > 1.0 && ul.1 > 1.0, "the upper-left corner moves in: {ul:?}");
    let now: Vec<(f64, f64)> = ["upper_right", "lower_right", "lower_left"].iter().map(|p| d.point(clip, "corner_pin", p)).collect();
    // (auto points are NaN, which never equal themselves: compare their bits)
    let bits = |v: &[(f64, f64)]| v.iter().map(|(x, y)| (x.to_bits(), y.to_bits())).collect::<Vec<_>>();
    assert_eq!(bits(&now), bits(&others), "the other corners stay put");
    assert_eq!(d.undo_len(), undo + 1, "one undo step per drag");
    d.shot("corner-pin-dragged");
    d.exec("edit.undo", json!({}));
    d.frames(2);
    assert!(near(d.center("program.cornerPin.handle.0"), at), "undo puts the corner back");

    // a drag inside the outline (away from the handles) moves every corner by the same amount
    let before: Vec<(f64, f64)> = CORNERS.iter().map(|n| d.center(&format!("program.cornerPin.handle.{n}"))).collect();
    let undo = d.undo_len();
    let b = d.rect("program.cornerPin.box");
    d.drag_from((b[0] + b[2] * 0.4, b[1] + b[3] * 0.4), 30.0, -15.0);
    for (n, c) in CORNERS.iter().zip(&before) {
        let now = d.center(&format!("program.cornerPin.handle.{n}"));
        assert!(near(now, (c.0 + 30.0, c.1 - 15.0)), "corner {n} moves with the drag: {c:?} → {now:?}");
    }
    assert_eq!(d.undo_len(), undo + 1, "the four corners move in one undo step");
    d.shot("corner-pin-moved");
    // a drag beside the outline (outside the picture) moves nothing
    let pins: Vec<(f64, f64)> = ["upper_left", "upper_right", "lower_right", "lower_left"].iter().map(|p| d.point(clip, "corner_pin", p)).collect();
    let b = d.rect("program.cornerPin.box");
    d.drag_from((b[0] - 40.0, b[1] + b[3] / 2.0), 20.0, 0.0);
    let after: Vec<(f64, f64)> = ["upper_left", "upper_right", "lower_right", "lower_left"].iter().map(|p| d.point(clip, "corner_pin", p)).collect();
    assert_eq!(after, pins);
}

/// A held keyframe before the playhead's frame keeps the picture still while the one just after the frame is dragged. That
/// one still goes exactly as far as the pointer, and one undo takes the drag back.
#[test]
fn a_drag_past_a_held_keyframe_goes_as_far_as_the_pointer() {
    for (effect, param, part, by) in
        [("motion", "position", "program.transform.box", (50.0, 15.0)), ("corner_pin", "upper_left", "program.cornerPin.handle.0", (40.0, 25.0))]
    {
        // the first keyframe is held, or runs to the second: the way of a drag from a keyframe on the frame is the measure
        let way = |held: bool| {
            let mut d = Driver::demo();
            let (clip, mid) = d.first_clip();
            let frame = d.harness.state().session.sequence_rate().snap(Tick(mid)).0;
            let near = frame + if held { filmcraft_time::TICKS_PER_SECOND / 250 } else { 0 };
            d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
            if effect == "corner_pin" {
                d.exec("effects.apply", json!({"clips": [clip], "effect": effect}));
            }
            let own = if effect == "motion" { [700.0, 400.0] } else { [10.0, 10.0] };
            let first = if held { [own[0] + 40.0, own[1] + 30.0] } else { own };
            for (time, value) in [(frame - filmcraft_time::TICKS_PER_SECOND / 10, first), (near, own)] {
                let key = json!({"clip": clip, "effect": effect, "param": param, "time": time, "value": value, "keyframe": true, "interp": "hold"});
                d.exec("effects.setParam", key);
            }
            d.exec("playhead.set", json!({"time": frame}));
            d.exec("effects.select", json!({"clip": clip, "effect": effect}));
            d.frames(3);
            let read = |d: &Driver| {
                let it = d.harness.state().session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1;
                it.effect(effect).unwrap().param(param).unwrap().clone()
            };
            let (before, undo) = (read(&d), d.undo_len());
            let from = if part.ends_with("box") {
                let b = d.rect(part);
                (b[0] + b[2] * 0.3, b[1] + b[3] * 0.3)
            } else {
                d.center(part)
            };
            d.drag_from(from, by.0, by.1);
            let after = read(&d);
            assert_eq!(after.key_times(), before.key_times(), "{param}, held {held}");
            assert_eq!(after.keyframes[0], before.keyframes[0], "{param}, held {held}");
            assert_eq!(d.undo_len(), undo + 1, "{param}, held {held}");
            let moved = after.keyframes[1].value.as_vec2().unwrap() - before.keyframes[1].value.as_vec2().unwrap();
            d.exec("edit.undo", json!({}));
            assert_eq!(read(&d), before, "{param}, held {held}");
            moved
        };
        let (on, past) = (way(false), way(true));
        assert!(on.length() > 20.0 && (on - past).length() < 0.05 * on.length(), "{param}: {past:?}, not {on:?}");
    }
}

/// A keyframe a few milliseconds beside the playhead's frame has another value than the one shown there. A drag on the
/// monitor moves that keyframe by its way: the box stays at the pointer to the end, no keyframe is added, and the drag
/// is one undo step.
#[test]
fn a_drag_goes_into_the_keyframe_beside_the_frame() {
    let near = |frame: i64, ms: i64| frame + filmcraft_time::TICKS_PER_SECOND / 1000 * ms;
    let values = [json!([700.0, 400.0]), json!([1200.0, 640.0])];
    for (effect, param, part, by) in [
        ("motion", "position", "program.transform.box", (50.0, 15.0)),
        ("motion", "scale", "program.transform.handle.2", (30.0, 30.0)),
        ("corner_pin", "upper_left", "program.cornerPin.handle.0", (40.0, 25.0)),
    ] {
        for ms in [-4, 4] {
            let what = format!("{effect} {param}, {ms} ms");
            let mut d = Driver::demo();
            let (clip, mid) = d.first_clip();
            let frame = d.harness.state().session.sequence_rate().snap(Tick(mid)).0;
            d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
            if effect == "corner_pin" {
                d.exec("effects.apply", json!({"clips": [clip], "effect": effect}));
            }
            let values = match param {
                "scale" => [json!(50.0), json!(20.0)],
                "position" => values.clone(),
                _ => [json!([10.0, 10.0]), json!([300.0, 200.0])],
            };
            // the other one is on the other side of the frame and close, so the two values differ a lot over a few milliseconds
            for (time, value) in [near(frame, ms), near(frame, -100 * ms.signum())].into_iter().zip(values) {
                let key = json!({"clip": clip, "effect": effect, "param": param, "time": time, "value": value, "keyframe": true});
                d.exec("effects.setParam", key);
            }
            d.exec("playhead.set", json!({"time": frame}));
            d.exec("effects.select", json!({"clip": clip, "effect": effect}));
            d.frames(3);
            let (shown, own) = {
                let (shown, keys) = d.param(clip, effect, param);
                let app = d.harness.state();
                let it = app.session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1;
                let beside = keys.iter().min_by_key(|k| (**k - it.source_time_at(Tick(frame))).0.abs()).unwrap();
                (shown, it.effect(effect).unwrap().param(param).unwrap().value_at(*beside))
            };
            assert_ne!(shown, own, "the premise, {what}");
            let (keys, undo) = (d.param(clip, effect, param).1, d.undo_len());
            let from = if part.ends_with("box") {
                let b = d.rect(part);
                (b[0] + b[2] * 0.3, b[1] + b[3] * 0.3)
            } else {
                d.center(part)
            };
            let was = if part.ends_with("box") { d.center("program.transform.handle.0") } else { from };
            d.drag_from(from, by.0, by.1);
            let now = d.center(if part.ends_with("box") { "program.transform.handle.0" } else { part });
            // a corner scales the box alike in both axes, so only a part of the way is its own
            if param == "scale" {
                assert!(d.num(clip, effect, param) > 55.0, "{what}: {}", d.num(clip, effect, param));
            } else {
                assert!((now.0 - was.0 - by.0).abs() < 2.0 && (now.1 - was.1 - by.1).abs() < 2.0, "{what}: {was:?} to {now:?}");
            }
            assert_eq!(d.param(clip, effect, param).1, keys, "{what}: no key more, and none moves");
            assert_eq!(d.undo_len(), undo + 1, "{what}: one undo step");
        }
    }
}
