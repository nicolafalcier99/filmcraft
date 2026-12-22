//! Turning motion blur on for the clips someone animates: by the setting, and by the command for clips that move already.

use filmcraft_project::effect::{MOTION_BLUR, SHUTTER_ANGLE};
use filmcraft_project::{ClipId, EffectInstance};
use serde_json::{Value, json};

use crate::Session;

fn demo() -> Session {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s
}

fn set(s: &mut Session, key: &str, value: Value) {
    s.execute("prefs.set", json!({"key": key, "value": value})).unwrap();
}

/// The first clips of V1, none of which moves.
fn still_clips(s: &Session, n: usize) -> Vec<u64> {
    let ids: Vec<u64> = s.active_sequence().unwrap().video_tracks[0]
        .items
        .iter()
        .filter(|it| !it.effects.iter().any(EffectInstance::moves))
        .map(|it| it.id.0)
        .take(n)
        .collect();
    assert_eq!(ids.len(), n);
    ids
}

fn effect(s: &Session, clip: u64, id: &str) -> EffectInstance {
    s.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.effect(id).unwrap().clone()
}

/// The clip's `(switch, shutter angle)` as stored.
fn blur(s: &Session, clip: u64) -> (Option<bool>, Option<f64>) {
    let m = effect(s, clip, "motion");
    (m.param(MOTION_BLUR).and_then(|p| p.value.as_bool()), m.param(SHUTTER_ANGLE).and_then(|p| p.value.as_f64()))
}

/// A keyframe of `value` at `part` of the clip's length.
fn key(s: &mut Session, clip: u64, effect: &str, param: &str, part: f64, value: Value) {
    let it = s.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1;
    let at = it.start.0 + (it.duration.0 as f64 * part) as i64;
    s.execute("effects.setParam", json!({"clip": clip, "effect": effect, "param": param, "value": value, "time": at, "keyframe": true})).unwrap();
}

fn transform_shutter(s: &Session, clip: u64) -> (bool, f64) {
    let e = effect(s, clip, "transform");
    (e.param("shutter_override").and_then(|p| p.value.as_bool()).unwrap(), e.param(SHUTTER_ANGLE).and_then(|p| p.value.as_f64()).unwrap())
}

#[test]
fn the_keyframe_that_makes_a_clip_move_turns_its_blur_on_in_the_same_step() {
    let mut s = demo();
    set(&mut s, "timeline.motionBlurAngle", json!(90.0));
    let c = still_clips(&s, 1)[0];
    key(&mut s, c, "motion", "scale", 0.1, json!(100.0));
    assert_eq!(blur(&s, c), (None, None), "one keyframe does not move the clip");
    key(&mut s, c, "motion", "scale", 0.4, json!(100.0));
    assert_eq!(blur(&s, c), (None, None), "nor do two of the same value");
    let (steps, before) = (s.history.undo.len(), s.project.clone());
    key(&mut s, c, "motion", "scale", 0.8, json!(130.0));
    assert_eq!(blur(&s, c), (Some(true), Some(90.0)));
    assert_eq!(s.history.undo.len(), steps + 1);
    s.undo();
    assert_eq!(s.project, before, "one undo takes back the keyframe and the blur");
    s.redo();
    assert_eq!(blur(&s, c), (Some(true), Some(90.0)));
}

#[test]
fn every_way_to_make_a_move_turns_the_blur_on() {
    let mut s = demo();
    let ids = still_clips(&s, 4);
    // the stopwatch, and a value at another time
    let c = ids[0];
    s.execute("effects.toggleAnimation", json!({"clip": c, "effect": "motion", "param": "position"})).unwrap();
    let it = s.active_sequence().unwrap().find_item(ClipId(c)).unwrap().1;
    let at = it.start.0 + it.duration.0 / 2;
    s.execute("effects.setParam", json!({"clip": c, "effect": "motion", "param": "position", "value": [0.0, 0.0], "time": at})).unwrap();
    assert_eq!(blur(&s, c), (Some(true), Some(180.0)));
    // another value for one of two equal keyframes
    let c = ids[1];
    key(&mut s, c, "motion", "rotation", 0.1, json!(0.0));
    key(&mut s, c, "motion", "rotation", 0.5, json!(0.0));
    let media = effect(&s, c, "motion").param("rotation").unwrap().keyframes[1].time.0;
    s.execute("effects.setKeyframe", json!({"clip": c, "effect": "motion", "param": "rotation", "mediaTime": media, "value": 20.0})).unwrap();
    assert_eq!(blur(&s, c).0, Some(true));
    // a drag of the value is one step, blur and all
    let c = ids[2];
    key(&mut s, c, "motion", "scale", 0.1, json!(100.0));
    let (steps, before) = (s.history.undo.len(), s.project.clone());
    let it = s.active_sequence().unwrap().find_item(ClipId(c)).unwrap().1;
    let at = it.start.0 + it.duration.0 / 2;
    for (i, v) in [100.0, 104.0, 109.0].into_iter().enumerate() {
        let p = json!({"clip": c, "effect": "motion", "param": "scale", "value": v, "time": at, "merge": true, "begin": i == 0});
        s.execute("effects.setParam", p).unwrap();
    }
    assert_eq!(blur(&s, c).0, Some(true));
    assert_eq!(s.history.undo.len(), steps + 1);
    s.undo();
    assert_eq!(s.project, before);
    // Transform, with its own switch
    let c = ids[3];
    s.execute("effects.apply", json!({"clips": [c], "effect": "transform"})).unwrap();
    key(&mut s, c, "transform", "opacity", 0.1, json!(0.0));
    key(&mut s, c, "transform", "opacity", 0.5, json!(100.0));
    assert!(!transform_shutter(&s, c).0, "a fade is no move");
    key(&mut s, c, "transform", "rotation", 0.1, json!(0.0));
    key(&mut s, c, "transform", "rotation", 0.5, json!(45.0));
    assert_eq!(transform_shutter(&s, c), (true, 180.0));
    assert_eq!(blur(&s, c), (None, None), "Motion does not move");
}

#[test]
fn with_the_setting_off_a_clip_stores_nothing() {
    let mut s = demo();
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(false));
    let c = still_clips(&s, 1)[0];
    key(&mut s, c, "motion", "scale", 0.1, json!(100.0));
    key(&mut s, c, "motion", "scale", 0.8, json!(130.0));
    assert_eq!(blur(&s, c), (None, None));
    // and a clip that moves already stays as it is when the setting is on again
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(true));
    key(&mut s, c, "motion", "scale", 0.9, json!(150.0));
    assert_eq!(blur(&s, c), (None, None));
}

#[test]
fn the_setting_is_on_by_default_and_survives_an_older_file() {
    let prefs = serde_json::from_value::<crate::settings::TimelinePrefs>(json!({})).unwrap();
    assert!(prefs.motion_blur_on_keyframes);
    assert_eq!(prefs.motion_blur_angle(), 180.0);
    let damaged = crate::settings::TimelinePrefs { motion_blur_angle: 5000.0, ..Default::default() };
    assert_eq!(damaged.motion_blur_angle(), 360.0);
}

#[test]
fn a_blur_switched_off_by_hand_stays_off() {
    let mut s = demo();
    let ids = still_clips(&s, 3);
    // before it moves, and after its keyframes are gone
    for (c, first) in [(ids[0], true), (ids[1], false)] {
        s.execute("effects.apply", json!({"clips": [c], "effect": "transform"})).unwrap();
        for (id, param, switch) in [("motion", "scale", MOTION_BLUR), ("transform", "rotation", "shutter_override")] {
            let off = json!({"clip": c, "effect": id, "param": switch, "value": false});
            if first {
                s.execute("effects.setParam", off.clone()).unwrap();
            }
            key(&mut s, c, id, param, 0.1, json!(100.0));
            key(&mut s, c, id, param, 0.5, json!(120.0));
            s.execute("effects.setParam", off).unwrap();
            s.execute("effects.toggleAnimation", json!({"clip": c, "effect": id, "param": param})).unwrap();
            key(&mut s, c, id, param, 0.1, json!(100.0));
            key(&mut s, c, id, param, 0.5, json!(140.0));
        }
        assert_eq!(blur(&s, c).0, Some(false));
        assert!(!transform_shutter(&s, c).0);
    }
    // Reset puts the choice back to none
    let c = ids[0];
    for (id, param) in [("motion", "scale"), ("transform", "rotation")] {
        let index = s.active_sequence().unwrap().find_item(ClipId(c)).unwrap().1.effects.iter().position(|e| e.effect == id).unwrap();
        s.execute("effects.toggleAnimation", json!({"clip": c, "effect": id, "param": param})).unwrap();
        s.execute("effects.reset", json!({"clip": c, "index": index})).unwrap();
        key(&mut s, c, id, param, 0.1, json!(100.0));
        key(&mut s, c, id, param, 0.5, json!(140.0));
    }
    assert_eq!(blur(&s, c).0, Some(true));
    assert!(transform_shutter(&s, c).0);
    s.execute("effects.resetParam", json!({"clip": c, "effect": "motion", "param": MOTION_BLUR})).unwrap();
    assert_eq!(blur(&s, c), (None, Some(180.0)));
}

/// Three clips that move without blur; the third had its blur switched off by hand.
fn moving_clips() -> (Session, Vec<u64>) {
    let mut s = demo();
    let ids = still_clips(&s, 3);
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(false));
    for &c in &ids {
        key(&mut s, c, "motion", "scale", 0.1, json!(100.0));
        key(&mut s, c, "motion", "scale", 0.5, json!(120.0));
    }
    s.execute("effects.setParam", json!({"clip": ids[2], "effect": "motion", "param": MOTION_BLUR, "value": false})).unwrap();
    (s, ids)
}

#[test]
fn the_command_blurs_the_selected_moving_clips_in_one_step() {
    const CMD: &str = "clip.motionBlurOn";
    let (mut s, ids) = moving_clips();
    s.execute("timeline.select", json!({"clips": [ids[0], ids[2]]})).unwrap();
    let (steps, before) = (s.history.undo.len(), s.project.clone());
    let r = s.execute(CMD, json!({"angle": 270.0})).unwrap();
    assert_eq!(r, json!({"clips": 2, "unchanged": 0}));
    assert_eq!(blur(&s, ids[0]), (Some(true), Some(270.0)));
    assert_eq!(blur(&s, ids[2]).0, Some(true), "selected, so it was asked for");
    assert_eq!(blur(&s, ids[1]), (None, None), "not selected");
    assert_eq!(s.history.undo.len(), steps + 1);
    // again: nothing to do, no step, and the angle someone chose stays
    assert_eq!(s.execute(CMD, json!({})).unwrap(), json!({"clips": 0, "unchanged": 2}));
    assert_eq!(blur(&s, ids[0]), (Some(true), Some(270.0)));
    assert_eq!(s.history.undo.len(), steps + 1);
    s.undo();
    assert_eq!(s.project, before);
    assert!(s.execute(CMD, json!({"angle": 400.0})).is_err());
}

#[test]
fn the_command_takes_the_whole_sequence_where_nothing_is_selected() {
    const CMD: &str = "clip.motionBlurOn";
    let (mut s, ids) = moving_clips();
    s.execute("effects.apply", json!({"clips": [ids[1]], "effect": "transform"})).unwrap();
    key(&mut s, ids[1], "transform", "rotation", 0.1, json!(0.0));
    key(&mut s, ids[1], "transform", "rotation", 0.5, json!(45.0));
    s.state.selection.clear();
    s.execute(CMD, json!({})).unwrap();
    assert_eq!(blur(&s, ids[0]), (Some(true), Some(180.0)));
    assert_eq!(blur(&s, ids[1]).0, Some(true));
    assert!(transform_shutter(&s, ids[1]).0);
    assert_eq!(blur(&s, ids[2]).0, Some(false), "switched off by hand");
    let still = s.active_sequence().unwrap().video_tracks.iter().flat_map(|t| &t.items).filter(|it| !it.effects.iter().any(EffectInstance::moves)).count();
    let stored = s.active_sequence().unwrap().video_tracks.iter().flat_map(|t| &t.items).filter(|it| it.effect("motion").unwrap().param(MOTION_BLUR).is_none());
    assert_eq!(stored.count(), still, "clips that do not move store nothing");
}

#[test]
fn the_command_refuses_what_it_cannot_blur() {
    const CMD: &str = "clip.motionBlurOn";
    let mut s = demo();
    let c = still_clips(&s, 1)[0];
    let before = s.project.clone();
    let error = s.execute(CMD, json!({"clips": [c]})).unwrap_err().to_string();
    assert!(error.contains("keyframes"), "{error}");
    let (mut locked, ids) = moving_clips();
    let track = locked.active_sequence().unwrap().video_tracks[0].id;
    locked
        .edit_sequence("lock", |q, _, _| {
            q.video_tracks.iter_mut().find(|t| t.id == track).unwrap().locked = true;
            Ok(())
        })
        .unwrap();
    assert!(locked.execute(CMD, json!({"clips": [ids[0]]})).is_err());
    locked.state.selection.clear();
    let _ = locked.execute(CMD, json!({}));
    assert_eq!(blur(&locked, ids[0]), (None, None), "a locked track stays as it is");
    assert_eq!(s.project, before);
    assert_eq!(crate::commands::find(CMD).unwrap().menu, ["Clip", "Video Options"]);
}

#[test]
fn pasted_and_removed_attributes_take_the_blur_along() {
    let (mut s, ids) = moving_clips();
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(true));
    s.execute("clip.motionBlurOn", json!({"clips": [ids[0]], "angle": 200.0})).unwrap();
    let still = still_clips(&s, 1)[0];
    let copy = |s: &mut Session, from: u64, to: u64, part: Value| {
        s.execute("timeline.select", json!({"clips": [from]})).unwrap();
        s.execute("edit.copy", json!({})).unwrap();
        s.execute("timeline.select", json!({"clips": [to]})).unwrap();
        s.execute("edit.pasteAttributes", json!({"motion": part, "effects": false})).unwrap();
    };
    copy(&mut s, ids[0], still, json!(true));
    assert_eq!(blur(&s, still), (Some(true), Some(200.0)));
    s.execute("edit.removeAttributes", json!({"clips": [still], "motion": [MOTION_BLUR, SHUTTER_ANGLE]})).unwrap();
    assert_eq!(blur(&s, still), (None, None));
    assert!(effect(&s, still, "motion").moves(), "its keyframes stay");
    // a copy looks like the clip it was copied from: one without blur brings none, whatever the setting
    s.execute("clip.motionBlurOn", json!({"clips": [still]})).unwrap();
    copy(&mut s, ids[1], still, json!(["scale", MOTION_BLUR, SHUTTER_ANGLE]));
    assert_eq!(blur(&s, still), (None, None));
}

#[test]
fn a_preset_that_makes_a_clip_move_turns_the_blur_on() {
    let (mut s, ids) = moving_clips();
    let motion = s.active_sequence().unwrap().find_item(ClipId(ids[0])).unwrap().1.effects.iter().position(|e| e.effect == "motion").unwrap();
    s.execute("presets.save", json!({"clip": ids[0], "effects": [motion], "name": "Push in"})).unwrap();
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(true));
    let c = still_clips(&s, 1)[0];
    s.execute("presets.apply", json!({"preset": "Push in", "clips": [c]})).unwrap();
    assert!(effect(&s, c, "motion").moves());
    assert_eq!(blur(&s, c).0, Some(true));
}

#[test]
fn the_shutter_angle_can_be_animated_before_it_is_stored() {
    let mut s = demo();
    let c = still_clips(&s, 1)[0];
    s.execute("effects.setParam", json!({"clip": c, "effect": "motion", "param": MOTION_BLUR, "value": true})).unwrap();
    assert_eq!(blur(&s, c), (Some(true), None), "premise");
    s.execute("effects.toggleAnimation", json!({"clip": c, "effect": "motion", "param": SHUTTER_ANGLE})).unwrap();
    let keys = effect(&s, c, "motion").param(SHUTTER_ANGLE).unwrap().keyframes.clone();
    assert_eq!(keys.iter().map(|k| k.value.as_f64()).collect::<Vec<_>>(), [Some(180.0)]);
}
