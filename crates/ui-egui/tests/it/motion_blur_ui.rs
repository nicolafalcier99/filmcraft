//! Motion's Motion Blur and Shutter Angle in Effect Controls, the setting that turns the blur on for clips that begin
//! to move, and the command in the Clip menu for clips that move already.

use crate::support::{Drive, Launch, demo_session, driver, reveal_in_effect_controls};
use egui_kittest::kittest::{NodeT, Queryable};
use filmcraft_project::ClipId;
use serde_json::{Value, json};

driver!(Driver; const CLICK_SETTLE: usize = 3;);

const SWITCH: &str = "effectControls.motion.motion_blur";
const ANGLE: &str = "effectControls.motion.shutter_angle";

impl Driver {
    /// The demo with Effect Controls open on V1's first clip.
    fn effect_controls() -> (Self, u64) {
        let mut d = Driver::open(demo_session(), crate::support::builder().with_size(egui::vec2(1600.0, 1100.0)));
        d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
        let seq = d.exec("sequence.inspect", json!({}));
        let clip = seq["video"][0]["items"][0]["clip"].as_u64().unwrap();
        d.exec("timeline.select", json!({"clips": [clip]}));
        d.frames(3);
        (d, clip)
    }

    fn stored(&mut self, clip: u64, param: &str) -> Value {
        let q = self.app().session.active_sequence().unwrap().clone();
        let p = q.find_item(ClipId(clip)).unwrap().1.effect("motion").unwrap().param(param).map(|p| p.value.clone());
        p.map_or(Value::Null, |v| v.as_bool().map_or_else(|| json!(v.as_f64()), |b| json!(b)))
    }

    fn project(&mut self) -> String {
        self.app().session.project.to_json()
    }

    fn press(&mut self, id: &str) {
        reveal_in_effect_controls(self, id, |d, id| d.expect_rect(id));
        self.click(id);
    }

    fn scale_key(&mut self, clip: u64, seconds: f64, value: f64) {
        let q = self.app().session.active_sequence().unwrap().clone();
        let at = q.find_item(ClipId(clip)).unwrap().1.start.0 + filmcraft_time::Tick::from_seconds_f64(seconds).0;
        self.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": value, "time": at, "keyframe": true}));
        self.frames(3);
    }

    fn undo_len(&mut self) -> usize {
        self.app().session.history.undo.len()
    }
}

#[test]
fn motion_shows_its_blur_before_it_is_stored_and_the_angle_works_only_while_it_is_on() {
    let (mut d, clip) = Driver::effect_controls();
    let before = d.project();
    reveal_in_effect_controls(&mut d, ANGLE, |d, id| d.expect_rect(id));
    assert_eq!(d.project(), before, "showing the rows stores nothing");
    let disabled = |d: &mut Driver| d.harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Shutter Angle").accesskit_node().is_disabled();
    assert!(disabled(&mut d), "the blur is off");
    let steps = d.undo_len();
    d.press(SWITCH);
    assert_eq!(d.stored(clip, "motion_blur"), json!(true));
    assert_eq!(d.undo_len(), steps + 1);
    assert!(!disabled(&mut d));
    d.press(SWITCH);
    assert_eq!(d.stored(clip, "motion_blur"), json!(false), "switched off by hand is stored, so a later move leaves it off");
    assert!(disabled(&mut d));
}

#[test]
fn a_clip_that_begins_to_move_shows_its_blur_switched_on() {
    use egui::accesskit::{Role, Toggled};
    let (mut d, clip) = Driver::effect_controls();
    d.scale_key(clip, 0.2, 100.0);
    d.scale_key(clip, 1.0, 130.0);
    reveal_in_effect_controls(&mut d, SWITCH, |d, id| d.expect_rect(id));
    assert_eq!(d.harness.get_by_role_and_label(Role::CheckBox, "Motion Blur").accesskit_node().toggled(), Some(Toggled::True));
    d.press(&format!("{SWITCH}.reset"));
    assert_eq!(d.stored(clip, "motion_blur"), Value::Null, "Reset leaves nothing stored");
}

#[test]
fn the_clip_menu_turns_the_blur_on_for_a_clip_that_moves_already() {
    let (mut d, clip) = Driver::effect_controls();
    d.exec("prefs.set", json!({"key": "timeline.motionBlurOnKeyframes", "value": false}));
    d.scale_key(clip, 0.2, 100.0);
    d.scale_key(clip, 1.0, 130.0);
    assert_eq!(d.stored(clip, "motion_blur"), Value::Null, "premise: the setting is off");
    d.menu("clip.motionBlurOn");
    assert_eq!(d.stored(clip, "motion_blur"), json!(true));
    assert_eq!(d.stored(clip, "shutter_angle"), json!(180.0));
}
