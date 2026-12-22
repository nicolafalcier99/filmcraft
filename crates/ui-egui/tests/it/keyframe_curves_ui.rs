//! Keyframe curves in Effect Controls: limbs and keyframes that move the curve and the picture while they are dragged,
//! Option and Shift on a limb, the rows of Position's X and Y, and the graph's height.
//!
//! With `FILMCRAFT_UI_SHOTS=<dir>` the tests also write pictures there.

use crate::support::{Drive, Launch, builder, demo_session, driver, reveal_in_effect_controls, save_settled_shot, with_shots};
use filmcraft_project::{ClipId, HandleSide, Interpolation, Limb, Param, TrackItem};
use filmcraft_time::Tick;
use serde_json::{Value, json};

driver!(Driver);

const NONE: egui::Modifiers = egui::Modifiers::NONE;

impl Driver {
    /// The demo project with its first video clip selected and Effect Controls showing.
    fn demo() -> (Self, u64) {
        let mut d = Driver::open(demo_session(), with_shots(builder().with_step_dt(1.0 / 60.0)));
        let clip = d.exec("sequence.inspect", json!({}))["video"][0]["items"][0]["clip"].as_u64().unwrap();
        d.exec("timeline.select", json!({"clips": [clip]}));
        d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
        d.frames(3);
        (d, clip)
    }

    /// [`Self::demo`] with Rotation going 0, 40, 100 at three times, the middle keyframe Bezier and selected, and its
    /// graphs open.
    fn rotation() -> (Self, u64) {
        let (mut d, clip) = Self::demo();
        d.animate(clip, "rotation", [json!(0.0), json!(40.0), json!(100.0)]);
        d.click("effectControls.motion.rotation.graphs");
        d.pick(clip, "rotation", "effectControls.rotation.graph");
        (d, clip)
    }

    fn animate(&mut self, clip: u64, param: &str, values: [Value; 3]) {
        for (at, value) in [0.6, 1.8, 3.0].into_iter().zip(values) {
            let time = Tick::from_seconds_f64(at).0;
            self.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": param, "time": time, "value": value, "keyframe": true}));
        }
        let time = self.param(clip, param).key_times()[1].0;
        self.exec("effects.setInterpolation", json!({"clip": clip, "effect": "motion", "param": param, "mediaTime": time, "interpolation": "bezier"}));
    }

    /// Selects the middle keyframe of `param` and scrolls to its `graph`.
    fn pick(&mut self, clip: u64, param: &str, graph: &str) {
        let effect = self.item(clip).effects.iter().position(|e| e.effect == "motion").unwrap();
        let time = self.param(clip, param.split('.').next().unwrap()).key_times()[1];
        self.harness.state_mut().ui.keyframe_selection = vec![filmcraft_ui_egui::state::KeyframeRef { clip, effect, param: param.into(), mask: None, time }];
        self.reveal(graph);
    }

    fn item(&self, clip: u64) -> TrackItem {
        self.harness.state().session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.clone()
    }

    fn param(&self, clip: u64, param: &str) -> Param {
        self.item(clip).effect("motion").unwrap().param(param).unwrap().clone()
    }

    fn limbs(&self, clip: u64, param: &str) -> (Limb, Limb) {
        let param = self.param(clip, param);
        (param.limb(1, HandleSide::In).unwrap(), param.limb(1, HandleSide::Out).unwrap())
    }

    fn rect(&mut self, id: &str) -> egui::Rect {
        self.frames(2);
        let [x, y, w, h] = self.element_rect(id).unwrap_or_else(|| panic!("no element {id}")).map(|v| v as f32);
        egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    }

    fn reveal(&mut self, id: &str) {
        reveal_in_effect_controls(self, id, |d, id| {
            d.frames(2);
            d.element_rect(id).unwrap_or_else(|| panic!("no element {id}"))
        });
    }

    fn click(&mut self, id: &str) {
        self.reveal(id);
        self.ok("ui.click", json!({"id": id}));
        self.frames(3);
    }

    fn push(&mut self, event: egui::Event) {
        self.harness.input_mut().events.push(event);
    }

    fn button(&mut self, pos: egui::Pos2, pressed: bool, modifiers: egui::Modifiers) {
        self.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers });
        self.frames(1);
    }

    fn press_drag(&mut self, from: egui::Pos2, by: egui::Vec2, modifiers: egui::Modifiers) {
        self.push(egui::Event::ModifiersChanged(modifiers));
        self.push(egui::Event::PointerMoved(from));
        self.frames(1);
        self.button(from, true, modifiers);
        for i in 1..=6 {
            self.push(egui::Event::PointerMoved(from + by * (i as f32 / 6.0)));
            self.frames(1);
        }
    }

    fn drag(&mut self, from: egui::Pos2, by: egui::Vec2, modifiers: egui::Modifiers) {
        self.press_drag(from, by, modifiers);
        self.button(from + by, false, modifiers);
        self.push(egui::Event::ModifiersChanged(NONE));
        self.frames(2);
    }

    /// The part `tail` of the middle keyframe in `graph`: `keyframe` or one of its handles.
    fn part(&mut self, clip: u64, param: &str, graph: &str, part: &str) -> String {
        let time = self.param(clip, param).key_times()[1].0;
        let prefix = format!("{graph}.{part}.{time}");
        let found = self.ok("ui.elements", json!({"prefix": prefix}));
        let ids: Vec<String> = found.as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_owned()).collect();
        ids.first().unwrap_or_else(|| panic!("no element {prefix}")).clone()
    }

    fn handle(&mut self, clip: u64, param: &str, graph: &str, side: &str) -> egui::Pos2 {
        let time = self.param(clip, param).key_times()[1].0;
        let prefix = format!("{graph}.handle.{time}");
        let found = self.ok("ui.elements", json!({"prefix": prefix}));
        let id = found.as_array().unwrap().iter().filter_map(|e| e["id"].as_str()).find(|id| id.ends_with(side)).map(str::to_owned);
        self.rect(&id.unwrap_or_else(|| panic!("no {side} handle in {found}"))).center()
    }

    fn undo_len(&self) -> usize {
        self.harness.state().session.history.undo.len()
    }

    fn project(&self) -> Value {
        serde_json::to_value(&*self.harness.state().session.project).unwrap()
    }

    fn shot(&mut self, name: &str) {
        save_settled_shot(self, &format!("{name}.png"));
    }
}

fn alike(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * (1.0 + a.abs().max(b.abs()))
}

const ROTATION: &str = "effectControls.rotation.graph";
const POSITION: &str = "effectControls.position.graph";

/// While a limb is dragged the project already holds the new curve, so the graph and the Program monitor show it. The
/// other limb mirrors it, the graph keeps its scale, and the whole drag is one undo step.
#[test]
fn a_dragged_limb_changes_the_curve_as_it_moves_in_one_undo_step() {
    let (mut d, clip) = Driver::rotation();
    d.shot("joined-curve");
    let (before, undo) = (d.project(), d.undo_len());
    let grab = d.handle(clip, "rotation", ROTATION, ".out");
    let last = format!("{ROTATION}.keyframe.{}", d.param(clip, "rotation").key_times()[2].0);
    let still = d.rect(&last);
    d.press_drag(grab, egui::vec2(12.0, 30.0), NONE);
    let held = d.limbs(clip, "rotation");
    assert_ne!(d.project(), before, "the curve follows before the button is released");
    assert_eq!(d.rect(&last), still, "the graph does not rescale");
    let at = d.handle(clip, "rotation", ROTATION, ".out");
    assert!(at.distance(grab + egui::vec2(12.0, 30.0)) < 2.0, "the limb's end is at the pointer: {at:?}");
    assert_eq!(d.undo_len(), undo + 1);
    d.button(grab + egui::vec2(12.0, 30.0), false, NONE);
    d.frames(2);
    let (into, out) = d.limbs(clip, "rotation");
    assert_eq!((into, out), held, "the release changes nothing more");
    assert!(alike(into.slope, out.slope) && (into.length - out.length).abs() <= Tick(2), "a straight line, as long on both sides: {into:?} {out:?}");
    assert_eq!(d.undo_len(), undo + 1);
    d.exec("edit.undo", json!({}));
    assert_eq!(d.project(), before);
}

#[test]
fn escape_puts_a_dragged_limb_and_a_dragged_keyframe_back() {
    for part in ["handle", "keyframe"] {
        let (mut d, clip) = Driver::rotation();
        let (before, undo) = (d.project(), d.undo_len());
        let id = d.part(clip, "rotation", ROTATION, part);
        let grab = d.rect(&id).center();
        d.press_drag(grab, egui::vec2(0.0, 25.0), NONE);
        assert_ne!(d.project(), before, "{part}: it follows");
        for pressed in [true, false] {
            d.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: NONE });
            d.frames(1);
        }
        assert_eq!((d.project() == before, d.undo_len()), (true, undo), "{part}: Escape restores it");
        d.button(grab + egui::vec2(0.0, 25.0), false, NONE);
        d.frames(2);
        assert_eq!((d.project() == before, d.undo_len()), (true, undo), "{part}: and the release leaves it so");
    }
}

/// A keyframe dragged in the graph moves the curve with it and stands under the pointer.
#[test]
fn a_dragged_keyframe_changes_the_curve_as_it_moves() {
    let (mut d, clip) = Driver::rotation();
    let (before, undo) = (d.param(clip, "rotation"), d.undo_len());
    let id = d.part(clip, "rotation", ROTATION, "keyframe");
    let grab = d.rect(&id).center();
    d.press_drag(grab, egui::vec2(0.0, -20.0), NONE);
    let held = d.param(clip, "rotation");
    assert!(held.keyframes[1].value.as_f64() > before.keyframes[1].value.as_f64());
    assert_eq!((&held.keyframes[0], &held.keyframes[2]), (&before.keyframes[0], &before.keyframes[2]));
    assert!((d.rect(&id).center() - grab - egui::vec2(0.0, -20.0)).length() < 2.0, "under the pointer, not twice as far");
    d.button(grab + egui::vec2(0.0, -20.0), false, NONE);
    d.frames(2);
    assert_eq!((d.param(clip, "rotation"), d.undo_len()), (held, undo + 1));
}

/// Option moves one limb and leaves the keyframe split, so a later plain drag moves one limb too; Shift puts both back
/// in one line.
#[test]
fn option_splits_the_limbs_and_shift_joins_them() {
    let (mut d, clip) = Driver::rotation();
    let start = d.limbs(clip, "rotation");
    let alt = egui::Modifiers { alt: true, ..NONE };
    let shift = egui::Modifiers { shift: true, ..NONE };
    let out = d.handle(clip, "rotation", ROTATION, ".out");
    d.drag(out, egui::vec2(5.0, 30.0), alt);
    let split = d.limbs(clip, "rotation");
    assert_eq!(split.0, start.0, "the other limb stays");
    assert!(split.1.slope < start.1.slope);
    d.shot("split-curve");
    let into = d.handle(clip, "rotation", ROTATION, ".in");
    d.drag(into, egui::vec2(-5.0, -20.0), NONE);
    let still_split = d.limbs(clip, "rotation");
    assert_eq!(still_split.1, split.1, "it stays split");
    assert_ne!(still_split.0, split.0);
    let out = d.handle(clip, "rotation", ROTATION, ".out");
    d.drag(out, egui::vec2(4.0, -8.0), shift);
    let (into, out) = d.limbs(clip, "rotation");
    assert!(alike(into.slope, out.slope) && (into.length - out.length).abs() <= Tick(2), "one line again: {into:?} {out:?}");
}

/// On a reversed and retimed clip the limb under the pointer is the one that moves, to where the pointer is.
#[test]
fn a_limb_follows_the_pointer_on_a_reversed_and_a_fast_clip() {
    for (speed, reverse) in [(100.0, true), (200.0, false), (50.0, true)] {
        let (mut d, clip) = Driver::demo();
        d.exec("clip.speedDuration", json!({"speed": speed, "reverse": reverse, "ripple": false}));
        d.animate(clip, "rotation", [json!(0.0), json!(40.0), json!(100.0)]);
        d.click("effectControls.motion.rotation.graphs");
        d.pick(clip, "rotation", ROTATION);
        let key = {
            let id = d.part(clip, "rotation", ROTATION, "keyframe");
            d.rect(&id).center()
        };
        let grab = d.handle(clip, "rotation", ROTATION, ".out");
        assert!(grab.x > key.x, "the outgoing handle stands after its keyframe in the lane");
        d.drag(grab, egui::vec2(6.0, 15.0), NONE);
        let at = d.handle(clip, "rotation", ROTATION, ".out");
        assert!(at.distance(grab + egui::vec2(6.0, 15.0)) < 2.0, "{speed} {reverse}: {at:?} from {grab:?}");
        let mirrored = d.handle(clip, "rotation", ROTATION, ".in");
        assert!((mirrored - key + (at - key)).length() < 2.0, "{speed} {reverse}: the other limb mirrors it: {mirrored:?} {key:?} {at:?}");
    }
}

/// Position's arrow opens a row for X and one for Y and changes nothing in the project. The first edit in the X row
/// gives the two their own keyframes in the same undo step, and the row's menu links them again.
#[test]
fn the_arrow_of_position_opens_rows_for_x_and_y() {
    let (mut d, clip) = Driver::demo();
    d.animate(clip, "position", [json!([300.0, 300.0]), json!([700.0, 500.0]), json!([900.0, 900.0])]);
    let (before, undo, revision) = (d.project(), d.undo_len(), d.harness.state().session.revision);
    d.click("effectControls.motion.position.graphs");
    d.reveal("effectControls.motion.position.row.y");
    let time = d.param(clip, "position").key_times()[1].0;
    for axis in ["x", "y"] {
        d.rect(&format!("effectControls.motion.position.row.{axis}.keyframe.{time}"));
    }
    assert!(!d.param(clip, "position").is_separated());
    assert_eq!((d.project() == before, d.undo_len(), d.harness.state().session.revision), (true, undo, revision), "opening changes nothing");
    d.click("effectControls.motion.position.row.x.graphs");
    let graph = "effectControls.position.x.graph";
    d.pick(clip, "position.x", graph);
    d.shot("position-x-and-y");
    let y = d.param(clip, "position").axis(filmcraft_project::Axis::Y).unwrap();
    let out = d.handle(clip, "position", graph, ".out");
    d.drag(out, egui::vec2(4.0, 20.0), NONE);
    let apart = d.param(clip, "position");
    assert!(apart.is_separated());
    assert_eq!(apart.axis(filmcraft_project::Axis::Y).unwrap(), y, "Y keeps its curve");
    assert_eq!(d.undo_len(), undo + 1, "separated and changed in one step");
    d.reveal("effectControls.motion.position.name");
    let name = d.rect("effectControls.motion.position.name").center();
    for pressed in [true, false] {
        d.push(egui::Event::PointerMoved(name));
        d.push(egui::Event::PointerButton { pos: name, button: egui::PointerButton::Secondary, pressed, modifiers: NONE });
        d.frames(1);
    }
    d.frames(3);
    d.click("effectControls.rowMenu.linkCoordinates");
    assert!(!d.param(clip, "position").is_separated(), "{}", d.harness.state().ui.status);
    assert_eq!(d.undo_len(), undo + 2);
}

/// While X and Y are linked, the limbs of Position stand in the graph of its speed along the path.
#[test]
fn the_speed_of_a_linked_position_is_shaped_with_limbs() {
    let (mut d, clip) = Driver::demo();
    d.animate(clip, "position", [json!([300.0, 300.0]), json!([600.0, 500.0]), json!([900.0, 700.0])]);
    d.click("effectControls.motion.position.graphs");
    d.pick(clip, "position", POSITION);
    let (before, undo) = (d.limbs(clip, "position"), d.undo_len());
    let out = d.handle(clip, "position", POSITION, ".out");
    d.drag(out, egui::vec2(6.0, 15.0), NONE);
    let (into, out) = d.limbs(clip, "position");
    assert!(out.slope < before.1.slope && out.length > before.1.length, "{out:?} {before:?}");
    assert!(alike(into.slope, out.slope), "one speed through the keyframe");
    assert!(!d.param(clip, "position").is_separated());
    assert_eq!(d.undo_len(), undo + 1);
}

/// The grip under a graph makes it taller, every graph of its kind keeps the height, and it is saved with the panels.
#[test]
fn a_graph_can_be_made_taller_and_stays_so() {
    let (mut d, clip) = Driver::rotation();
    let height = d.rect(ROTATION).height();
    let grip = d.rect("effectControls.rotation.graph.height").center();
    d.drag(grip, egui::vec2(0.0, 60.0), NONE);
    d.reveal(ROTATION);
    let taller = d.rect(ROTATION).height();
    assert!((taller - height - 60.0).abs() < 2.0, "{height} to {taller}");
    let saved = serde_json::to_value(&d.harness.state().ui).unwrap();
    let ui: filmcraft_ui_egui::state::UiState = serde_json::from_value(saved).unwrap();
    assert_eq!(ui.graph_heights, d.harness.state().ui.graph_heights);
    d.animate(clip, "scale", [json!(50.0), json!(80.0), json!(100.0)]);
    d.click("effectControls.motion.rotation.graphs");
    d.click("effectControls.motion.scale.graphs");
    d.reveal("effectControls.scale.graph.height");
    let other = d.rect("effectControls.scale.graph").height();
    assert!((other - taller).abs() < 1.0, "{other}, not {taller}");
}

/// A new keyframe is Linear and has no limbs; made Bezier it is smooth.
#[test]
fn a_linear_keyframe_gets_joined_limbs_when_it_becomes_bezier() {
    let (d, clip) = Driver::rotation();
    let param = d.param(clip, "rotation");
    assert_eq!(param.keyframes[0].interp, Interpolation::Linear);
    let (into, out) = d.limbs(clip, "rotation");
    assert!(into.slope > 0.0 && alike(into.slope, out.slope));
}

/// A clip whose keyframes all have one value stands still: a drag in the graph that makes it move turns its motion
/// blur on in the same step, and Escape takes that back too.
#[test]
fn a_drag_that_begins_a_move_turns_the_motion_blur_on_in_its_step() {
    let param = "rotation";
    for part in ["handle", "keyframe"] {
        let (mut d, clip) = Driver::demo();
        d.animate(clip, param, [json!(40.0), json!(40.0), json!(40.0)]);
        d.click("effectControls.motion.rotation.graphs");
        d.pick(clip, param, ROTATION);
        let blurs = |d: &Driver| d.item(clip).effect("motion").unwrap().motion_blurs();
        let (before, undo) = (d.project(), d.undo_len());
        let grab = |d: &mut Driver| {
            let id = d.part(clip, param, ROTATION, part);
            d.rect(&id).center()
        };
        let from = grab(&mut d);
        d.press_drag(from, egui::vec2(0.0, -20.0), NONE);
        assert!(blurs(&d), "{part}: on while it is dragged");
        for pressed in [true, false] {
            d.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: NONE });
            d.frames(1);
        }
        d.button(from + egui::vec2(0.0, -20.0), false, NONE);
        assert_eq!((d.project() == before, d.undo_len()), (true, undo), "{part}: Escape restores it, blur and all");
        let from = grab(&mut d);
        d.drag(from, egui::vec2(0.0, -20.0), NONE);
        assert!(blurs(&d), "{part}: on afterwards");
        assert_eq!(d.undo_len(), undo + 1, "{part}: one step");
        d.exec("edit.undo", json!({}));
        assert!(d.project() == before, "{part}: one undo takes both back");
    }
}
