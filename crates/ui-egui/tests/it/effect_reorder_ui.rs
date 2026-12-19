//! Moving effects up and down in Effect Controls (Nick, 2026-12-19: "I can't move the effects up and down in the
//! Effects Controls"): an effect's header is dragged above or below another effect, or Move Up / Move Down is picked
//! in its menu, and the clip's effects take the new order in one undo step. Motion and the other fixed effects keep
//! their places.

use crate::support::{Drive, Launch, demo_session, driver, reveal_in_effect_controls};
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
