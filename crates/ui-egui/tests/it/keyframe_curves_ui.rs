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
        Self::demo_with(builder())
    }

    /// [`Self::demo`] in a window of `size`.
    fn demo_in(size: egui::Vec2) -> (Self, u64) {
        Self::demo_with(builder().with_size(size))
    }

    fn demo_with(builder: egui_kittest::HarnessBuilder<filmcraft_ui_egui::FilmcraftApp>) -> (Self, u64) {
        let mut d = Driver::open(demo_session(), with_shots(builder.with_step_dt(1.0 / 60.0)));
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
        let keys: Vec<_> = [0.6, 1.8, 3.0].into_iter().zip(values).collect();
        self.animate_at(clip, param, &keys);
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

    /// Double-clicks in `graph`, `up` of its height above its lower edge, at `x`.
    fn double_click(&mut self, graph: &str, x: f32, up: f32) {
        let plot = self.rect(graph);
        // long enough that no click before it counts
        self.frames(60);
        self.ok("ui.click", json!({"x": x, "y": plot.bottom() - plot.height() * up, "count": 2}));
        self.frames(3);
    }

    /// Animates `param` with linear keyframes at `keys` (seconds of the timeline, value), the second one Bezier.
    fn animate_at(&mut self, clip: u64, param: &str, keys: &[(f64, Value)]) {
        for (at, value) in keys {
            let time = Tick::from_seconds_f64(*at).0;
            self.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": param, "time": time, "value": value, "keyframe": true}));
        }
        let time = self.param(clip, param).key_times()[1].0;
        self.exec("effects.setInterpolation", json!({"clip": clip, "effect": "motion", "param": param, "mediaTime": time, "interpolation": "bezier"}));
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
    let speeds = |d: &Driver| {
        let ranges = &d.harness.state().ui.graph_ranges;
        let (_, range) = ranges.iter().find(|(key, _)| key.ends_with(":true")).expect("the velocity graph's range");
        (range.low, range.high)
    };
    let scale = speeds(&d);
    // so steep that the limb ends past the highest value the graph shows, and the curve is faster than any before
    let by = egui::vec2(12.0, -120.0);
    assert!(!d.rect(ROTATION).contains(grab + by), "the premise: past the graph's edge");
    d.press_drag(grab, by, NONE);
    let held = d.limbs(clip, "rotation");
    assert_ne!(d.project(), before, "the curve follows before the button is released");
    assert_eq!(d.rect(&last), still, "the graph does not rescale");
    assert_eq!(speeds(&d), scale, "nor does the one of its velocity");
    assert_eq!(d.undo_len(), undo + 1);
    d.button(grab + by, false, NONE);
    d.frames(2);
    assert!(speeds(&d).1 > scale.1, "the premise: it is faster than the graph showed");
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

/// Option and Shift count while they are held: let go during the drag, both limbs move as they did before. Shift stops
/// the limbs at level, and so does Shift pressed after Option, for the one limb; Option pressed after Shift moves both
/// past level freely.
#[test]
fn option_and_shift_change_a_limb_drag_only_while_they_are_held() {
    let alt = egui::Modifiers { alt: true, ..NONE };
    let shift = egui::Modifiers { shift: true, ..NONE };
    let both = egui::Modifiers { alt: true, shift: true, ..NONE };
    let (mut d, clip) = Driver::rotation();
    let start = d.limbs(clip, "rotation");
    let undo = d.undo_len();
    let key = {
        let id = d.part(clip, "rotation", ROTATION, "keyframe");
        d.rect(&id).center()
    };
    let grab = d.handle(clip, "rotation", ROTATION, ".out");
    // two points under the keyframe's height, and well over it
    let near = egui::pos2(grab.x + 4.0, key.y + 2.0);
    let far = egui::pos2(grab.x + 4.0, key.y - 45.0);
    d.push(egui::Event::PointerMoved(grab));
    d.frames(1);
    d.button(grab, true, NONE);
    let mut limbs = |held: egui::Modifiers, at: egui::Pos2| {
        d.push(egui::Event::ModifiersChanged(held));
        d.push(egui::Event::PointerMoved(at));
        d.frames(2);
        (d.limbs(clip, "rotation"), d.param(clip, "rotation").keyframes[1].split)
    };
    let plain = limbs(NONE, far);
    assert!(!plain.1 && alike(plain.0.0.slope, plain.0.1.slope), "the premise: both move");
    let alone = limbs(alt, far);
    assert!(alone.1 && alone.0.0 == start.0 && alone.0.1 == plain.0.1, "Option: this limb alone, {alone:?}");
    assert_eq!(limbs(NONE, far), plain, "Option let go: both again");
    let level = limbs(shift, near);
    assert!(!level.1 && level.0.0.slope == 0.0 && level.0.1.slope == 0.0, "Shift: both stop at level, {level:?}");
    let free = limbs(both, near);
    assert!(!free.1 && free.0.0.slope != 0.0 && alike(free.0.0.slope, free.0.1.slope), "Shift, then Option: both past level, {free:?}");
    assert_eq!(limbs(shift, near), level);
    assert_eq!(limbs(NONE, near), free, "Shift let go: nothing stops them");
    limbs(alt, near);
    let one = limbs(both, near);
    assert!(one.1 && one.0.0 == start.0 && one.0.1.slope == 0.0, "Option, then Shift: this limb stops at level, {one:?}");
    limbs(NONE, far);
    d.button(far, false, NONE);
    d.frames(2);
    assert_eq!((d.limbs(clip, "rotation"), d.undo_len()), (plain.0, undo + 1), "one undo step");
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

/// The end of a limb stays on its own side of the keyframe: dragged past it, the limb is as short as the pointer can
/// make it, not as long again on the other side.
#[test]
fn a_limb_dragged_past_its_keyframe_stays_at_its_shortest() {
    let (mut d, clip) = Driver::demo();
    d.animate(clip, "position", [json!([300.0, 300.0]), json!([600.0, 500.0]), json!([900.0, 700.0])]);
    d.click("effectControls.motion.position.graphs");
    d.pick(clip, "position", POSITION);
    let grab = d.handle(clip, "position", POSITION, ".out");
    let key = d.handle(clip, "position", POSITION, ".in").lerp(grab, 0.5);
    let long = d.limbs(clip, "position").1.length;
    let point = Tick((long.0 as f64 / f64::from(grab.x - key.x)) as i64);
    for past in [20.0, 80.0] {
        d.press_drag(grab, egui::vec2(key.x - grab.x - past, 0.0), NONE);
        let short = d.limbs(clip, "position").1.length;
        assert!(short > Tick::ZERO && short <= point * 2, "{past} past the keyframe: {short:?}, a point is {point:?}");
        d.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: NONE });
        d.button(grab, false, NONE);
        d.frames(2);
        assert_eq!(d.limbs(clip, "position").1.length, long, "Escape puts it back");
    }
}

/// A keyframe dragged up or down in the graph of a point's speed gives both its limbs the new speed. Each reaches as far
/// as before, also between two keyframes at unequal distances.
#[test]
fn a_keyframe_dragged_in_the_speed_graph_changes_the_speed_alone() {
    let (mut d, clip) = Driver::demo();
    d.animate_at(clip, "position", &[(0.0, json!([300.0, 300.0])), (1.0, json!([500.0, 400.0])), (4.0, json!([900.0, 700.0]))]);
    d.click("effectControls.motion.position.graphs");
    d.pick(clip, "position", POSITION);
    let reach = |d: &Driver| {
        let k = &d.param(clip, "position").keyframes[1];
        (k.in_influence, k.out_influence)
    };
    let drag_key = |d: &mut Driver, dy: f32| {
        let id = d.part(clip, "position", POSITION, "keyframe");
        let at = d.rect(&id).center();
        d.drag(at, egui::vec2(0.0, dy), NONE);
    };
    let (before, was, undo) = (d.limbs(clip, "position"), reach(&d), d.undo_len());
    assert!((before.0.length - before.1.length).abs() > Tick::from_seconds_f64(0.1), "the premise: {before:?}");
    drag_key(&mut d, 15.0);
    let (into, out) = d.limbs(clip, "position");
    assert!(into.slope < before.0.slope && alike(into.slope, out.slope), "one new speed: {into:?} {out:?}");
    assert_eq!((reach(&d), d.undo_len()), (was, undo + 1));
    // split, each side keeps its distance to the other
    let grab = d.handle(clip, "position", POSITION, ".out");
    d.drag(grab, egui::vec2(0.0, -12.0), egui::Modifiers { alt: true, ..NONE });
    let (before, was) = (d.limbs(clip, "position"), reach(&d));
    assert!(before.1.slope > before.0.slope + 1.0, "the premise: {before:?}");
    drag_key(&mut d, -8.0);
    let (into, out) = d.limbs(clip, "position");
    assert!(into.slope > before.0.slope && (into.slope - before.0.slope - (out.slope - before.1.slope)).abs() < 1e-6, "{before:?} {into:?} {out:?}");
    assert_eq!(reach(&d), was);
    // a speed has no sign
    drag_key(&mut d, 400.0);
    let (into, out) = d.limbs(clip, "position");
    assert_eq!((into.slope, out.slope), (0.0, 0.0));
    assert_eq!(reach(&d), was);
}

/// The graph's first edit of X gives X and Y their own keyframes, and with that the graph of their speed above goes. It
/// goes when the button is let go: until then the limb stays under the pointer.
#[test]
fn the_first_drag_in_the_graph_of_x_stays_under_the_pointer() {
    let (mut d, clip) = Driver::demo();
    d.animate(clip, "position", [json!([300.0, 300.0]), json!([700.0, 500.0]), json!([900.0, 900.0])]);
    d.click("effectControls.motion.position.graphs");
    d.click("effectControls.motion.position.row.x.graphs");
    let graph = "effectControls.position.x.graph";
    d.pick(clip, "position.x", graph);
    let grab = d.handle(clip, "position", graph, ".out");
    let by = egui::vec2(4.0, 20.0);
    d.press_drag(grab, by, NONE);
    let separated = |d: &Driver| d.param(clip, "position").is_separated();
    assert!(separated(&d), "the premise");
    let at = d.handle(clip, "position", graph, ".out");
    assert!(at.distance(grab + by) < 2.0, "{at:?} from {grab:?}");
    assert!(d.has(POSITION));
    let held = d.param(clip, "position");
    d.button(grab + by, false, NONE);
    d.frames(3);
    assert_eq!(d.param(clip, "position"), held, "the release changes nothing more");
    assert!(!d.has(POSITION), "the graph of the speed of both is gone");
}

/// A double-click in the graph of X adds a keyframe to X alone, whether or not Y has keyframes of its own already.
#[test]
fn a_double_click_in_the_graph_of_x_adds_a_keyframe_to_x() {
    for apart in [false, true] {
        let (mut d, clip) = Driver::demo();
        d.animate(clip, "position", [json!([300.0, 300.0]), json!([700.0, 500.0]), json!([900.0, 900.0])]);
        if apart {
            let time = d.param(clip, "position").key_times()[1].0;
            d.exec("effects.setKeyframe", json!({"clip": clip, "effect": "motion", "param": "position.x", "mediaTime": time, "value": 650.0}));
        }
        assert_eq!(d.param(clip, "position").is_separated(), apart);
        d.click("effectControls.motion.position.graphs");
        d.click("effectControls.motion.position.row.x.graphs");
        let graph = "effectControls.position.x.graph";
        d.reveal(graph);
        let axes = |d: &Driver| filmcraft_project::Axis::ALL.map(|axis| d.param(clip, "position").axis(axis).unwrap());
        let ([x, y], undo) = (axes(&d), d.undo_len());
        let [first, second] = [0, 1].map(|i| {
            let id = format!("{graph}.keyframe.{}", x.keyframes[i].time.0);
            d.rect(&id).center().x
        });
        d.double_click(graph, (first + second) / 2.0, 0.9);
        let [now, other] = axes(&d);
        assert_eq!((now.keyframes.len(), &other), (x.keyframes.len() + 1, &y), "apart {apart}: {}", d.harness.state().ui.status);
        assert!(now.keyframes[1].value.as_f64() > Some(700.0), "at the pointer: {:?}", now.keyframes[1].value);
        assert_eq!(d.undo_len(), undo + 1, "apart {apart}");
    }
}

/// A keyframe that stands a few milliseconds beside a frame is the one of that frame: a double-click there gives it the
/// value and leaves it where it is.
#[test]
fn a_double_click_at_the_frame_of_a_keyframe_changes_that_one() {
    for beside in [-0.004, 0.004] {
        let (mut d, clip) = Driver::demo();
        let middle = d.harness.state().session.sequence_rate().snap(Tick::from_seconds_f64(1.8)).seconds() + beside;
        d.animate_at(clip, "rotation", &[(0.6, json!(0.0)), (middle, json!(40.0)), (3.0, json!(100.0))]);
        d.click("effectControls.motion.rotation.graphs");
        d.reveal(ROTATION);
        let (before, undo) = (d.param(clip, "rotation"), d.undo_len());
        let id = d.part(clip, "rotation", ROTATION, "keyframe");
        let x = d.rect(&id).center().x;
        d.double_click(ROTATION, x, 0.9);
        let after = d.param(clip, "rotation");
        assert_eq!(after.key_times(), before.key_times(), "{beside}: {}", d.harness.state().ui.status);
        assert!(after.keyframes[1].value.as_f64() > Some(70.0), "{:?}", after.keyframes[1].value);
        assert_eq!(d.undo_len(), undo + 1);
    }
}

/// The value graph shows more than the parameter takes when its curve goes past the range. A double-click up there
/// stores nothing, at the frame of a keyframe or between two.
#[test]
fn a_double_click_above_the_range_changes_nothing() {
    let (mut d, clip) = Driver::demo();
    let middle = d.harness.state().session.sequence_rate().snap(Tick::from_seconds_f64(1.8)).seconds();
    d.exec("effects.select", json!({"clip": clip, "effect": "opacity"}));
    for (at, value) in [(0.6, 90.0), (middle, 30.0), (3.0, 95.0)] {
        let time = Tick::from_seconds_f64(at).0;
        d.exec("effects.setParam", json!({"clip": clip, "effect": "opacity", "param": "opacity", "time": time, "value": value, "keyframe": true}));
    }
    let opacity = |d: &Driver| d.item(clip).effect("opacity").unwrap().param("opacity").unwrap().clone();
    let keys = opacity(&d).key_times();
    // a limb that carries the curve far past 100
    let handle = json!({"side": "out", "length": Tick::from_seconds_f64(0.5).0, "slope": 900.0});
    d.exec("effects.setInterpolation", json!({"clip": clip, "effect": "opacity", "param": "opacity", "mediaTime": keys[0].0, "interpolation": "bezier"}));
    d.exec("effects.setKeyframe", json!({"clip": clip, "effect": "opacity", "param": "opacity", "mediaTime": keys[0].0, "handle": handle}));
    d.click("effectControls.opacity.opacity.graphs");
    let graph = "effectControls.opacity.graph";
    d.reveal(graph);
    let (before, undo) = (opacity(&d), d.undo_len());
    let shown = d.harness.state().ui.graph_ranges.values().map(|r| r.high).fold(0.0, f64::max);
    assert!(shown > 120.0, "the premise: the graph shows more than 100, {shown}");
    let id = format!("{graph}.keyframe.{}", keys[1].0);
    let x = d.rect(&id).center().x;
    d.double_click(graph, x, 0.97);
    assert_eq!(opacity(&d), before);
    assert_eq!(d.undo_len(), undo);
    assert!(d.harness.state().ui.status.contains("must be between"), "it says why: {}", d.harness.state().ui.status);
}

/// A double-click in the graph of a point changes the coordinate that was clicked. The other one keeps the value of the
/// keyframe itself, not the one on the frame beside it.
#[test]
fn a_double_click_in_the_graph_of_a_point_leaves_the_other_coordinate() {
    for beside in [-0.004, 0.004] {
        let (mut d, clip) = Driver::demo();
        let middle = d.harness.state().session.sequence_rate().snap(Tick::from_seconds_f64(1.8)).seconds() + beside;
        d.animate_at(clip, "anchor", &[(1.7, json!([800.0, 100.0])), (middle, json!([900.0, 200.0])), (1.9, json!([850.0, 20.0]))]);
        d.click("effectControls.motion.anchor.graphs");
        let graph = "effectControls.anchor.graph";
        d.reveal(graph);
        let before = d.param(clip, "anchor");
        let id = d.part(clip, "anchor", graph, "keyframe");
        let x = d.rect(&id).center().x;
        d.double_click(graph, x, 0.7);
        let after = d.param(clip, "anchor");
        assert_eq!(after.key_times(), before.key_times(), "{beside}: {}", d.harness.state().ui.status);
        let (was, now) = (before.keyframes[1].value.as_vec2().unwrap(), after.keyframes[1].value.as_vec2().unwrap());
        assert_ne!(now.x, was.x, "{beside}: the clicked one: {}", d.harness.state().ui.status);
        assert_eq!(now.y, was.y, "{beside}: the other one");
    }
}

/// An arrow key pressed while a keyframe is dragged in the graph leaves the drag to the pointer: it ends where the pointer
/// does in one undo step, and Escape still takes it back.
#[test]
fn an_arrow_key_does_not_end_a_drag_in_the_graph() {
    let by = egui::vec2(0.0, -20.0);
    let drag = |arrow: bool, escape: bool| {
        let (mut d, clip) = Driver::rotation();
        let (before, undo) = (d.param(clip, "rotation"), d.undo_len());
        let id = d.part(clip, "rotation", ROTATION, "keyframe");
        let grab = d.rect(&id).center();
        d.press_drag(grab, by * 0.5, NONE);
        let key = |d: &mut Driver, key| {
            for pressed in [true, false] {
                d.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: NONE });
                d.frames(1);
            }
        };
        if arrow {
            key(&mut d, egui::Key::ArrowUp);
        }
        d.push(egui::Event::PointerMoved(grab + by));
        d.frames(2);
        if escape {
            key(&mut d, egui::Key::Escape);
        }
        d.button(grab + by, false, NONE);
        d.frames(2);
        assert_eq!(d.undo_len(), undo + usize::from(!escape), "arrow {arrow}, escape {escape}");
        assert_eq!(d.param(clip, "rotation") == before, escape, "arrow {arrow}, escape {escape}");
        d.param(clip, "rotation")
    };
    assert_eq!(drag(true, false), drag(false, false));
    drag(true, true);
}

/// Between two keyframes a curve can go below what the parameter takes: the field shows what the picture has.
#[test]
fn the_field_of_a_parameter_shows_what_the_picture_has() {
    let (mut d, clip) = Driver::demo();
    d.animate(clip, "scale", [json!(5.0), json!(5.0), json!(5.0)]);
    let time = d.param(clip, "scale").key_times()[1].0;
    let handle = json!({"side": "out", "length": Tick::from_seconds_f64(0.8).0, "slope": -300.0});
    d.exec("effects.setKeyframe", json!({"clip": clip, "effect": "motion", "param": "scale", "mediaTime": time, "handle": handle}));
    d.exec("playhead.set", json!({"time": Tick::from_seconds_f64(2.3).0}));
    let it = d.item(clip);
    let at = it.effect_time_at(d.harness.state().session.playhead());
    assert!(d.param(clip, "scale").f64_at(at) < -10.0, "the premise");
    assert_eq!(it.effect("motion").unwrap().f64_at("scale", at), 0.0);
    d.reveal("effectControls.motion.scale");
    let shown = d.find_element("effectControls.motion.scale").unwrap();
    let shown: f64 = shown["value"].as_str().unwrap().trim().parse().unwrap();
    assert_eq!(shown, 0.0);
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
    // Escape during the drag puts the height back
    let grip = d.rect("effectControls.scale.graph.height").center();
    let kept = d.harness.state().ui.graph_heights;
    d.press_drag(grip, egui::vec2(0.0, 40.0), NONE);
    assert!(d.rect("effectControls.scale.graph").height() > other + 30.0, "the premise: it follows");
    d.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: NONE });
    d.frames(1);
    d.button(grip + egui::vec2(0.0, 40.0), false, NONE);
    d.frames(2);
    assert_eq!(d.harness.state().ui.graph_heights, kept);
    assert!((d.rect("effectControls.scale.graph").height() - other).abs() < 1.0);
}

/// A curve dragged far too high widens its graph; Undo gives the graph back the scale the curve had, in the value graph
/// and the one of its velocity. A graph the user scaled stays as it is.
#[test]
fn undo_gives_a_graph_its_scale_back() {
    for scaled in [false, true] {
        let (mut d, clip) = Driver::rotation();
        if scaled {
            let scale = d.rect("effectControls.rotation.graph.scale").center();
            d.drag(scale, egui::vec2(0.0, -10.0), NONE);
        }
        let spans = |d: &Driver| {
            let ranges = &d.harness.state().ui.graph_ranges;
            [":false", ":true"].map(|kind| ranges.iter().find(|(key, _)| key.ends_with(kind)).map(|(_, range)| (range.low, range.high)).expect("a range"))
        };
        let before = spans(&d);
        let grab = d.handle(clip, "rotation", ROTATION, ".out");
        d.drag(grab, egui::vec2(3.0, -400.0), NONE);
        d.frames(2);
        let wide = spans(&d);
        assert_eq!(wide[0].1 > before[0].1 * 2.0, !scaled, "{wide:?} from {before:?}");
        d.exec("edit.undo", json!({}));
        d.frames(3);
        let after = spans(&d);
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 0.05 * (b.1 - b.0);
        assert!(near(after[0], before[0]) && near(after[1], before[1]), "scaled {scaled}: {after:?}, not {before:?}");
    }
}

/// A drag on the scale beside a graph makes its curve larger or smaller, which changes nothing in the project, and a
/// double-click fits the curve.
#[test]
fn the_scale_beside_a_graph_changes_how_large_its_curve_is() {
    let (mut d, clip) = Driver::rotation();
    let (project, undo) = (d.project(), d.undo_len());
    let keys = |d: &mut Driver| {
        let id = d.part(clip, "rotation", ROTATION, "keyframe");
        let middle = d.rect(&id).center().y;
        let time = d.param(clip, "rotation").key_times()[2].0;
        (middle - d.rect(&format!("{ROTATION}.keyframe.{time}")).center().y).abs()
    };
    let fitted = keys(&mut d);
    let scale = d.rect("effectControls.rotation.graph.scale").center();
    d.drag(scale, egui::vec2(0.0, 40.0), NONE);
    let smaller = keys(&mut d);
    assert!(smaller < fitted * 0.8, "{smaller} from {fitted}");
    d.shot("graph-scaled-smaller");
    d.drag(scale, egui::vec2(0.0, -25.0), NONE);
    assert!(keys(&mut d) > smaller * 1.2);
    d.frames(60);
    d.ok("ui.click", json!({"x": scale.x, "y": scale.y, "count": 2}));
    d.frames(3);
    assert!((keys(&mut d) - fitted).abs() < 2.0, "fitted again");
    assert_eq!((d.project() == project, d.undo_len()), (true, undo));
    // the arrow keys stay the timeline's
    d.drag(scale, egui::vec2(0.0, 40.0), NONE);
    let at = d.harness.state().session.playhead();
    d.ok("ui.key", json!({"key": "ArrowLeft"}));
    d.frames(2);
    assert_ne!(d.harness.state().session.playhead(), at, "a step to the left");
    // another project's clip of the same id fits its own curve
    d.harness.state_mut().session.document_epoch += 1;
    d.frames(3);
    assert!((keys(&mut d) - fitted).abs() < 2.0, "fitted in another project");
}

/// With two graphs of a kind open, a drag of the lower one's grip makes only that graph taller, so the grip stays under
/// the pointer; let go, the graphs of the kind have one height again.
#[test]
fn the_grip_stays_at_the_pointer_with_a_graph_above_it() {
    // tall enough for every graph of both at once
    let (mut d, clip) = Driver::demo_in(egui::vec2(1600.0, 2400.0));
    for param in ["scale", "rotation"] {
        d.animate(clip, param, [json!(50.0), json!(80.0), json!(100.0)]);
        d.click(&format!("effectControls.motion.{param}.graphs"));
    }
    let grips = |d: &mut Driver| ["scale", "rotation"].map(|param| d.rect(&format!("effectControls.{param}.graph.height")).center());
    let before = grips(&mut d);
    let from = before[1];
    let went = |d: &mut Driver| [0, 1].map(|i| grips(d)[i].y - before[i].y);
    let near = |a: [f32; 2], b: [f32; 2]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2.0);
    for escape in [true, false] {
        d.press_drag(from, egui::vec2(0.0, 60.0), NONE);
        assert!(near(went(&mut d), [0.0, 60.0]), "during the drag: {:?}", went(&mut d));
        if escape {
            d.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: NONE });
            d.frames(1);
        }
        d.button(from + egui::vec2(0.0, 60.0), false, NONE);
        d.frames(2);
        let after = if escape { [0.0, 0.0] } else { [60.0, 120.0] };
        assert!(near(went(&mut d), after), "escape {escape}, after it: {:?}", went(&mut d));
    }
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

/// A media file changes on disk and is read again while a keyframe is dragged in the graph. The drag goes on, and the clip
/// keeps what was read: its new length stays with the drag's undo step and without it.
#[test]
fn a_file_read_again_during_a_drag_in_the_graph_stays_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("take.png");
    let picture = |w: u32, h: u32| image::RgbaImage::from_pixel(w, h, image::Rgba([40, 90, 160, 255])).save(&file).unwrap();
    picture(64, 36);
    let (mut d, clip) = Driver::rotation();
    let made = d.exec("file.import", json!({"paths": [file.to_string_lossy()]}));
    let size = |d: &Driver| {
        let project = &d.harness.state().session.project;
        let media = project.items.values().filter_map(|it| it.as_media()).find(|m| m.info.name == "take.png");
        media.and_then(|m| m.info.video.as_ref()).map(|v| (v.width, v.height)).unwrap_or_else(|| panic!("no picture: {made}"))
    };
    d.exec("media.refreshChanged", json!({}));
    assert_eq!(size(&d), (64, 36), "the premise");
    let (before, undo) = (d.param(clip, "rotation"), d.undo_len());
    let id = d.part(clip, "rotation", ROTATION, "keyframe");
    let grab = d.rect(&id).center();
    let by = egui::vec2(0.0, -20.0);
    d.press_drag(grab, by * 0.5, NONE);
    std::thread::sleep(std::time::Duration::from_millis(30));
    picture(128, 72);
    d.exec("media.refreshChanged", json!({}));
    assert_eq!(size(&d), (128, 72), "the premise: it is read again");
    d.push(egui::Event::PointerMoved(grab + by));
    d.frames(2);
    d.button(grab + by, false, NONE);
    d.frames(2);
    assert_ne!(d.param(clip, "rotation"), before);
    assert_eq!((size(&d), d.undo_len()), ((128, 72), undo + 1));
    d.exec("edit.undo", json!({}));
    assert_eq!((size(&d), d.param(clip, "rotation")), ((128, 72), before));
}
