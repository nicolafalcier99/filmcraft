//! Copy, Cut and Paste of effects with the keys a hand presses (Nick, 2026-12-19: "I can't copy paste the effect with
//! Command + V, and also the Command + X to cut it to move it to another clip"): the effect is pressed in Effect
//! Controls, the clip to paste on is pressed in the Timeline, and ⌘C, ⌘X and ⌘V do the rest. Each Cut and each Paste
//! is one undo step; a clip copied in the Timeline still pastes clips.

use crate::support::{Drive, Launch, demo_session, driver, reveal_in_effect_controls};
use filmcraft_project::{ClipId, TrackItem};
use serde_json::json;

driver!(Driver; const CLICK_SETTLE: usize = 3;);

const BLUR: &str = "effectControls.effect.gaussian_blur";
const MOTION: &str = "effectControls.effect.motion";

impl Driver {
    /// The demo with Effect Controls open and two clips of V1: the first has a Gaussian Blur whose Blurriness has
    /// keyframes 0.5 s and 1.5 s into the clip (10 and 40), and a Motion turned by 45°.
    fn two_clips() -> (Self, u64, u64) {
        let mut d = Driver::open(demo_session(), crate::support::builder().with_size(egui::vec2(1600.0, 1100.0)));
        d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
        let seq = d.exec("sequence.inspect", json!({}));
        let clip = |n: usize| seq["video"][0]["items"][n]["clip"].as_u64().unwrap();
        let (a, b) = (clip(0), clip(1));
        d.exec("effects.apply", json!({"clips": [a], "effect": "gaussian_blur"}));
        let start = d.item(a).start.0;
        for (at, value) in [(0.5, 10.0), (1.5, 40.0)] {
            let time = start + filmcraft_time::Tick::from_seconds_f64(at).0;
            d.exec("effects.addKeyframe", json!({"clip": a, "effect": "gaussian_blur", "param": "blurriness", "time": time, "value": value}));
        }
        d.exec("effects.setParam", json!({"clip": a, "effect": "motion", "param": "rotation", "value": 45.0}));
        d.frames(3);
        (d, a, b)
    }

    fn item(&mut self, clip: u64) -> TrackItem {
        self.app().session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.clone()
    }

    fn clip_count(&mut self) -> usize {
        let q = self.app().session.active_sequence().unwrap().clone();
        q.video_tracks.iter().chain(&q.audio_tracks).map(|t| t.items.len()).sum()
    }

    fn undo_len(&mut self) -> usize {
        self.exec("history.list", json!({}))["undo"].as_array().map_or(0, Vec::len)
    }

    /// The Blurriness keyframes of `clip`'s Gaussian Blurs: (time from the clip's start in its media, value), one list
    /// per blur.
    fn blur_keys(&mut self, clip: u64) -> Vec<Vec<(i64, f64)>> {
        let it = self.item(clip);
        it.effects
            .iter()
            .filter(|e| e.effect == "gaussian_blur")
            .map(|e| e.param("blurriness").unwrap().keyframes.iter().map(|k| ((k.time - it.source_in).0, k.value.as_f64().unwrap())).collect())
            .collect()
    }

    fn rotation(&mut self, clip: u64) -> f64 {
        self.item(clip).effect("motion").unwrap().param("rotation").unwrap().value.as_f64().unwrap()
    }

    /// A press on `clip` in the Timeline, as the mouse does it.
    fn press_clip(&mut self, clip: u64) {
        self.click(&format!("timeline.clip.{clip}"));
    }

    /// A press on the header of the effect row `row` in Effect Controls, scrolled into view first.
    fn press_effect(&mut self, row: &str) {
        reveal_in_effect_controls(self, row, |d, id| d.expect_rect(id));
        self.click(row);
    }

    fn key(&mut self, chord: &str) {
        self.ok("ui.key", json!({"key": chord}));
        self.frames(3);
    }
}

/// ⌘C on an effect pressed in Effect Controls, a press on another clip in the Timeline, ⌘V: the effect is on that clip
/// with its settings and its keyframes at the same distance from the clip's start, in one undo step, and no clip is
/// placed.
#[test]
fn cmd_c_on_an_effect_then_cmd_v_on_a_clip_pressed_in_the_timeline_pastes_the_effect() {
    let (mut d, a, b) = Driver::two_clips();
    let keys = d.blur_keys(a);
    assert_eq!(keys.len(), 1, "premise: one blur on the first clip");
    assert!(d.blur_keys(b).is_empty(), "premise: none on the second");
    d.press_clip(a);
    d.press_effect(BLUR);
    d.key("Cmd+C");
    assert!(d.app().session.state.clipboard.is_empty(), "the effect was copied, not the clip");
    d.press_clip(b);
    let (clips, undo) = (d.clip_count(), d.undo_len());
    d.key("Cmd+V");
    assert_eq!(d.blur_keys(b), keys, "the blur with its keyframes is on the second clip");
    assert_eq!(d.clip_count(), clips, "Paste places no clip");
    assert_eq!(d.undo_len(), undo + 1, "one undo step");
    d.key("Cmd+Z");
    assert!(d.blur_keys(b).is_empty(), "one Undo takes the paste back");
    assert_eq!(d.blur_keys(a), keys, "the first clip keeps its blur");
}

/// ⌘X on an effect pressed in Effect Controls takes it off its clip in one undo step, and leaves the clip in the
/// Timeline. ⌘V on another clip pressed in the Timeline puts it there.
#[test]
fn cmd_x_on_an_effect_moves_it_to_a_clip_pressed_in_the_timeline() {
    let (mut d, a, b) = Driver::two_clips();
    let keys = d.blur_keys(a);
    d.press_clip(a);
    d.press_effect(BLUR);
    let (clips, undo) = (d.clip_count(), d.undo_len());
    d.key("Cmd+X");
    assert_eq!(d.clip_count(), clips, "Cut in Effect Controls cuts no clip");
    assert!(d.blur_keys(a).is_empty(), "the blur is off the first clip");
    assert!((d.rotation(a) - 45.0).abs() < 1e-9, "its other effects stay");
    assert_eq!(d.undo_len(), undo + 1, "one undo step");
    d.key("Cmd+Z");
    assert_eq!(d.blur_keys(a), keys, "one Undo brings it back");
    d.key("Cmd+Shift+Z");
    assert!(d.blur_keys(a).is_empty(), "Redo takes it off again");
    d.press_clip(b);
    let undo = d.undo_len();
    d.key("Cmd+V");
    assert_eq!(d.blur_keys(b), keys, "the cut blur is on the second clip");
    assert_eq!(d.clip_count(), clips, "Paste places no clip");
    assert_eq!(d.undo_len(), undo + 1, "one undo step");
}

/// Edit ▸ Cut, Copy and Paste do what the keys do while Effect Controls has the focus, and Paste reaches a clip pressed
/// in Effect Controls' own clip too (the second clip shown there).
#[test]
fn the_edit_menu_cuts_copies_and_pastes_the_effect_pressed_in_effect_controls() {
    let (mut d, a, b) = Driver::two_clips();
    let keys = d.blur_keys(a);
    d.press_clip(a);
    d.press_effect(BLUR);
    d.menu("edit.copy");
    assert_eq!(d.blur_keys(a), keys, "Copy leaves the blur");
    assert!(d.app().session.state.clipboard.is_empty(), "the effect was copied, not the clip");
    d.press_clip(b);
    d.press_effect(MOTION);
    d.menu("edit.paste");
    assert_eq!(d.blur_keys(b), keys, "Edit ▸ Paste with Effect Controls focused puts the blur on the clip it shows");
    d.press_clip(a);
    d.press_effect(BLUR);
    let clips = d.clip_count();
    d.menu("edit.cut");
    assert_eq!(d.clip_count(), clips, "Edit ▸ Cut cuts no clip");
    assert!(d.blur_keys(a).is_empty(), "Edit ▸ Cut takes the blur off");
}

/// Motion and the other fixed effects cannot be taken off a clip (as Delete in Effect Controls does not), so ⌘X on one
/// copies it and leaves it: ⌘V on another clip gives that clip the same values, not a second Motion.
#[test]
fn cmd_x_on_a_fixed_effect_copies_it_and_leaves_it_on_its_clip() {
    let (mut d, a, b) = Driver::two_clips();
    d.press_clip(a);
    d.press_effect(MOTION);
    let (clips, undo) = (d.clip_count(), d.undo_len());
    d.key("Cmd+X");
    assert_eq!(d.clip_count(), clips, "Cut cuts no clip");
    assert!((d.rotation(a) - 45.0).abs() < 1e-9, "Motion stays on its clip as it was");
    assert_eq!(d.undo_len(), undo, "nothing changed, so no undo step");
    d.press_clip(b);
    d.key("Cmd+V");
    assert!((d.rotation(b) - 45.0).abs() < 1e-9, "the second clip takes the Motion's values");
    assert_eq!(d.item(b).effects.iter().filter(|e| e.effect == "motion").count(), 1, "not a second Motion");
}

/// ⌘C and ⌘V on an effect of one clip, with nothing else pressed between them, put a second one on that clip (Nick,
/// 2026-12-23): the same settings and keyframes, right under the first, picked in Effect Controls, in one undo step.
/// A fixed effect stays the only one of its kind.
#[test]
fn cmd_c_and_cmd_v_on_an_effect_put_a_second_one_on_the_same_clip() {
    let (mut d, a, _) = Driver::two_clips();
    d.exec("effects.apply", json!({"clips": [a], "effect": "sharpen"}));
    let keys = d.blur_keys(a)[0].clone();
    d.press_clip(a);
    d.press_effect(BLUR);
    d.key("Cmd+C");
    let (clips, undo) = (d.clip_count(), d.undo_len());
    d.key("Cmd+V");
    assert_eq!(d.blur_keys(a), [keys.clone(), keys.clone()], "a second blur with the first one's keyframes");
    let order: Vec<String> = d.item(a).effects.iter().map(|e| e.effect.clone()).filter(|e| e == "gaussian_blur" || e == "sharpen").collect();
    assert_eq!(order, ["gaussian_blur", "gaussian_blur", "sharpen"], "right under the first");
    assert_eq!(d.app().session.state.selected_effect.as_ref().map(|e| (e.effect.clone(), e.instance)), Some(("gaussian_blur".into(), 1)), "picked");
    assert_eq!((d.clip_count(), d.undo_len()), (clips, undo + 1), "no clip is placed, one undo step");
    d.key("Cmd+Z");
    assert_eq!(d.blur_keys(a), [keys], "one Undo takes it off");

    d.press_effect(MOTION);
    d.key("Cmd+C");
    d.key("Cmd+V");
    assert_eq!(d.item(a).effects.iter().filter(|e| e.effect == "motion").count(), 1, "never a second Motion");
}

/// Clips copied in the Timeline still paste as clips, also after an effect was copied.
#[test]
fn a_clip_copied_in_the_timeline_still_pastes_a_clip() {
    let (mut d, a, _) = Driver::two_clips();
    d.press_clip(a);
    d.press_effect(BLUR);
    d.key("Cmd+C");
    d.press_clip(a);
    d.key("Cmd+C");
    assert!(!d.app().session.state.clipboard.is_empty(), "⌘C in the Timeline copies the clip");
    let clips = d.clip_count();
    d.key("Cmd+V");
    assert!(d.clip_count() > clips, "⌘V places the copied clip");
}
