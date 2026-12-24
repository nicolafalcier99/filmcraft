//! Moving effects up and down in Effect Controls (Nick, 2026-12-19: "I can't move the effects up and down in the
//! Effects Controls"): an effect's header is dragged above or below another effect, or Move Up / Move Down is picked
//! in its menu, and the clip's effects take the new order in one undo step. Motion and the other fixed effects keep
//! their places.

use crate::support::{Drive, Launch, demo_session, driver, egui_rect, reveal_in_effect_controls, save_shot};
use filmcraft_project::ClipId;
use serde_json::json;

driver!(Driver; const CLICK_SETTLE: usize = 3;);

impl Driver {
    /// The demo with Effect Controls open on V1's first clip, which has a Crop and then a Gaussian Blur. Its effects
    /// are folded, so all their headers show at once.
    fn crop_then_blur() -> (Self, u64) {
        let mut d = Driver::open(demo_session(), crate::support::builder().with_size(egui::vec2(1600.0, 1100.0)));
        d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
        let seq = d.exec("sequence.inspect", json!({}));
        let a = seq["video"][0]["items"][0]["clip"].as_u64().unwrap();
        d.exec("effects.apply", json!({"clips": [a], "effect": "crop"}));
        d.exec("effects.apply", json!({"clips": [a], "effect": "gaussian_blur"}));
        d.exec("timeline.select", json!({"clips": [a]}));
        d.frames(3);
        for fx in ["motion", "opacity", "time_remap", "crop", "gaussian_blur"] {
            let id = format!("effectControls.effect.{fx}.twirl");
            reveal_in_effect_controls(&mut d, &id, |d, id| d.expect_rect(id));
            d.click(&id);
        }
        (d, a)
    }

    fn effects(&mut self, clip: u64) -> Vec<String> {
        let q = self.app().session.active_sequence().unwrap().clone();
        q.find_item(ClipId(clip)).unwrap().1.effects.iter().map(|e| e.effect.clone()).collect()
    }

    fn at(&mut self, clip: u64, effect: &str) -> usize {
        self.effects(clip).iter().position(|e| e == effect).unwrap()
    }

    fn undo_len(&mut self) -> usize {
        self.exec("history.list", json!({}))["undo"].as_array().map_or(0, Vec::len)
    }

    /// The rect of the header of `effect` in Effect Controls, scrolled into view.
    fn header(&mut self, effect: &str) -> [f64; 4] {
        let id = format!("effectControls.effect.{effect}");
        reveal_in_effect_controls(self, &id, |d, id| d.expect_rect(id));
        self.expect_rect(&id)
    }

    /// A mouse drag of `effect`'s header, pressed near its name, to the height `place` picks from the header rect of
    /// `onto`. Both rects are read after `effect` is scrolled into view, so the height is where `onto` shows then.
    fn drag_header(&mut self, effect: &str, onto: &str, place: fn([f64; 4]) -> f64) {
        let r = self.header(effect);
        let (x, from) = (r[0] + 40.0, r[1] + r[3] / 2.0);
        let y = place(self.expect_rect(&format!("effectControls.effect.{onto}")));
        self.ok("ui.drag", json!({"from": {"x": x, "y": from}, "to": {"x": x, "y": y}, "steps": 8}));
        self.frames(3);
    }
}

/// The blur's header dragged above the crop's: the blur comes first in the clip's effects, in one undo step, and the
/// fixed effects stay where they were. One Undo gives the old order back.
#[test]
fn dragging_an_effect_above_another_moves_it_there_in_one_undo_step() {
    let (mut d, a) = Driver::crop_then_blur();
    let before = d.effects(a);
    assert!(d.at(a, "crop") < d.at(a, "gaussian_blur"), "premise: the crop comes first");
    let undo = d.undo_len();
    d.drag_header("gaussian_blur", "crop", |crop| crop[1] - 4.0);
    let after = d.effects(a);
    assert!(d.at(a, "gaussian_blur") < d.at(a, "crop"), "the blur comes first now: {after:?}");
    for (i, e) in before.iter().enumerate().filter(|(_, e)| filmcraft_project::find_effect(e).is_some_and(|d| d.intrinsic)) {
        assert_eq!(&after[i], e, "a fixed effect keeps its place");
    }
    assert_eq!(d.undo_len(), undo + 1, "one undo step");
    d.ok("ui.key", json!({"key": "Cmd+Z"}));
    d.frames(3);
    assert_eq!(d.effects(a), before, "one Undo puts the old order back");
}

/// The crop's header dragged below the blur's moves it down; a drag that ends where the effect already is, and a drag
/// of Motion, a fixed effect, move nothing and leave no undo step.
#[test]
fn dragging_down_moves_and_a_fixed_effect_or_a_drag_back_home_moves_nothing() {
    let (mut d, a) = Driver::crop_then_blur();
    let before = d.effects(a);
    let undo = d.undo_len();
    d.drag_header("crop", "crop", |crop| crop[1] + crop[3] - 2.0);
    assert_eq!(d.effects(a), before, "a drag that stays over its own header moves nothing");
    d.drag_header("motion", "gaussian_blur", |blur| blur[1] + blur[3] + 4.0);
    assert_eq!(d.effects(a), before, "Motion keeps its place");
    assert_eq!(d.undo_len(), undo, "no undo step for either");
    d.drag_header("crop", "gaussian_blur", |blur| blur[1] + blur[3] + 4.0);
    assert!(d.at(a, "crop") > d.at(a, "gaussian_blur"), "the crop went below the blur: {:?}", d.effects(a));
}

impl Driver {
    /// Takes `effect` of the Effects panel by the mouse and holds it over Effect Controls at height `y`.
    fn hold_over(&mut self, effect: &str, y: f64) -> egui::Pos2 {
        let item = self.expect_rect(&format!("effects.item.{effect}"));
        let panel = self.expect_rect("effectControls.dropTarget");
        let from = egui::pos2((item[0] + 20.0) as f32, (item[1] + item[3] / 2.0) as f32);
        let to = egui::pos2((panel[0] + 60.0) as f32, y as f32);
        let press = egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
        let steps = (1..=8).map(|n| egui::Event::PointerMoved(from + (to - from) * (n as f32 / 8.0)));
        for event in [egui::Event::PointerMoved(from), press].into_iter().chain(steps) {
            self.harness.input_mut().events.push(event);
            self.harness.step();
        }
        self.frames(2);
        to
    }

    fn let_go(&mut self, pos: egui::Pos2) {
        let release = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE };
        self.harness.input_mut().events.push(release);
        self.harness.step();
        self.frames(3);
    }

    fn shot(&mut self, name: &str) {
        save_shot(self, 10, &format!("{name}.png"));
    }

    /// The clip's standard effects, top to bottom.
    fn standard(&mut self, clip: u64) -> Vec<String> {
        self.effects(clip).into_iter().filter(|e| filmcraft_project::find_effect(e).is_some_and(|d| !d.intrinsic)).collect()
    }
}

/// A header being dragged asks the cursor service for the closed hand, so it is the drawn fist of every other drag, not
/// the system's.
#[test]
fn a_dragged_header_shows_the_drawn_closed_hand() {
    use craft::behavior::{Cursor, PaintedCursor};
    let (mut d, _) = Driver::crop_then_blur();
    let r = d.header("gaussian_blur");
    let from = egui::pos2((r[0] + 40.0) as f32, (r[1] + r[3] / 2.0) as f32);
    let to = from - egui::vec2(0.0, r[3] as f32);
    let press = egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
    for event in [egui::Event::PointerMoved(from), press, egui::Event::PointerMoved(to)] {
        d.harness.input_mut().events.push(event);
        d.harness.step();
    }
    d.frames(2);
    assert_eq!(craft::ui::runtime::cursor::current(&d.harness.ctx), Some(Cursor::Painted(PaintedCursor::Grabbing)));
    d.let_go(to);
}

/// Nick, 2026-12-23: "when I drag an effect on my Effect Control Pannel I can't choose where level to leave the effect".
/// An effect of the Effects panel dropped over the list lands at the level under the pointer in one undo step: in front
/// of the effect whose header it is above, last where it is below them all, and first over the fixed effects. Escape
/// drops nothing. The rows' kept states stay with their effects.
#[test]
fn an_effect_dropped_between_two_effects_lands_there() {
    let (mut d, a) = Driver::crop_then_blur();
    d.ok("ui.panel.show", json!({"panel": "Effects"}));
    d.ok("ui.set", json!({"effectsSearch": "Tint"}));
    d.frames(3);
    let head = |d: &mut Driver, effect: &str| d.expect_rect(&format!("effectControls.effect.{effect}"));
    let (crop, blur, motion) = (head(&mut d, "crop"), head(&mut d, "gaussian_blur"), head(&mut d, "motion"));
    let below = blur[1] + blur[3] + 40.0;
    let blur_closed = |d: &mut Driver| {
        let key = format!("{a}:{}", d.at(a, "gaussian_blur"));
        d.app().ui.collapsed_fx.contains(&key)
    };
    assert!(blur_closed(&mut d), "premise: the blur is folded");
    let undo = d.undo_len();
    for (what, y, expected) in [
        ("between the two", blur[1] + 2.0, ["crop", "tint", "gaussian_blur"]),
        ("on the lower half of the crop", crop[1] + crop[3] - 2.0, ["crop", "tint", "gaussian_blur"]),
        ("above the crop", crop[1] + 2.0, ["tint", "crop", "gaussian_blur"]),
        ("over Motion", motion[1] + 2.0, ["tint", "crop", "gaussian_blur"]),
        ("below them all", below, ["crop", "gaussian_blur", "tint"]),
    ] {
        let at = d.hold_over("tint", y);
        d.shot(&format!("effect_drop_{}", what.replace(' ', "_")));
        d.let_go(at);
        assert_eq!(d.standard(a), expected, "dropped {what}");
        assert_eq!(d.undo_len(), undo + 1, "one undo step, dropped {what}");
        assert!(blur_closed(&mut d), "the blur stays folded, dropped {what}");
        d.ok("ui.key", json!({"key": "Cmd+Z"}));
        d.frames(3);
        assert_eq!(d.standard(a), ["crop", "gaussian_blur"], "undone, dropped {what}");
        assert!(blur_closed(&mut d), "the blur stays folded after Undo, dropped {what}");
    }
    let at = d.hold_over("tint", crop[1] + 2.0);
    d.ok("ui.key", json!({"key": "Escape"}));
    d.let_go(at);
    assert_eq!(d.standard(a), ["crop", "gaussian_blur"], "Escape drops nothing");
}

/// The level a dragged header lands at is marked by a line in the theme's drop colour: Charcoal's accent fill is too
/// dark on its panel to be seen as a line.
#[test]
fn the_effect_landing_line_takes_charcoals_drop_colour() {
    let (mut d, _) = Driver::crop_then_blur();
    d.ok("ui.set", json!({"theme": "charcoal"}));
    d.frames(3);
    let blur = d.header("gaussian_blur");
    let crop = d.expect_rect("effectControls.effect.crop");
    let from = egui::pos2(blur[0] as f32 + 40.0, (blur[1] + blur[3] / 2.0) as f32);
    let to = egui::pos2(from.x, crop[1] as f32 + 2.0);
    let press = egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
    let steps = (1..=8).map(|n| egui::Event::PointerMoved(from.lerp(to, n as f32 / 8.0)));
    for event in [egui::Event::PointerMoved(from), press].into_iter().chain(steps) {
        d.harness.input_mut().events.push(event);
        d.harness.step();
    }
    d.frames(2);

    let color = craft::ui::runtime::env::Env::of_root(&d.harness.ctx).tokens.color;
    let ink = craft::ui::style::rgba_color;
    let panel = egui_rect(d.expect_rect("effectControls.dropTarget"));
    let mut lines = Vec::new();
    d.harness.output().shapes.iter().for_each(|c| level_lines(&c.shape, panel.expand(1.0), &mut lines));
    assert!(lines.contains(&ink(color.line.drop)), "the landing line is in line.drop: {lines:?}");
    assert!(!lines.contains(&ink(color.accent.solid)), "no line is in accent.solid: {lines:?}");
    d.let_go(to);
}

/// The colours of the level line segments inside `area`.
fn level_lines(shape: &egui::Shape, area: egui::Rect, out: &mut Vec<egui::Color32>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| level_lines(s, area, out)),
        egui::Shape::LineSegment { points, stroke } if points[0].y == points[1].y && area.contains(points[0]) && area.contains(points[1]) => {
            out.push(stroke.color)
        }
        _ => {}
    }
}

/// Move Up and Move Down in an effect's menu do the same by keyboard or mouse, one place at a time, and are offered
/// only where there is a place to move to.
#[test]
fn move_up_and_move_down_in_the_effect_menu_change_the_order() {
    let (mut d, a) = Driver::crop_then_blur();
    d.header("gaussian_blur");
    d.ok("ui.click", json!({"id": "effectControls.effect.gaussian_blur", "button": "right"}));
    d.frames(3);
    assert!(!d.has("effectControls.effect.gaussian_blur.moveDown"), "the last effect has no Move Down");
    d.click("effectControls.effect.gaussian_blur.moveUp");
    assert!(d.at(a, "gaussian_blur") < d.at(a, "crop"), "Move Up put the blur first: {:?}", d.effects(a));
    d.header("gaussian_blur");
    d.ok("ui.click", json!({"id": "effectControls.effect.gaussian_blur", "button": "right"}));
    d.frames(3);
    assert!(!d.has("effectControls.effect.gaussian_blur.moveUp"), "the first one under the fixed effects has no Move Up");
    d.click("effectControls.effect.gaussian_blur.moveDown");
    assert!(d.at(a, "gaussian_blur") > d.at(a, "crop"), "Move Down put it back: {:?}", d.effects(a));
    d.header("motion");
    d.ok("ui.click", json!({"id": "effectControls.effect.motion", "button": "right"}));
    d.frames(3);
    assert!(!d.has("effectControls.effect.motion.moveUp") && !d.has("effectControls.effect.motion.moveDown"), "a fixed effect does not move");
}

/// Two blurs keyframed at the same time: the selected keyframe stays on its own blur when the two change places through
/// the effect menu, and undoing the move takes the selection back with it.
#[test]
fn a_selected_keyframe_stays_with_its_effect_when_that_moves() {
    let mut d = Driver::open(demo_session(), crate::support::builder().with_size(egui::vec2(1600.0, 1100.0)));
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    let seq = d.exec("sequence.inspect", json!({}));
    let a = seq["video"][0]["items"][0]["clip"].as_u64().unwrap();
    for _ in 0..2 {
        d.exec("effects.apply", json!({"clips": [a], "effect": "gaussian_blur"}));
    }
    let places: Vec<usize> = d.effects(a).iter().enumerate().filter(|(_, e)| *e == "gaussian_blur").map(|(i, _)| i).collect();
    let time = seq["video"][0]["items"][0]["start"].as_i64().unwrap_or(0);
    for (effect, value) in [(places[0], 7.0), (places[1], 9.0)] {
        d.exec("effects.addKeyframe", json!({"clip": a, "effect": effect, "param": "blurriness", "time": time}));
        d.exec("effects.setParam", json!({"clip": a, "effect": effect, "param": "blurriness", "value": value, "time": time}));
    }
    d.exec("timeline.select", json!({"clips": [a]}));
    d.frames(3);
    let key_time = d.app().session.active_sequence().unwrap().find_item(ClipId(a)).unwrap().1.effects[places[0]].param("blurriness").unwrap().keyframes[0].time;
    d.app().ui.keyframe_selection =
        vec![filmcraft_ui_egui::state::KeyframeRef { clip: a, effect: places[0], param: "blurriness".into(), mask: None, time: key_time }];
    d.frames(2);
    // the value of the blur that holds the selected keyframe
    let selected = |d: &mut Driver| {
        let effect = d.app().ui.keyframe_selection.first().expect("a keyframe is selected").effect;
        let item = d.app().session.active_sequence().unwrap().find_item(ClipId(a)).unwrap().1.clone();
        item.effects[effect].param("blurriness").unwrap().keyframes[0].value.as_f64()
    };
    assert_eq!(selected(&mut d), Some(7.0), "premise");
    // both blurs' headers carry the same id, so the click goes to a place on the one it resolves to
    let r = d.header("gaussian_blur");
    d.ok("ui.click", json!({"x": r[0] + r[2] / 2.0, "y": r[1] + r[3] / 2.0, "button": "right"}));
    d.frames(3);
    // two movable effects: whichever header was clicked, its one move swaps them
    let step = if d.has("effectControls.effect.gaussian_blur.moveUp") { "moveUp" } else { "moveDown" };
    d.click(&format!("effectControls.effect.gaussian_blur.{step}"));
    d.frames(3);
    assert_eq!(d.app().ui.keyframe_selection[0].effect, places[1], "the selection went down with its blur");
    assert_eq!(selected(&mut d), Some(7.0));
    d.ok("ui.key", json!({"key": "Cmd+Z"}));
    d.frames(3);
    assert_eq!(d.app().ui.keyframe_selection[0].effect, places[0], "Undo takes it back");
    assert_eq!(selected(&mut d), Some(7.0));
}

/// A keyframe picked after a blur has moved goes with its blur through Undo and Redo of the move, though nothing was
/// selected when it moved.
#[test]
fn a_keyframe_picked_after_a_move_stays_with_its_effect_through_undo_and_redo() {
    let mut d = Driver::open(demo_session(), crate::support::builder().with_size(egui::vec2(1600.0, 1100.0)));
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    let seq = d.exec("sequence.inspect", json!({}));
    let a = seq["video"][0]["items"][0]["clip"].as_u64().unwrap();
    for _ in 0..2 {
        d.exec("effects.apply", json!({"clips": [a], "effect": "gaussian_blur"}));
    }
    let places: Vec<usize> = d.effects(a).iter().enumerate().filter(|(_, e)| *e == "gaussian_blur").map(|(i, _)| i).collect();
    let time = seq["video"][0]["items"][0]["start"].as_i64().unwrap_or(0);
    for (effect, value) in [(places[0], 7.0), (places[1], 9.0)] {
        d.exec("effects.addKeyframe", json!({"clip": a, "effect": effect, "param": "blurriness", "time": time}));
        d.exec("effects.setParam", json!({"clip": a, "effect": effect, "param": "blurriness", "value": value, "time": time}));
    }
    d.exec("timeline.select", json!({"clips": [a]}));
    d.frames(3);
    d.exec("effects.reorder", json!({"clip": a, "from": places[0], "to": places[1]}));
    d.frames(3);
    let key_time = d.app().session.active_sequence().unwrap().find_item(ClipId(a)).unwrap().1.effects[places[1]].param("blurriness").unwrap().keyframes[0].time;
    d.app().ui.keyframe_selection =
        vec![filmcraft_ui_egui::state::KeyframeRef { clip: a, effect: places[1], param: "blurriness".into(), mask: None, time: key_time }];
    d.frames(2);
    for (command, place) in [("edit.undo", places[0]), ("edit.redo", places[1])] {
        d.exec(command, json!({}));
        d.frames(3);
        assert_eq!(d.app().ui.keyframe_selection[0].effect, place, "{command}");
    }
}

/// What a row keeps (closed, open graph, graph range, closed mask) is stored under its effect's index: it goes with the
/// effect when that moves, and back with Undo. Entries of other panels in the same lists stay.
#[test]
fn the_rows_states_stay_with_their_effect_when_it_moves() {
    let mut d = Driver::open(demo_session(), crate::support::builder().with_size(egui::vec2(1600.0, 1100.0)));
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    let seq = d.exec("sequence.inspect", json!({}));
    let a = seq["video"][0]["items"][0]["clip"].as_u64().unwrap();
    for _ in 0..2 {
        d.exec("effects.apply", json!({"clips": [a], "effect": "gaussian_blur"}));
    }
    let places: Vec<usize> = d.effects(a).iter().enumerate().filter(|(_, e)| *e == "gaussian_blur").map(|(i, _)| i).collect();
    let (p, q) = (places[0], places[1]);
    let time = seq["video"][0]["items"][0]["start"].as_i64().unwrap_or(0);
    for (effect, value) in [(p, 7.0), (q, 9.0)] {
        d.exec("effects.addKeyframe", json!({"clip": a, "effect": effect, "param": "blurriness", "time": time}));
        d.exec("effects.setParam", json!({"clip": a, "effect": effect, "param": "blurriness", "value": value, "time": time}));
    }
    d.exec("timeline.select", json!({"clips": [a]}));
    d.frames(3);
    // the first blur has its graph open and a closed mask, the second is closed
    let ui = &mut d.app().ui;
    ui.expanded_fx.push(format!("graph:{a}:{p}:blurriness"));
    ui.collapsed_fx.extend([format!("{a}:{q}"), format!("mask:{a}:{p}:0"), "props:other panel".into()]);
    ui.graph_ranges.insert(format!("graph:{a}:{p}:blurriness:false"), Default::default());
    d.frames(3);
    let check = |d: &mut Driver, open: usize, closed: usize, when: &str| {
        let ui = &d.app().ui;
        assert!(ui.expanded_fx.contains(&format!("graph:{a}:{open}:blurriness")), "{when}: {:?}", ui.expanded_fx);
        assert!(!ui.expanded_fx.contains(&format!("graph:{a}:{closed}:blurriness")), "{when}: {:?}", ui.expanded_fx);
        assert!(ui.collapsed_fx.contains(&format!("{a}:{closed}")), "{when}: {:?}", ui.collapsed_fx);
        assert!(!ui.collapsed_fx.contains(&format!("{a}:{open}")), "{when}: {:?}", ui.collapsed_fx);
        assert!(ui.collapsed_fx.contains(&format!("mask:{a}:{open}:0")), "{when}: {:?}", ui.collapsed_fx);
        assert!(ui.collapsed_fx.contains(&"props:other panel".to_owned()), "{when}");
        assert!(ui.graph_ranges.contains_key(&format!("graph:{a}:{open}:blurriness:false")), "{when}");
        assert!(!ui.graph_ranges.contains_key(&format!("graph:{a}:{closed}:blurriness:false")), "{when}");
    };
    check(&mut d, p, q, "before");
    // both blurs' headers carry the same id, and their one move swaps them
    let r = d.header("gaussian_blur");
    d.ok("ui.click", json!({"x": r[0] + r[2] / 2.0, "y": r[1] + r[3] / 2.0, "button": "right"}));
    d.frames(3);
    let step = if d.has("effectControls.effect.gaussian_blur.moveUp") { "moveUp" } else { "moveDown" };
    d.click(&format!("effectControls.effect.gaussian_blur.{step}"));
    d.frames(3);
    check(&mut d, q, p, "moved");
    d.ok("ui.key", json!({"key": "Cmd+Z"}));
    d.frames(3);
    check(&mut d, p, q, "undone");
}
