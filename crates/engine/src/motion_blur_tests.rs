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
    let error = locked.execute(CMD, json!({})).unwrap_err();
    assert!(matches!(error, crate::EngineError::Edit(filmcraft_edit::EditError::Locked)), "its moving clips are all on the locked track: {error}");
    assert_eq!(blur(&locked, ids[0]), (None, None), "a locked track stays as it is");
    assert_eq!(s.project, before);
    assert_eq!(crate::commands::find(CMD).unwrap().menu, ["Clip", "Video Options"]);
}

#[test]
fn the_command_names_the_lock_when_it_is_what_keeps_the_moving_clip_out() {
    const CMD: &str = "clip.motionBlurOn";
    let (mut s, ids) = moving_clips();
    let still = still_clips(&s, 1)[0];
    let q = s.active_sequence().unwrap();
    let sound = q.audio_tracks.iter().flat_map(|t| &t.items).next().unwrap().id.0;
    let (track, other) =
        (q.video_tracks[0].id, q.video_tracks.iter().skip(1).flat_map(|t| &t.items).find(|it| !it.effects.iter().any(EffectInstance::moves)).unwrap().id.0);
    s.edit_sequence("lock", |q, _, _| {
        q.video_tracks.iter_mut().find(|t| t.id == track).unwrap().locked = true;
        Ok(())
    })
    .unwrap();
    let before = s.project.clone();
    for with in [other, sound] {
        let error = s.execute(CMD, json!({"clips": [ids[0], with]})).unwrap_err();
        assert!(matches!(error, crate::EngineError::Edit(filmcraft_edit::EditError::Locked)), "{error}");
        s.execute("timeline.select", json!({"clips": [ids[0], with]})).unwrap();
        let error = s.execute(CMD, json!({})).unwrap_err();
        assert!(matches!(error, crate::EngineError::Edit(filmcraft_edit::EditError::Locked)), "selected: {error}");
        // the lock is not the reason where the locked clip does not move either
        let error = s.execute(CMD, json!({"clips": [still, with]})).unwrap_err().to_string();
        assert!(error.contains("keyframes"), "{error}");
    }
    assert_eq!(s.project, before);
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

/// Paste these Motion parameters of `from`, and its other effects where `effects` is set, onto `to`.
fn paste_motion(s: &mut Session, from: u64, to: u64, params: &[&str], effects: bool) {
    s.execute("timeline.select", json!({"clips": [from]})).unwrap();
    s.execute("edit.copy", json!({})).unwrap();
    s.execute("timeline.select", json!({"clips": [to]})).unwrap();
    s.execute("edit.pasteAttributes", json!({"motion": params, "effects": effects})).unwrap();
}

#[test]
fn pasted_keyframes_without_the_blur_parameters_turn_the_blur_on() {
    let (mut s, ids) = moving_clips();
    let still = still_clips(&s, 1)[0];
    // a Transform that moves without its shutter comes along as it is
    s.execute("effects.apply", json!({"clips": [ids[0]], "effect": "transform"})).unwrap();
    key(&mut s, ids[0], "transform", "rotation", 0.1, json!(0.0));
    key(&mut s, ids[0], "transform", "rotation", 0.5, json!(45.0));
    assert!(!transform_shutter(&s, ids[0]).0, "premise");
    let before = s.project.clone();
    paste_motion(&mut s, ids[0], still, &["scale"], true);
    assert!(effect(&s, still, "motion").moves(), "premise");
    assert_eq!(blur(&s, still), (None, None), "the setting is off");
    s.undo();
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(true));
    set(&mut s, "timeline.motionBlurAngle", json!(90.0));
    let steps = s.history.undo.len();
    paste_motion(&mut s, ids[0], still, &["scale"], true);
    assert_eq!(blur(&s, still), (Some(true), Some(90.0)));
    assert!(!transform_shutter(&s, still).0, "a copied effect looks like the one it was copied from");
    assert_eq!(s.history.undo.len(), steps + 1);
    s.undo();
    assert_eq!(s.project, before, "one undo takes back the keyframes and the blur");
    // where it was switched off by hand it stays off
    s.execute("effects.setParam", json!({"clip": still, "effect": "motion", "param": MOTION_BLUR, "value": false})).unwrap();
    paste_motion(&mut s, ids[0], still, &["scale"], false);
    assert!(effect(&s, still, "motion").moves(), "premise");
    assert_eq!(blur(&s, still), (Some(false), None));
}

#[test]
fn switching_uniform_scale_off_over_moving_scale_width_turns_the_blur_on() {
    let mut s = demo();
    for (id, c) in ["motion", "transform"].into_iter().zip(still_clips(&s, 2)) {
        if id == "transform" {
            s.execute("effects.apply", json!({"clips": [c], "effect": id})).unwrap();
        }
        let on = |s: &Session| if id == "motion" { blur(s, c).0 == Some(true) } else { transform_shutter(s, c).0 };
        s.execute("effects.setParam", json!({"clip": c, "effect": id, "param": "uniform_scale", "value": true})).unwrap();
        key(&mut s, c, id, "scale_width", 0.1, json!(100.0));
        key(&mut s, c, id, "scale_width", 0.8, json!(150.0));
        assert!(!on(&s), "{id}: Uniform Scale ignores Scale Width");
        assert!(s.execute("clip.motionBlurOn", json!({"clips": [c]})).is_err(), "{id}: nothing moves");
        let (steps, before) = (s.history.undo.len(), s.project.clone());
        s.execute("effects.setParam", json!({"clip": c, "effect": id, "param": "uniform_scale", "value": false})).unwrap();
        assert!(on(&s), "{id}");
        assert_eq!(s.history.undo.len(), steps + 1);
        s.undo();
        assert_eq!(s.project, before, "{id}: one undo takes back both");
    }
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

/// Put the playhead at `part` of the clip's length and select the clip.
fn stand(s: &mut Session, clip: u64, part: f64) {
    let it = s.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1;
    let at = it.start.0 + (it.duration.0 as f64 * part) as i64;
    s.execute("playhead.set", json!({"time": at})).unwrap();
    s.execute("timeline.select", json!({"clips": [clip]})).unwrap();
}

fn effect_index(s: &Session, clip: u64, id: &str) -> usize {
    s.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.effects.iter().position(|e| e.effect == id).unwrap()
}

/// The media times of a parameter's keyframes.
fn key_times(s: &Session, clip: u64, id: &str, param: &str) -> Vec<i64> {
    effect(s, clip, id).param(param).unwrap().keyframes.iter().map(|k| k.time.0).collect()
}

fn key_values(s: &Session, clip: u64, id: &str, param: &str) -> Vec<f64> {
    effect(s, clip, id).param(param).unwrap().keyframes.iter().map(|k| k.value.as_f64().unwrap()).collect()
}

#[test]
fn an_edit_at_the_playhead_that_makes_a_clip_move_turns_its_blur_on() {
    // each writes a second keyframe, at the playhead, into a parameter that has one
    let edits: [(&str, &str, Value, &str, Value); 4] = [
        ("motion", "position", json!([500.0, 300.0]), "graphics.nudgeRight", json!({})),
        ("motion", "position", json!([500.0, 300.0]), "graphics.alignFrame.left", json!({})),
        ("motion", "scale", json!(130.0), "effects.resetParam", json!({"effect": "motion", "param": "scale"})),
        ("motion", "scale", json!(130.0), "effects.reset", json!({})),
    ];
    for (id, param, value, command, args) in edits {
        for off in [false, true] {
            let mut s = demo();
            let c = still_clips(&s, 1)[0];
            if off {
                s.execute("effects.setParam", json!({"clip": c, "effect": id, "param": MOTION_BLUR, "value": false})).unwrap();
            }
            key(&mut s, c, id, param, 0.1, value.clone());
            stand(&mut s, c, 0.6);
            let mut args = args.clone();
            args["clip"] = json!(c);
            args["index"] = json!(effect_index(&s, c, id));
            let (steps, before) = (s.history.undo.len(), s.project.clone());
            s.execute(command, args).unwrap();
            assert!(effect(&s, c, id).moves(), "premise: {command} makes the clip move");
            // Reset takes the choice back with the rest, so the clip is like one nobody touched
            let want = if off && command != "effects.reset" { (Some(false), None) } else { (Some(true), Some(180.0)) };
            assert_eq!(blur(&s, c), want, "{command}, switched off by hand: {off}");
            assert_eq!(s.history.undo.len(), steps + 1, "{command}");
            s.undo();
            assert_eq!(s.project, before, "{command}");
        }
    }
    // Transform, with its own switch
    for command in ["effects.resetParam", "effects.reset"] {
        let mut s = demo();
        let c = still_clips(&s, 1)[0];
        s.execute("effects.apply", json!({"clips": [c], "effect": "transform"})).unwrap();
        key(&mut s, c, "transform", "rotation", 0.1, json!(45.0));
        stand(&mut s, c, 0.6);
        let index = effect_index(&s, c, "transform");
        s.execute(command, json!({"clip": c, "index": index, "effect": "transform", "param": "rotation"})).unwrap();
        assert_eq!(transform_shutter(&s, c), (true, 180.0), "{command}");
    }
}

#[test]
fn a_drag_is_judged_by_the_clip_as_it_was_before_it() {
    for by_keyframe in [false, true] {
        let drag = |s: &mut Session, c: u64, values: &[f64]| {
            let media = key_times(s, c, "motion", "scale")[1];
            let it = s.active_sequence().unwrap().find_item(ClipId(c)).unwrap().1;
            let at = it.start.0 + it.duration.0 / 2;
            for (i, v) in values.iter().enumerate() {
                let (command, p) = if by_keyframe { ("effects.setKeyframe", json!({"mediaTime": media})) } else { ("effects.setParam", json!({"time": at})) };
                let mut p = p;
                for (k, v) in [("clip", json!(c)), ("effect", json!("motion")), ("param", json!("scale")), ("value", json!(v))] {
                    p[k] = v;
                }
                (p["merge"], p["begin"]) = (json!(true), json!(i == 0));
                s.execute(command, p).unwrap();
            }
        };
        let clip = |second: f64| {
            let mut s = demo();
            let c = still_clips(&s, 1)[0];
            set(&mut s, "timeline.motionBlurOnKeyframes", json!(false));
            key(&mut s, c, "motion", "scale", 0.1, json!(100.0));
            key(&mut s, c, "motion", "scale", 0.5, json!(second));
            set(&mut s, "timeline.motionBlurOnKeyframes", json!(true));
            (s, c)
        };
        // a clip that moves already keeps what it has, also where the drag passes the other keyframe's value
        let (mut s, c) = clip(120.0);
        let steps = s.history.undo.len();
        drag(&mut s, c, &[110.0, 100.0, 90.0]);
        assert_eq!(key_values(&s, c, "motion", "scale"), [100.0, 90.0], "premise");
        assert_eq!(blur(&s, c), (None, None), "by keyframe: {by_keyframe}");
        assert_eq!(s.history.undo.len(), steps + 1);
        // there and back leaves a still clip as it was
        let (mut s, c) = clip(100.0);
        let (steps, before) = (s.history.undo.len(), s.project.clone());
        drag(&mut s, c, &[100.5, 109.0]);
        assert_eq!(blur(&s, c), (Some(true), Some(180.0)), "premise: it moves on the way");
        s.undo();
        drag(&mut s, c, &[109.0, 100.0]);
        assert_eq!(blur(&s, c), (None, None), "by keyframe: {by_keyframe}");
        assert_eq!(s.project, before);
        assert_eq!(s.history.undo.len(), steps + 1);
        // and out again it blurs
        drag(&mut s, c, &[109.0, 100.0, 95.0]);
        assert_eq!(blur(&s, c), (Some(true), Some(180.0)));
    }
}

#[test]
fn a_drag_back_never_takes_back_a_blur_set_by_hand_in_it() {
    let mut s = demo();
    let c = still_clips(&s, 1)[0];
    key(&mut s, c, "motion", "scale", 0.1, json!(100.0));
    key(&mut s, c, "motion", "scale", 0.5, json!(100.0));
    let it = s.active_sequence().unwrap().find_item(ClipId(c)).unwrap().1;
    let at = it.start.0 + it.duration.0 / 2;
    // one gesture over several parameters
    let step = |s: &mut Session, param: &str, value: Value| {
        s.execute("effects.setParam", json!({"clip": c, "effect": "motion", "param": param, "value": value, "time": at, "merge": "g"})).unwrap();
    };
    step(&mut s, "scale", json!(120.0));
    step(&mut s, SHUTTER_ANGLE, json!(90.0));
    step(&mut s, "scale", json!(100.0));
    assert_eq!(blur(&s, c), (None, Some(90.0)), "the angle was set by hand, the switch was not");
    s.undo();
    step(&mut s, "scale", json!(120.0));
    step(&mut s, MOTION_BLUR, json!(true));
    step(&mut s, "scale", json!(100.0));
    assert_eq!(blur(&s, c).0, Some(true));
}

#[test]
fn held_keyframes_are_no_move_until_they_are_held_no_more() {
    let hold = |s: &mut Session, c: u64| {
        let it = s.active_sequence().unwrap().find_item(ClipId(c)).unwrap().1;
        let (a, b) = (it.start.0 + it.duration.0 / 10, it.start.0 + it.duration.0 / 2);
        for (at, value) in [(a, 100.0), (b, 130.0)] {
            let p = json!({"clip": c, "effect": "motion", "param": "scale", "value": value, "time": at, "keyframe": true, "interp": "hold"});
            s.execute("effects.setParam", p).unwrap();
        }
    };
    let mut s = demo();
    let ids = still_clips(&s, 3);
    for &c in &ids {
        hold(&mut s, c);
        assert_eq!(blur(&s, c), (None, None), "a jump is no move");
    }
    // one keyframe, a list of them, and a held one deleted from in front of a moving one
    let times = key_times(&s, ids[0], "motion", "scale");
    let p = json!({"clip": ids[0], "effect": "motion", "param": "scale", "mediaTime": times[0], "interpolation": "linear"});
    s.execute("effects.setInterpolation", p).unwrap();
    assert_eq!(blur(&s, ids[0]).0, Some(true));
    let reference = |s: &Session, c: u64, i: usize| json!({"clip": c, "effect": effect_index(s, c, "motion"), "param": "scale", "time": key_times(s, c, "motion", "scale")[i]});
    let steps = s.history.undo.len();
    let list = json!({"keyframes": [reference(&s, ids[1], 0), reference(&s, ids[1], 1)], "interpolation": "bezier"});
    s.execute("effects.setInterpolation", list).unwrap();
    assert_eq!(blur(&s, ids[1]).0, Some(true));
    assert_eq!(s.history.undo.len(), steps + 1);
    let c = ids[2];
    key(&mut s, c, "motion", "scale", 0.05, json!(100.0));
    assert_eq!(blur(&s, c), (None, None), "premise: 100, 100 held, 130");
    let held = reference(&s, c, 1);
    s.execute("effects.deleteKeyframes", json!({"keyframes": [held]})).unwrap();
    assert_eq!(blur(&s, c).0, Some(true));
}

#[test]
fn moving_a_list_of_keyframes_can_make_a_clip_move() {
    // 100 held, then 130 going nowhere: with the held one moved behind it, 130 goes to 100
    let mut s = demo();
    let c = still_clips(&s, 1)[0];
    key(&mut s, c, "motion", "scale", 0.1, json!(100.0));
    let first = key_times(&s, c, "motion", "scale")[0];
    s.execute("effects.setInterpolation", json!({"clip": c, "effect": "motion", "param": "scale", "mediaTime": first, "interpolation": "hold"})).unwrap();
    key(&mut s, c, "motion", "scale", 0.3, json!(130.0));
    assert_eq!(blur(&s, c), (None, None), "premise: a jump");
    let far = s.active_sequence().unwrap().find_item(ClipId(c)).unwrap().1.duration.0 / 2;
    let held = json!({"clip": c, "effect": effect_index(&s, c, "motion"), "param": "scale", "time": first});
    s.execute("effects.moveKeyframes", json!({"keyframes": [held], "delta": far})).unwrap();
    assert_eq!(key_values(&s, c, "motion", "scale"), [130.0, 100.0], "premise");
    assert_eq!(blur(&s, c).0, Some(true));
}

#[test]
fn the_command_refuses_clips_that_name_none() {
    const CMD: &str = "clip.motionBlurOn";
    let (mut s, ids) = moving_clips();
    s.execute("timeline.select", json!({"clips": [ids[0]]})).unwrap();
    let before = s.project.clone();
    for clips in [json!([]), json!([ids[0].to_string()]), json!(ids[0]), json!([ids[0], 999_999_999u64])] {
        assert!(s.execute(CMD, json!({"clips": clips})).is_err(), "{clips}");
        assert_eq!(s.project, before, "{clips}");
    }
    assert_eq!(s.execute(CMD, json!({"clips": [ids[0], ids[0]]})).unwrap(), json!({"clips": 1, "unchanged": 0}), "one clip named twice");
}

#[test]
fn a_shutter_angle_set_by_hand_stays_also_at_the_default() {
    let (mut s, ids) = moving_clips();
    set(&mut s, "timeline.motionBlurAngle", json!(90.0));
    for angle in [180.0, 181.0] {
        let c = ids[0];
        s.execute("effects.setParam", json!({"clip": c, "effect": "motion", "param": SHUTTER_ANGLE, "value": angle})).unwrap();
        s.execute("effects.setParam", json!({"clip": c, "effect": "motion", "param": MOTION_BLUR, "value": false})).unwrap();
        s.execute("clip.motionBlurOn", json!({"clips": [c]})).unwrap();
        assert_eq!(blur(&s, c), (Some(true), Some(angle)));
    }
}

#[test]
fn an_angle_given_to_the_command_goes_into_every_clip_it_switches_on() {
    const CMD: &str = "clip.motionBlurOn";
    let (mut s, ids) = moving_clips();
    s.execute("effects.setParam", json!({"clip": ids[0], "effect": "motion", "param": SHUTTER_ANGLE, "value": 45.0})).unwrap();
    let before = s.project.clone();
    for angle in [json!("90"), json!(null), json!(true)] {
        assert!(s.execute(CMD, json!({"clips": [ids[0]], "angle": angle})).is_err(), "{angle}");
        assert_eq!(s.project, before);
    }
    s.execute(CMD, json!({"clips": [ids[0]], "angle": 270})).unwrap();
    assert_eq!(blur(&s, ids[0]), (Some(true), Some(270.0)));
    // one that is on already keeps its own
    assert_eq!(s.execute(CMD, json!({"clips": [ids[0]], "angle": 20.0})).unwrap(), json!({"clips": 0, "unchanged": 1}));
    assert_eq!(blur(&s, ids[0]), (Some(true), Some(270.0)));
}

#[test]
fn a_keyframe_can_be_added_to_the_shutter_angle_before_it_is_stored() {
    let mut s = demo();
    let c = still_clips(&s, 1)[0];
    for (value, want) in [(None, 180.0), (Some(90.0), 90.0)] {
        s.execute("effects.setParam", json!({"clip": c, "effect": "motion", "param": MOTION_BLUR, "value": true})).unwrap();
        assert_eq!(blur(&s, c), (Some(true), None), "premise");
        let mut p = json!({"clip": c, "effect": "motion", "param": SHUTTER_ANGLE});
        if let Some(v) = value {
            p["value"] = json!(v);
        }
        assert_eq!(s.execute("effects.addKeyframe", p).unwrap()["added"], json!(true));
        assert_eq!(key_values(&s, c, "motion", SHUTTER_ANGLE), [want]);
        s.undo();
    }
    // a switch is no parameter with keyframes
    s.execute("effects.resetParam", json!({"clip": c, "effect": "motion", "param": MOTION_BLUR})).unwrap();
    assert!(s.execute("effects.addKeyframe", json!({"clip": c, "effect": "motion", "param": MOTION_BLUR})).is_err());
}

#[test]
fn resetting_an_animated_shutter_angle_keeps_its_keyframes() {
    for command in ["effects.resetParam", "effects.reset"] {
        let mut s = demo();
        let c = still_clips(&s, 1)[0];
        key(&mut s, c, "motion", SHUTTER_ANGLE, 0.1, json!(90.0));
        key(&mut s, c, "motion", SHUTTER_ANGLE, 0.9, json!(270.0));
        stand(&mut s, c, 0.5);
        let index = effect_index(&s, c, "motion");
        s.execute(command, json!({"clip": c, "index": index, "effect": "motion", "param": SHUTTER_ANGLE})).unwrap();
        assert_eq!(key_values(&s, c, "motion", SHUTTER_ANGLE), [90.0, 180.0, 270.0], "{command}");
    }
}

/// A clip with a still Transform, and the preset "Turn" with a moving one whose shutter is off, with its own shutter
/// angle where `angle` is one. The setting is on.
fn turn_preset(angle: Option<f64>) -> (Session, u64) {
    let mut s = demo();
    let ids = still_clips(&s, 2);
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(false));
    s.execute("effects.apply", json!({"clips": ids, "effect": "transform"})).unwrap();
    key(&mut s, ids[0], "transform", "rotation", 0.1, json!(0.0));
    key(&mut s, ids[0], "transform", "rotation", 0.5, json!(45.0));
    if let Some(angle) = angle {
        set_transform(&mut s, ids[0], SHUTTER_ANGLE, json!(angle));
    }
    let index = effect_index(&s, ids[0], "transform");
    s.execute("presets.save", json!({"clip": ids[0], "effects": [index], "name": "Turn"})).unwrap();
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(true));
    (s, ids[1])
}

fn set_transform(s: &mut Session, clip: u64, param: &str, value: Value) {
    s.execute("effects.setParam", json!({"clip": clip, "effect": "transform", "param": param, "value": value})).unwrap();
}

/// Apply "Turn" to the clip's Transform, and return its shutter then.
fn turn(s: &mut Session, clip: u64) -> (bool, f64) {
    let index = effect_index(s, clip, "transform");
    s.execute("presets.applyEffect", json!({"preset": "Turn", "clip": clip, "index": index})).unwrap();
    assert!(effect(s, clip, "transform").moves(), "premise");
    transform_shutter(s, clip)
}

#[test]
fn a_preset_applied_to_one_effect_turns_its_shutter_on() {
    let (mut s, c) = turn_preset(None);
    assert_eq!(turn(&mut s, c), (true, 180.0));
}

#[test]
fn a_preset_applied_to_one_effect_leaves_a_shutter_off_that_was_switched_off_by_hand() {
    let (mut s, c) = turn_preset(None);
    set_transform(&mut s, c, "shutter_override", json!(false));
    assert!(!turn(&mut s, c).0);
}

#[test]
fn a_preset_applied_again_leaves_the_shutter_on_with_its_angle() {
    let (mut s, c) = turn_preset(None);
    assert_eq!(turn(&mut s, c), (true, 180.0));
    assert_eq!(turn(&mut s, c), (true, 180.0));
    set_transform(&mut s, c, SHUTTER_ANGLE, json!(90.0));
    assert_eq!(turn(&mut s, c), (true, 90.0), "an angle set by hand");
    set_transform(&mut s, c, "shutter_override", json!(false));
    assert!(!turn(&mut s, c).0, "switched off by hand since");
}

#[test]
fn a_preset_applied_to_a_still_transform_with_its_shutter_on_keeps_the_angle() {
    let (mut s, c) = turn_preset(None);
    set_transform(&mut s, c, "shutter_override", json!(true));
    set_transform(&mut s, c, SHUTTER_ANGLE, json!(90.0));
    assert_eq!(turn(&mut s, c), (true, 90.0));
}

#[test]
fn a_preset_with_its_own_shutter_angle_brings_it_to_a_shutter_that_is_on() {
    let (mut s, c) = turn_preset(Some(270.0));
    assert_eq!(turn(&mut s, c), (true, 270.0));
    set_transform(&mut s, c, SHUTTER_ANGLE, json!(90.0));
    assert_eq!(turn(&mut s, c), (true, 270.0));
}

#[test]
fn a_preset_applied_to_a_transform_that_moved_without_blur_leaves_it_off() {
    let (mut s, c) = turn_preset(None);
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(false));
    assert!(!turn(&mut s, c).0, "the setting is off");
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(true));
    assert!(!turn(&mut s, c).0, "it moved before");
}

#[test]
fn a_preset_whose_shutter_was_switched_off_by_hand_switches_it_off() {
    let (mut s, c) = turn_preset(None);
    assert!(turn(&mut s, c).0);
    let preset = s.presets.user.iter_mut().find(|p| p.name == "Turn").unwrap();
    let note = filmcraft_project::Param::new(filmcraft_project::ParamValue::Bool(true));
    preset.effects[0].params.insert(filmcraft_project::effect::SHUTTER_OFF_BY_HAND.into(), note);
    assert!(!turn(&mut s, c).0);
}

#[test]
fn a_preset_takes_the_shutter_as_it_has_it_while_the_setting_is_off() {
    let (mut s, c) = turn_preset(None);
    assert!(turn(&mut s, c).0);
    set(&mut s, "timeline.motionBlurOnKeyframes", json!(false));
    assert!(!turn(&mut s, c).0);
}

/// Two keyframes of `param` at a third and two thirds of the clip, the playhead on the second one, and their media times.
fn two_keys(s: &mut Session, c: u64, param: &str, values: [Value; 2]) -> [i64; 2] {
    for (part, value) in [1.0, 2.0].into_iter().zip(values) {
        let it = s.active_sequence().unwrap().find_item(ClipId(c)).unwrap().1;
        let at = s.sequence_rate().snap(it.start + filmcraft_time::Tick((it.duration.0 as f64 * part / 3.0) as i64));
        s.set_playhead(at);
        s.execute("effects.setParam", json!({"clip": c, "effect": "motion", "param": param, "value": value, "time": at.0, "keyframe": true})).unwrap();
    }
    let times = effect(s, c, "motion").param(param).unwrap().key_times();
    [times[0].0, times[1].0]
}

/// One edit of the clip `c`, as `(command, parameters)`, that makes it move; the function prepares the clip, still.
type Begins = fn(&mut Session, u64) -> (&'static str, Value);

/// Every command that writes keyframes of Motion, each as the edit with which a still clip begins to move.
const WRITERS: [(&str, Begins); 24] = [
    ("a value on the playhead's keyframe", |s, c| {
        two_keys(s, c, "scale", [json!(100.0), json!(100.0)]);
        ("effects.setParam", json!({"clip": c, "effect": "motion", "param": "scale", "value": 130.0}))
    }),
    ("a value on a keyframe beside the playhead's frame", |s, c| {
        let [_, b] = two_keys(s, c, "scale", [json!(100.0), json!(100.0)]);
        let beside = json!({"clip": c, "effect": "motion", "param": "scale", "mediaTime": b, "to": b - s.sequence_rate().frame_duration().0 / 5});
        s.execute("effects.moveKeyframe", beside).unwrap();
        ("effects.setParam", json!({"clip": c, "effect": "motion", "param": "scale", "value": 130.0}))
    }),
    ("a new keyframe with a value", |s, c| {
        two_keys(s, c, "scale", [json!(100.0), json!(100.0)]);
        let at = s.playhead() + s.sequence_rate().frame_duration();
        ("effects.setParam", json!({"clip": c, "effect": "motion", "param": "scale", "value": 130.0, "keyframe": true, "time": at.0}))
    }),
    ("X alone", |s, c| {
        two_keys(s, c, "position", [json!([10.0, 20.0]), json!([10.0, 20.0])]);
        ("effects.setParam", json!({"clip": c, "effect": "motion", "param": "position.x", "value": 90.0}))
    }),
    ("Y alone of a separated point", |s, c| {
        two_keys(s, c, "position", [json!([10.0, 20.0]), json!([10.0, 20.0])]);
        let first = effect(s, c, "motion").param("position").unwrap().keyframes[0].time.0;
        for value in [11.0, 10.0] {
            let p = json!({"clip": c, "effect": "motion", "param": "position.x", "mediaTime": first, "value": value, "merge": true});
            s.execute("effects.setKeyframe", p).unwrap();
        }
        ("effects.setParam", json!({"clip": c, "effect": "motion", "param": "position.y", "value": 90.0}))
    }),
    ("the keyframe button, with a value", |s, c| {
        two_keys(s, c, "scale", [json!(100.0), json!(100.0)]);
        s.set_playhead(s.playhead() + s.sequence_rate().frame_duration());
        ("effects.addKeyframe", json!({"clip": c, "effect": "motion", "param": "scale", "value": 130.0}))
    }),
    ("the keyframe button, that removes a held keyframe", |s, c| {
        held_before_another(s, c);
        ("effects.addKeyframe", json!({"clip": c, "effect": "motion", "param": "scale"}))
    }),
    ("a keyframe deleted", |s, c| {
        let [_, b] = held_before_another(s, c);
        ("effects.deleteKeyframe", json!({"clip": c, "effect": "motion", "param": "scale", "mediaTime": b}))
    }),
    ("a list of keyframes deleted", |s, c| {
        let [_, b] = held_before_another(s, c);
        ("effects.deleteKeyframes", json!({"keyframes": [named(s, c, "scale", b)]}))
    }),
    ("a keyframe's value", |s, c| {
        let [a, _] = two_keys(s, c, "rotation", [json!(0.0), json!(0.0)]);
        ("effects.setKeyframe", json!({"clip": c, "effect": "motion", "param": "rotation", "mediaTime": a, "value": 20.0}))
    }),
    ("X of a keyframe", |s, c| {
        let [a, _] = two_keys(s, c, "position", [json!([10.0, 20.0]), json!([10.0, 20.0])]);
        ("effects.setKeyframe", json!({"clip": c, "effect": "motion", "param": "position.x", "mediaTime": a, "value": 90.0}))
    }),
    ("a limb pulled up between equal values", |s, c| limb(s, c, "scale", "out", "keep")),
    ("a limb pulled up on its own", |s, c| limb(s, c, "scale", "in", "split")),
    ("limbs put back in one line", |s, c| limb(s, c, "scale", "out", "join")),
    ("a limb of Y", |s, c| limb(s, c, "position.y", "out", "keep")),
    ("a keyframe moved", |s, c| {
        let [a, b] = held_before_another(s, c);
        ("effects.moveKeyframe", json!({"clip": c, "effect": "motion", "param": "scale", "mediaTime": b, "to": a - (b - a) / 2}))
    }),
    ("a list of keyframes moved", |s, c| {
        let [a, b] = held_before_another(s, c);
        let keys = json!([named(s, c, "scale", b)]);
        ("effects.moveKeyframes", json!({"keyframes": keys, "delta": (a - b) / 2 * 3}))
    }),
    ("a list of keyframes copied", |s, c| {
        let [a, b] = held_before_another(s, c);
        ("effects.moveKeyframes", json!({"keyframes": [named(s, c, "scale", a)], "delta": (b - a) / 4 * 5, "copy": true}))
    }),
    ("the kind of a held keyframe", |s, c| {
        let [a, _] = held(s, c);
        ("effects.setInterpolation", json!({"clip": c, "effect": "motion", "param": "scale", "mediaTime": a, "interpolation": "bezier"}))
    }),
    ("the kind of a list of held keyframes", |s, c| {
        let [a, _] = held(s, c);
        ("effects.setInterpolation", json!({"keyframes": [named(s, c, "scale", a)], "interpolation": "bezier"}))
    }),
    ("a parameter reset", |s, c| {
        two_keys(s, c, "scale", [json!(130.0), json!(130.0)]);
        ("effects.resetParam", json!({"clip": c, "effect": "motion", "param": "scale"}))
    }),
    ("an effect reset", |s, c| {
        two_keys(s, c, "scale", [json!(130.0), json!(130.0)]);
        let index = effect_index(s, c, "motion");
        ("effects.reset", json!({"clip": c, "index": index}))
    }),
    ("a nudge", |s, c| {
        two_keys(s, c, "position", [json!([10.0, 20.0]), json!([10.0, 20.0])]);
        s.execute("timeline.select", json!({"clips": [c]})).unwrap();
        ("graphics.nudgeRight5", json!({}))
    }),
    ("an alignment", |s, c| {
        two_keys(s, c, "position", [json!([10.0, 20.0]), json!([10.0, 20.0])]);
        s.execute("timeline.select", json!({"clips": [c]})).unwrap();
        ("graphics.alignFrame.left", json!({}))
    }),
];

fn named(s: &Session, c: u64, param: &str, time: i64) -> Value {
    json!({"clip": c, "effect": effect_index(s, c, "motion"), "param": param, "time": time})
}

/// Two keyframes of Scale with different values, the first one held: a jump, no move.
fn held(s: &mut Session, c: u64) -> [i64; 2] {
    let keys = two_keys(s, c, "scale", [json!(100.0), json!(100.0)]);
    s.execute("effects.setInterpolation", json!({"clip": c, "effect": "motion", "param": "scale", "mediaTime": keys[0], "interpolation": "hold"})).unwrap();
    s.execute("effects.setKeyframe", json!({"clip": c, "effect": "motion", "param": "scale", "mediaTime": keys[1], "value": 130.0})).unwrap();
    keys
}

/// Two keyframes of one value, the second one held and followed by one of another value: a jump, no move, until
/// nothing is held between the two values. The playhead stands on the held one.
fn held_before_another(s: &mut Session, c: u64) -> [i64; 2] {
    let [a, b] = two_keys(s, c, "scale", [json!(100.0), json!(100.0)]);
    s.execute("effects.setInterpolation", json!({"clip": c, "effect": "motion", "param": "scale", "mediaTime": b, "interpolation": "hold"})).unwrap();
    let later = s.playhead() + filmcraft_time::Tick((b - a) / 2);
    s.execute("effects.setParam", json!({"clip": c, "effect": "motion", "param": "scale", "value": 130.0, "time": later.0, "keyframe": true})).unwrap();
    [a, b]
}

/// A steep limb of the first or, going in, of the second of two equal keyframes.
fn limb(s: &mut Session, c: u64, param: &str, side: &str, mode: &str) -> (&'static str, Value) {
    let equal = if param == "scale" { json!(100.0) } else { json!([10.0, 20.0]) };
    let keys = two_keys(s, c, param.split('.').next().unwrap(), [equal.clone(), equal]);
    for t in keys {
        s.execute("effects.setInterpolation", json!({"clip": c, "effect": "motion", "param": param, "mediaTime": t, "interpolation": "bezier"})).unwrap();
    }
    let at = keys[usize::from(side == "in")];
    let handle = json!({"side": side, "length": (keys[1] - keys[0]) / 3, "slope": 40.0, "mode": mode});
    ("effects.setKeyframe", json!({"clip": c, "effect": "motion", "param": param, "mediaTime": at, "handle": handle}))
}

#[test]
fn every_command_that_writes_keyframes_turns_the_blur_on_when_it_begins_a_move() {
    for (what, prepare) in WRITERS {
        for on in [true, false] {
            let mut s = demo();
            set(&mut s, "timeline.motionBlurOnKeyframes", json!(on));
            let c = still_clips(&s, 1)[0];
            let (command, p) = prepare(&mut s, c);
            assert!(!effect(&s, c, "motion").moves(), "{what}: still before");
            assert_eq!(blur(&s, c), (None, None), "{what}: no blur before");
            let (steps, before) = (s.history.undo.len(), s.project.clone());
            s.execute(command, p).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(effect(&s, c, "motion").moves(), "{what}: moves after");
            assert_eq!(blur(&s, c), if on { (Some(true), Some(180.0)) } else { (None, None) }, "{what}, with the setting {on}");
            assert_eq!(s.history.undo.len(), steps + 1, "{what}: one step");
            s.undo();
            assert_eq!(s.project, before, "{what}: one undo takes both back");
        }
    }
}

/// X jumps while Y stands, its limbs flat or none: linked, the point jumps at the same time. Linking begins no move, so
/// the blur stays off.
#[test]
fn linking_x_and_y_keeps_a_jump_a_jump() {
    for (hold, other, kind) in [("position.x", "position.y", "linear"), ("position.y", "position.x", "linear"), ("position.x", "position.y", "bezier")] {
        let mut s = demo();
        let c = still_clips(&s, 1)[0];
        let keys = two_keys(&mut s, c, "position", [json!([10.0, 20.0]), json!([10.0, 20.0])]);
        for t in keys {
            s.execute("effects.setInterpolation", json!({"clip": c, "effect": "motion", "param": hold, "mediaTime": t, "interpolation": "hold"})).unwrap();
        }
        s.execute("effects.setKeyframe", json!({"clip": c, "effect": "motion", "param": hold, "mediaTime": keys[1], "value": 90.0})).unwrap();
        for t in keys {
            s.execute("effects.setInterpolation", json!({"clip": c, "effect": "motion", "param": other, "mediaTime": t, "interpolation": kind})).unwrap();
        }
        let jumps = |s: &Session| effect(s, c, "motion").jumps().map(|t| t.0).collect::<Vec<_>>();
        assert_eq!((effect(&s, c, "motion").moves(), jumps(&s)), (false, vec![keys[1]]), "{hold}: a jump");
        s.execute("effects.linkCoordinates", json!({"clip": c, "effect": "motion", "param": "position"})).unwrap();
        assert_eq!((effect(&s, c, "motion").moves(), jumps(&s)), (false, vec![keys[1]]), "{hold}, the other one {kind}");
        assert_eq!(blur(&s, c), (None, None));
    }
}
