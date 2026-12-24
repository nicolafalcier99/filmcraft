//! Atomic edits of keys across effect/mask parameters: movement, where the common timeline delta
//! keeps relative timing intact, including at the clip boundaries, and interpolation. Selection
//! itself is a UI concern.
use std::collections::{BTreeMap, BTreeSet, HashSet};

use filmcraft_project::{Axis, ClipId, EffectInstance, Keyframe, Param, Sequence, TrackItem};
use filmcraft_time::Tick;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Result, Session, commands::bad, motion_blur};

const COMMAND: &str = "effects.moveKeyframes";
pub(crate) const MAX_KEYS: usize = 4096;

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub(crate) struct Key {
    pub clip: u64,
    pub effect: usize,
    pub param: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<usize>,
    pub time: Tick,
}

pub(crate) type Lane = (u64, usize, Option<usize>, String);

pub(crate) fn edit_lane(sequence: &mut Sequence, lane: &Lane, command: &str, edit: impl FnOnce(&mut Param) -> Result<()>) -> Result<()> {
    let (_, it) = sequence.find_item_mut(ClipId(lane.0)).ok_or_else(|| bad(command, "clip does not exist"))?;
    let effect = it.effects.get_mut(lane.1).ok_or_else(|| bad(command, "effect does not exist"))?;
    crate::param_target::edit(effect, lane.2, &lane.3, edit).ok_or_else(|| bad(command, "parameter does not exist"))?
}

/// The lane of the point that `lane` is one coordinate of: `position` for `position.x`.
fn point_lane(effect: &EffectInstance, lane: &Lane) -> Option<Lane> {
    let point = crate::param_target::base(effect, &lane.3);
    (lane.2.is_none() && point != lane.3).then(|| (lane.0, lane.1, lane.2, point.to_owned()))
}

/// The keyframes `key` names, with the lanes they are in. A point whose X and Y have their own keyframes has one or two
/// at a time. The keyframe of X or Y alone is left out where `listed` names the point's own one at that time too: that
/// one is changed with the point, and a second change to a coordinate could give X and Y their own keyframes.
pub(crate) fn found(it: &TrackItem, key: &Key, listed: &HashSet<Key>, command: &str) -> Result<Vec<(Lane, Keyframe)>> {
    let effect = it.effects.get(key.effect).ok_or_else(|| bad(command, "effect does not exist"))?;
    let param = crate::param_target::read(effect, key.mask, &key.param).ok_or_else(|| bad(command, "parameter does not exist"))?;
    let lane = |id: String| (key.clip, key.effect, key.mask, id);
    let at = |param: &Param| param.keyframes.iter().find(|k| k.time == key.time).cloned();
    let keys: Vec<_> = match param.lanes() {
        [x, y] => [(x, Axis::X), (y, Axis::Y)].into_iter().filter_map(|(p, axis)| Some((lane(format!("{}.{}", key.param, axis.id())), at(p)?))).collect(),
        _ => at(&param).map(|k| (lane(key.param.clone()), k)).into_iter().collect(),
    };
    if keys.is_empty() {
        return Err(bad(command, "keyframe does not exist"));
    }
    let point = point_lane(effect, &lane(key.param.clone())).map(|(clip, effect, mask, param)| Key { clip, effect, param, mask, time: key.time });
    Ok(if point.is_some_and(|point| listed.contains(&point)) { Vec::new() } else { keys })
}

/// The times to change in every lane that `keys` name.
pub(crate) fn lanes_of(sequence: &Sequence, keys: &[Key], command: &str) -> Result<BTreeMap<Lane, Vec<Tick>>> {
    let listed: HashSet<Key> = keys.iter().cloned().collect();
    let mut lanes: BTreeMap<Lane, Vec<Tick>> = BTreeMap::new();
    for key in keys {
        let (_, it) = sequence.find_item(ClipId(key.clip)).ok_or_else(|| bad(command, "clip does not exist"))?;
        for (lane, k) in found(it, key, &listed, command)? {
            lanes.entry(lane).or_default().push(k.time);
        }
    }
    Ok(lanes)
}

/// Run `change` on `sequence`, and switch the motion blur on in each of `clips` that it makes move.
pub(crate) fn blur_new_moves<R>(
    sequence: &mut Sequence,
    clips: impl IntoIterator<Item = u64>,
    angle: Option<f64>,
    change: impl FnOnce(&mut Sequence) -> Result<R>,
) -> Result<R> {
    let clips: BTreeSet<ClipId> = clips.into_iter().map(ClipId).collect();
    let before: Vec<(ClipId, Vec<bool>)> = clips.into_iter().filter_map(|c| Some((c, motion_blur::moving(sequence.find_item(c)?.1)))).collect();
    let done = change(sequence)?;
    for (clip, moved) in &before {
        if let Some((_, it)) = sequence.find_item_mut(*clip) {
            motion_blur::switch_on_new_moves(it, moved, angle);
        }
    }
    Ok(done)
}

/// Gives the keyframe `key` names its new `value`, held to the range of its parameter. The value it has is let through as
/// it is: an imported timeline can carry one outside the range.
fn set_value(it: &TrackItem, key: &Key, named: &mut [(Lane, Keyframe)], value: &Value) -> Result<()> {
    let [(_, k)] = named else { return Err(bad(COMMAND, "a point whose X and Y have their own keyframes takes no one value")) };
    let value = crate::commands::json_to_param(&k.value, value).ok_or_else(|| bad(COMMAND, "value has the wrong type"))?;
    let range = it.effects.get(key.effect).and_then(|e| crate::param_target::def(e, key.mask, &key.param)).and_then(filmcraft_project::ParamDef::range);
    if let (Some((min, max)), filmcraft_project::ParamValue::Float(x)) = (range, &value)
        && !(min..=max).contains(x)
        && value != k.value
    {
        return Err(bad(COMMAND, format!("`{}` must be between {min} and {max}, got {x}", key.param)));
    }
    k.value = value;
    Ok(())
}

fn direction(it: &TrackItem) -> f64 {
    it.speed.abs() * if it.reverse { -1.0 } else { 1.0 }
}

pub(crate) fn move_many(s: &mut Session, p: &Value) -> Result<Value> {
    let raw = p.get("keyframes").and_then(Value::as_array).ok_or_else(|| bad(COMMAND, "need keyframes"))?;
    if raw.is_empty() || raw.len() > MAX_KEYS {
        return Err(bad(COMMAND, "keyframe count must be between 1 and 4096"));
    }
    let requested = p.get("delta").and_then(Value::as_i64).ok_or_else(|| bad(COMMAND, "need an integer timeline delta"))?;
    let copy = p.get("copy").and_then(Value::as_bool).unwrap_or(false);
    let values = match p.get("values") {
        None | Some(Value::Null) => None,
        Some(values) => Some(values.as_array().filter(|v| v.len() == raw.len()).ok_or_else(|| bad(COMMAND, "need one of `values` for each keyframe"))?),
    };
    let mut keys: Vec<Key> = serde_json::from_value(Value::Array(raw.clone())).map_err(|_| bad(COMMAND, "invalid keyframe reference"))?;
    let listed: HashSet<Key> = keys.iter().cloned().collect();
    if listed.len() != keys.len() || keys.iter().any(|key| key.param.len() > 256) {
        return Err(bad(COMMAND, "duplicate or invalid keyframe reference"));
    }
    let mut saved = Vec::with_capacity(keys.len());
    let q = s.active_sequence().ok_or(crate::EngineError::NoSequence)?;
    let rate = q.settings.frame_rate;
    let frame = rate.frame_duration();
    let (mut low, mut high) = (i64::MIN, i64::MAX);
    for (n, key) in keys.iter().enumerate() {
        let (_, it) = q.find_item(ClipId(key.clip)).ok_or_else(|| bad(COMMAND, "clip does not exist"))?;
        let mut named = found(it, key, &listed, COMMAND)?;
        if let Some(value) = values.and_then(|values| values.get(n)) {
            set_value(it, key, &mut named, value)?;
        }
        let speed = direction(it);
        if !speed.is_finite() || speed == 0.0 || it.duration < frame {
            return Err(bad(COMMAND, "clip has no movable keyframe range"));
        }
        // Destinations stay on the frames inside the clip, also when an edge stands between frames
        // (audio edited between frames). A key a trim left outside them can move in or stay, never
        // further out.
        let (first, last) = it.frame_span(rate);
        let (first, b) = (it.moving_source_time_at(first), it.moving_source_time_at(last));
        let da = (first.min(b).min(key.time) - key.time).0 as f64 / speed;
        let db = (first.max(b).max(key.time) - key.time).0 as f64 / speed;
        low = low.max(da.min(db).ceil() as i64);
        high = high.min(da.max(db).floor() as i64);
        saved.push((named, speed));
    }
    if low > high {
        return Err(bad(COMMAND, "keyframes have no common movement range"));
    }
    let delta = requested.clamp(low, high);
    if delta == 0 && values.is_none() {
        return Ok(json!({"delta":0,"keyframes":keys}));
    }
    let mut lanes: BTreeMap<Lane, Vec<(Tick, Keyframe)>> = BTreeMap::new();
    for (key, (named, speed)) in keys.iter_mut().zip(saved) {
        let from = key.time;
        key.time += Tick((delta as f64 * speed).round() as i64);
        for (lane, mut k) in named {
            k.time = key.time;
            lanes.entry(lane).or_default().push((from, k));
        }
    }
    let action = if copy { "Copy Keyframes" } else { "Move Keyframes" };
    let blur_angle = motion_blur::angle_for_new_moves(s);
    s.edit_sequence(action, |sequence, _, _| {
        blur_new_moves(sequence, keys.iter().map(|k| k.clip), blur_angle, |sequence| {
            for (lane, moved) in &lanes {
                // A point's lane is changed before those of its X and Y: what it brought to a place that one of X or Y
                // leaves stays there.
                let effect = sequence.find_item(ClipId(lane.0)).and_then(|(_, it)| it.effects.get(lane.1));
                let point = effect.and_then(|effect| lanes.get(&point_lane(effect, lane)?));
                let brought: HashSet<_> = point.into_iter().flatten().map(|(_, k)| k.time).collect();
                edit_lane(sequence, lane, COMMAND, |param| {
                    let to: HashSet<_> = moved.iter().map(|(_, k)| k.time).collect();
                    if copy {
                        // When copying, keep originals intact and overwrite any colliding keyframes at destination.
                        param.keyframes.retain(|k| !to.contains(&k.time));
                    } else {
                        let from: HashSet<_> = moved.iter().map(|(t, _)| *t).filter(|t| !brought.contains(t)).collect();
                        // Remove all originals before inserting any destination: selected keys can move into
                        // each other's old positions without overwriting a key still waiting to be moved.
                        param.keyframes.retain(|k| !from.contains(&k.time) && !to.contains(&k.time));
                    }
                    param.keyframes.extend(moved.iter().map(|(_, k)| k.clone()));
                    param.keyframes.sort_by_key(|k| k.time);
                    Ok(())
                })?;
            }
            Ok(())
        })
    })?;
    Ok(json!({"delta":delta,"keyframes":keys}))
}

/// `effects.setInterpolation` given a `keyframes` list: every listed key changes in one undo step,
/// so a menu applies to the whole selection (#1916).
pub(crate) fn interpolate_many(s: &mut Session, p: &Value) -> Result<Value> {
    const SET: &str = "effects.setInterpolation";
    let raw = p.get("keyframes").and_then(Value::as_array).ok_or_else(|| bad(SET, "need keyframes"))?;
    if raw.is_empty() || raw.len() > MAX_KEYS {
        return Err(bad(SET, "keyframe count must be between 1 and 4096"));
    }
    let keys: Vec<Key> = serde_json::from_value(Value::Array(raw.clone())).map_err(|_| bad(SET, "invalid keyframe reference"))?;
    let kind = crate::commands::interpolation_p(p);
    let blur_angle = motion_blur::angle_for_new_moves(s);
    s.edit_sequence("Keyframe Interpolation", |sequence, _, _| {
        blur_new_moves(sequence, keys.iter().map(|k| k.clip), blur_angle, |sequence| {
            for (lane, times) in lanes_of(sequence, &keys, SET)? {
                edit_lane(sequence, &lane, SET, |param| {
                    param.interpolate_at(&times, kind);
                    Ok(())
                })?;
            }
            Ok(())
        })
    })?;
    Ok(Value::Null)
}

/// Deletes selected keys across lanes in one edit.
pub(crate) fn delete_many(s: &mut Session, p: &Value) -> Result<Value> {
    const DELETE: &str = "effects.deleteKeyframes";
    let raw = p.get("keyframes").and_then(Value::as_array).ok_or_else(|| bad(DELETE, "need keyframes"))?;
    if raw.is_empty() || raw.len() > MAX_KEYS {
        return Err(bad(DELETE, "keyframe count must be between 1 and 4096"));
    }
    let keys: Vec<Key> = serde_json::from_value(Value::Array(raw.clone())).map_err(|_| bad(DELETE, "invalid keyframe reference"))?;
    let mut unique = HashSet::new();
    if keys.iter().any(|key| key.param.len() > 256 || !unique.insert(key.clone())) {
        return Err(bad(DELETE, "duplicate or invalid keyframe reference"));
    }
    let blur_angle = motion_blur::angle_for_new_moves(s);
    s.edit_sequence("Delete Keyframes", |sequence, _, _| {
        blur_new_moves(sequence, keys.iter().map(|k| k.clip), blur_angle, |sequence| {
            let lanes = lanes_of(sequence, &keys, DELETE)?;
            // a slider whose last keyframe goes stays at its value, as with `effects.deleteKeyframe`
            for (clip, effect, _, param) in lanes.keys().filter(|lane| lane.2.is_none()) {
                if let Some(e) = sequence.find_item_mut(ClipId(*clip)).and_then(|(_, it)| it.effects.get_mut(*effect)) {
                    crate::commands::leave_ultra_key_preset(e, param);
                }
            }
            for (lane, times) in lanes {
                edit_lane(sequence, &lane, DELETE, |param| {
                    for t in times {
                        param.remove_keyframe_at(t);
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })
    })?;
    Ok(json!({"removed": keys.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_project::Interpolation;
    use std::sync::Arc;

    fn fixture() -> (Session, Vec<Value>) {
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let clip = s.active_sequence().unwrap().video_tracks[0].items[0].id;
        let mut keys = Vec::new();
        for (param, seconds) in [("scale", 0.5), ("scale", 1.0), ("rotation", 1.5)] {
            s.execute("playhead.set", json!({"seconds":seconds})).unwrap();
            s.execute("effects.addKeyframe", json!({"clip":clip.0,"effect":"motion","param":param})).unwrap();
            let it = s.active_sequence().unwrap().find_item(clip).unwrap().1;
            let effect = it.effects.iter().position(|e| e.effect == "motion").unwrap();
            keys.push(json!({"clip":clip.0,"effect":effect,"param":param,"time":it.source_time_at(s.playhead()).0}));
        }
        (s, keys)
    }

    fn values(s: &Session, key: &Value) -> Vec<Keyframe> {
        let it = s.active_sequence().unwrap().find_item(ClipId(key["clip"].as_u64().unwrap())).unwrap().1;
        it.effects[key["effect"].as_u64().unwrap() as usize].params[key["param"].as_str().unwrap()].keyframes.clone()
    }

    #[test]
    fn deleting_keys_across_lanes_is_atomic_and_undoable() {
        const DELETE: &str = "effects.deleteKeyframes";
        let (mut session, keys) = fixture();
        let original = session.project.clone();
        let undo = session.history.undo.len();
        let mut missing = keys[2].clone();
        missing["param"] = json!("missing");
        for request in [json!([keys[0], missing]), json!([keys[0], keys[0]]), json!([])] {
            assert!(session.execute(DELETE, json!({"keyframes": request})).is_err());
            assert!(Arc::ptr_eq(&session.project, &original));
            assert_eq!(session.history.undo.len(), undo);
        }
        session.execute(DELETE, json!({"keyframes": [keys[0], keys[2]]})).unwrap();
        assert_eq!(values(&session, &keys[0]).len(), 1);
        assert!(values(&session, &keys[2]).is_empty());
        assert_eq!(session.history.undo.len(), undo + 1);
        session.undo();
        assert_eq!(serde_json::to_value(&session.project).unwrap(), serde_json::to_value(original).unwrap());
    }

    #[test]
    fn movement_across_lanes_is_atomic_and_one_undo_step() {
        let (mut s, keys) = fixture();
        let project = s.project.clone();
        let before = values(&s, &keys[0]);
        let undo = s.history.undo.len();
        // Scale's first key moves into the second one's old position. Both must survive.
        let delta = before[1].time - before[0].time;
        let result = s.execute(COMMAND, json!({"keyframes":keys,"delta":delta.0})).unwrap();
        let after = values(&s, &keys[0]);
        assert_eq!(after.len(), 2);
        for (old, new) in before.iter().zip(&after) {
            assert_eq!(new.time, old.time + delta);
            assert_eq!(serde_json::to_value(&new.value).unwrap(), serde_json::to_value(&old.value).unwrap());
            assert_eq!(new.interp, old.interp);
            assert_eq!(new.in_influence, old.in_influence);
            assert_eq!(new.out_influence, old.out_influence);
        }
        assert_eq!(result["keyframes"][2]["time"].as_i64().unwrap(), keys[2]["time"].as_i64().unwrap() + delta.0);
        assert_eq!(s.history.undo.len(), undo + 1);
        let moved = serde_json::to_value(&s.project).unwrap();
        s.undo();
        assert_eq!(serde_json::to_value(&s.project).unwrap(), serde_json::to_value(project).unwrap());
        s.redo();
        assert_eq!(serde_json::to_value(&s.project).unwrap(), moved);
    }

    /// `values` gives each keyframe a new value in the same undo step, also with no step in time; the request is refused
    /// whole when one value is missing, of another kind or outside its range.
    #[test]
    fn a_move_can_give_each_key_a_new_value() {
        let (mut s, keys) = fixture();
        let undo = s.history.undo.len();
        let project = s.project.clone();
        for values in [json!([150.0, 80.0]), json!([150.0, "x", 10.0]), json!([150.0, -1e9, 10.0])] {
            assert!(s.execute(COMMAND, json!({"keyframes": keys, "delta": 0, "values": values})).is_err(), "{values}");
            assert!(Arc::ptr_eq(&s.project, &project), "nothing changed for {values}");
        }
        for (step, delta) in [0, seconds(0.25)].into_iter().enumerate() {
            let before = values(&s, &keys[0]);
            let now = s.execute(COMMAND, json!({"keyframes": keys, "delta": delta, "values": [150.0, 80.0, 10.0]})).unwrap();
            let after = values(&s, &keys[0]);
            assert_eq!(after.iter().map(|k| k.value.as_f64().unwrap()).collect::<Vec<_>>(), [150.0, 80.0]);
            assert_eq!(after[0].time.0 - before[0].time.0, delta);
            assert_eq!(now["delta"], json!(delta));
            assert_eq!(s.history.undo.len(), undo + step + 1, "one undo step");
        }
    }

    fn seconds(s: f64) -> i64 {
        Tick::from_seconds_f64(s).0
    }

    #[test]
    fn bounds_clamp_the_group_without_changing_its_spacing() {
        let (mut s, keys) = fixture();
        let undo = s.history.undo.len();
        let result = s.execute(COMMAND, json!({"keyframes":keys,"delta":i64::MAX})).unwrap();
        let delta = result["delta"].as_i64().unwrap();
        assert!(delta > 0 && delta < i64::MAX);
        for (old, new) in keys.iter().zip(result["keyframes"].as_array().unwrap()) {
            assert_eq!(new["time"].as_i64().unwrap() - old["time"].as_i64().unwrap(), delta);
        }
        assert_eq!(s.history.undo.len(), undo + 1);
        s.execute(COMMAND, json!({"keyframes":result["keyframes"],"delta":i64::MAX})).unwrap();
        assert_eq!(s.history.undo.len(), undo + 1, "a boundary no-op creates no edit");
    }

    #[test]
    fn a_key_on_the_clip_end_moves_in_but_never_further_out() {
        let (mut s, keys) = fixture();
        let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
        let effect = keys[0]["effect"].as_u64().unwrap() as usize;
        let frame = s.active_sequence().unwrap().settings.frame_rate.frame_duration();
        let (end, last) = s
            .edit_sequence("test end key", |q, _, _| {
                let it = q.find_item_mut(clip).unwrap().1;
                let (end, last) = (it.moving_source_time_at(it.end()), it.moving_source_time_at(it.end() - frame));
                let param = it.effects[effect].params.get_mut("scale").unwrap();
                let mut k = param.keyframes[0].clone();
                k.time = end;
                param.keyframes.push(k);
                Ok((end, last))
            })
            .unwrap();
        let end_key = json!({"clip":clip.0,"effect":effect,"param":"scale","time":end.0});
        let out = s.execute(COMMAND, json!({"keyframes":[end_key],"delta":frame.0})).unwrap();
        assert_eq!(out["delta"], 0, "a key on the clip end never moves further out");
        let back = -10 * frame.0;
        let out = s.execute(COMMAND, json!({"keyframes":[end_key, keys[2]],"delta":back})).unwrap();
        assert_eq!(out["delta"], back);
        let moved = out["keyframes"][0]["time"].as_i64().unwrap();
        assert!(moved < end.0 && moved <= last.0, "the end key moved in, onto a visible frame");
        assert_eq!(out["keyframes"][1]["time"].as_i64().unwrap() - keys[2]["time"].as_i64().unwrap(), moved - end.0);
    }

    /// A clip one frame long, and clips that start and end between frames: the furthest a key goes is still a frame that
    /// is shown on the clip, never past it.
    #[test]
    fn keys_stop_on_the_last_shown_frame_of_short_and_off_frame_clips() {
        let (mut s, keys) = fixture();
        let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
        let effect = keys[0]["effect"].as_u64().unwrap() as usize;
        let rate = s.active_sequence().unwrap().settings.frame_rate;
        let frame = rate.frame_duration();
        for (offset, length) in [(0, frame.0), (frame.0 / 2, frame.0 * 10), (frame.0 / 3, frame.0 * 3 / 2), (0, frame.0 * 21 / 2)] {
            let (key, last, end) = s
                .edit_sequence("test short clip", |q, _, _| {
                    let it = q.find_item_mut(clip).unwrap().1;
                    (it.start, it.duration) = (rate.tick_of(30) + Tick(offset), Tick(length));
                    let key = it.moving_source_time_at(rate.tick_of(if offset == 0 { 30 } else { 31 }));
                    let last = it.moving_source_time_at(rate.snap(it.end() - Tick(1)).max(it.start));
                    let end = it.moving_source_time_at(it.end());
                    let param = it.effects[effect].params.get_mut("scale").unwrap();
                    param.keyframes.truncate(1);
                    param.keyframes[0].time = key;
                    Ok((key, last, end))
                })
                .unwrap();
            let named = json!({"clip":clip.0,"effect":effect,"param":"scale","time":key.0});
            let out = s.execute(COMMAND, json!({"keyframes":[named],"delta":i64::MAX})).unwrap();
            let moved = Tick(out["keyframes"][0]["time"].as_i64().unwrap());
            assert_eq!(moved, last.max(key), "offset {offset}, length {length}");
            assert!(moved < end, "offset {offset}, length {length}");
        }
    }

    #[test]
    fn a_key_a_trim_left_past_the_clip_can_be_dragged_in() {
        let (mut s, keys) = fixture();
        let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
        let effect = keys[0]["effect"].as_u64().unwrap() as usize;
        let frame = s.active_sequence().unwrap().settings.frame_rate.frame_duration();
        let it = s.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let (last, past) = (it.moving_source_time_at(it.end() - frame), it.moving_source_time_at(it.end() + frame * 3));
        s.edit_sequence("test trimmed key", |q, _, _| {
            let param = q.find_item_mut(clip).unwrap().1.effects[effect].params.get_mut("scale").unwrap();
            let mut k = param.keyframes[0].clone();
            k.time = past;
            param.keyframes.push(k);
            Ok(())
        })
        .unwrap();
        let key = json!({"clip":clip.0,"effect":effect,"param":"scale","time":past.0});
        let out = s.execute(COMMAND, json!({"keyframes":[key],"delta":frame.0})).unwrap();
        assert_eq!(out["delta"], 0, "never further out");
        let out = s.execute(COMMAND, json!({"keyframes":[key],"delta":-10 * frame.0})).unwrap();
        let moved = Tick(out["keyframes"][0]["time"].as_i64().unwrap());
        assert!(moved <= last, "dragged in: {moved:?} {last:?}");
    }

    #[test]
    fn a_key_on_the_last_partial_frame_moves_and_stops_on_frames() {
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let q = s.active_sequence().unwrap();
        let rate = q.settings.frame_rate;
        let frame = rate.frame_duration();
        let clip = q.audio_tracks.iter().filter(|t| t.transitions.is_empty()).flat_map(|t| &t.items).find(|it| it.duration > frame * 40).unwrap().id;
        // The Out stands 0.4 frame past a frame boundary, as audio edited between frames allows.
        s.execute("timeline.trim", json!({"clip":clip.0,"edge":"out","mode":"regular","delta":-(frame.0 * 3 / 5),"linked":false})).unwrap();
        let end = s.active_sequence().unwrap().find_item(clip).unwrap().1.end();
        let last = rate.snap(end - Tick(1));
        assert!(last < end && last + frame > end, "the clip ends between frames");
        let key_at = |s: &mut Session, t: Tick| {
            s.execute("playhead.set", json!({"time":t.0})).unwrap();
            let added = s.execute("effects.addKeyframe", json!({"clip":clip.0,"effect":"volume","param":"level"})).unwrap();
            let it = s.active_sequence().unwrap().find_item(clip).unwrap().1;
            let effect = it.effects.iter().position(|e| e.effect == "volume").unwrap();
            json!({"clip":clip.0,"effect":effect,"param":"level","time":added["mediaTime"]})
        };
        let on_last = key_at(&mut s, last);
        let out = s.execute(COMMAND, json!({"keyframes":[on_last],"delta":-5 * frame.0})).unwrap();
        assert_eq!(out["delta"], -5 * frame.0, "a key on the last, partial frame follows a left drag");

        let early = key_at(&mut s, last - frame * 20);
        let out = s.execute(COMMAND, json!({"keyframes":[early],"delta":frame.0 * 100})).unwrap();
        let delta = out["delta"].as_i64().unwrap();
        assert_eq!(delta % frame.0, 0, "a right drag stops on a frame, not between frames");
        assert_eq!(delta, (frame * 20).0, "it stops on the last frame inside the clip");
    }

    /// Edit Audio Between Frames lives in the window, which snaps what a drag asks for to the grid the switch picks; the
    /// engine keeps an audio key's time as it is given, to the sample, between two frames of the 24000/1001 sequence:
    /// added at a time, moved to one, and moved by a delta.
    #[test]
    fn an_audio_key_keeps_a_time_between_frames_to_the_sample() {
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let q = s.active_sequence().unwrap();
        let rate = q.settings.frame_rate;
        assert_eq!((rate.num, rate.den), (24000, 1001), "premise: the demo runs at 23.976 fps");
        let samples = filmcraft_time::FrameRate::new(i64::from(q.settings.sample_rate), 1);
        let frame = rate.frame_duration();
        let it = q.audio_tracks.iter().flat_map(|t| &t.items).find(|it| it.name == "Ambient_Score.wav").unwrap();
        let (clip, start, source_in) = (it.id, it.start, it.source_in);
        let media = |t: Tick| source_in + (t - start);
        let between = |frames: i64, samples_after: i64| rate.tick_of(rate.frame_at(start) + frames) + samples.tick_of(samples_after);
        let keys = |s: &Session| -> Vec<Tick> {
            let it = s.active_sequence().unwrap().find_item(clip).unwrap().1;
            it.effect("volume").unwrap().param("level").unwrap().keyframes.iter().map(|k| k.time).collect()
        };
        let at = between(10, 300);
        assert!(rate.snap_nearest(at) != at && samples.snap_nearest(at) == at, "premise: a sample between two frames");

        let added = s.execute("effects.addKeyframe", json!({"clip":clip.0,"effect":"volume","param":"level","time":at.0})).unwrap();
        assert_eq!(added["mediaTime"].as_i64(), Some(media(at).0), "added where it was asked");
        assert_eq!(keys(&s), [media(at)]);

        let to = between(20, 777);
        s.execute("effects.moveKeyframe", json!({"clip":clip.0,"effect":"volume","param":"level","mediaTime":media(at).0,"to":media(to).0})).unwrap();
        assert_eq!(keys(&s), [media(to)], "moved to the time it was asked");

        let effect = s.active_sequence().unwrap().find_item(clip).unwrap().1.effects.iter().position(|e| e.effect == "volume").unwrap();
        let delta = frame * 3 + samples.tick_of(123);
        let key = json!({"clip":clip.0,"effect":effect,"param":"level","time":media(to).0});
        let out = s.execute(COMMAND, json!({"keyframes":[key],"delta":delta.0})).unwrap();
        assert_eq!(out["delta"].as_i64(), Some(delta.0), "the whole delta: frames and samples");
        assert_eq!(keys(&s), [media(to + delta)], "moved by the delta it was asked");
    }

    #[test]
    fn invalid_references_and_hostile_requests_cannot_make_partial_edits() {
        let (mut s, keys) = fixture();
        let before = s.project.clone();
        let undo = s.history.undo.len();
        let mut invalid = keys[1].clone();
        invalid["param"] = json!("missing");
        for request in [
            json!({"keyframes":[keys[0],invalid],"delta":100}),
            json!({"keyframes":[keys[0],keys[0]],"delta":100}),
            json!({"keyframes":[],"delta":100}),
            json!({"keyframes":vec![keys[0].clone();MAX_KEYS+1],"delta":100}),
            json!({"keyframes":[{"clip":keys[0]["clip"],"effect":u64::MAX,"param":"scale","time":0}],"delta":i64::MIN}),
            json!({"keyframes":keys,"delta":"fast"}),
        ] {
            assert!(s.execute(COMMAND, request).is_err());
            assert!(Arc::ptr_eq(&before, &s.project));
            assert_eq!(s.history.undo.len(), undo);
        }
    }

    #[test]
    fn interpolation_of_listed_keys_across_lanes_is_one_undo_step() {
        const SET: &str = "effects.setInterpolation";
        let (mut s, keys) = fixture();
        let project = s.project.clone();
        let undo = s.history.undo.len();
        s.execute(SET, json!({"keyframes":[keys[0],keys[2]],"interpolation":"hold"})).unwrap();
        let interps = |s: &Session, key: &Value| values(s, key).iter().map(|k| k.interp).collect::<Vec<_>>();
        assert_eq!(interps(&s, &keys[0]), [Interpolation::Hold, Interpolation::Linear], "the unlisted Scale key stays linear");
        assert_eq!(interps(&s, &keys[2]), [Interpolation::Hold]);
        assert_eq!(s.history.undo.len(), undo + 1);
        s.undo();
        assert_eq!(serde_json::to_value(&s.project).unwrap(), serde_json::to_value(&project).unwrap());

        let before = s.project.clone();
        let mut invalid = keys[1].clone();
        invalid["time"] = json!(invalid["time"].as_i64().unwrap() + 1);
        for request in [
            json!({"keyframes":[keys[0],invalid],"interpolation":"hold"}),
            json!({"keyframes":[],"interpolation":"hold"}),
            json!({"keyframes":vec![keys[0].clone();MAX_KEYS+1],"interpolation":"hold"}),
            json!({"keyframes":[{"clip":keys[0]["clip"],"effect":u64::MAX,"param":"scale","time":0}],"interpolation":"hold"}),
            json!({"keyframes":[{"clip":keys[0]["clip"],"effect":0,"param":"scale","mask":3,"time":0}],"interpolation":"hold"}),
            json!({"keyframes":"all","interpolation":"hold"}),
        ] {
            assert!(s.execute(SET, request).is_err());
            assert!(Arc::ptr_eq(&before, &s.project));
        }
    }

    #[test]
    fn media_times_follow_clip_speed_and_reverse() {
        for reverse in [false, true] {
            let (mut s, keys) = fixture();
            let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
            s.edit_sequence("test speed", |q, _, _| {
                let it = q.find_item_mut(clip).unwrap().1;
                it.speed = 2.0;
                it.reverse = reverse;
                Ok(())
            })
            .unwrap();
            let delta = Tick::from_seconds_f64(0.1);
            let result = s.execute(COMMAND, json!({"keyframes":keys,"delta":delta.0})).unwrap();
            for (old, new) in keys.iter().zip(result["keyframes"].as_array().unwrap()) {
                let diff = new["time"].as_i64().unwrap() - old["time"].as_i64().unwrap();
                assert_eq!(diff, delta.0 * 2 * if reverse { -1 } else { 1 });
            }
        }
    }

    #[test]
    fn copy_keyframes_preserves_originals_and_creates_duplicates() {
        let (mut s, keys) = fixture();
        let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
        let before_it = s.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let scale_before = before_it.effect("motion").unwrap().param("scale").unwrap().keyframes.clone();
        assert_eq!(scale_before.len(), 2);

        let delta = Tick::from_seconds_f64(0.2);
        let result = s.execute(COMMAND, json!({"keyframes": keys[..2], "delta": delta.0, "copy": true})).unwrap();
        assert_eq!(result["delta"], delta.0);

        let after_it = s.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let scale_after = after_it.effect("motion").unwrap().param("scale").unwrap().keyframes.clone();
        assert_eq!(scale_after.len(), 4, "both originals and copied keyframes are present");

        for orig in &scale_before {
            assert!(scale_after.iter().any(|k| k.time == orig.time && k.value == orig.value));
        }
        for orig in &scale_before {
            assert!(scale_after.iter().any(|k| k.time == orig.time + delta && k.value == orig.value));
        }

        s.execute("edit.undo", json!({})).unwrap();
        let undone_it = s.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let scale_undone = undone_it.effect("motion").unwrap().param("scale").unwrap().keyframes.clone();
        assert_eq!(scale_undone, scale_before);
    }

    /// Paste Attributes brings the copied clip's keyframe timing as it is: an audio key between two frames lands the same
    /// distance from the other clip's start, to the sample (Maintain Timing, the dialog's default).
    #[test]
    fn paste_attributes_keeps_an_audio_keys_time_between_frames() {
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let q = s.active_sequence().unwrap();
        let rate = q.settings.frame_rate;
        let samples = filmcraft_time::FrameRate::new(i64::from(q.settings.sample_rate), 1);
        let audio: Vec<_> = q.audio_tracks.iter().flat_map(|t| &t.items).map(|it| (it.id, it.start, it.source_in, it.duration)).collect();
        let from = audio[0];
        let to = *audio.iter().find(|a| a.0 != from.0 && a.3 > rate.tick_of(20)).expect("another audio clip");
        let offset = rate.tick_of(10) + samples.tick_of(300);
        assert!(rate.snap_nearest(from.1 + offset) != from.1 + offset, "premise: between two frames");
        s.execute("effects.addKeyframe", json!({"clip":from.0.0,"effect":"volume","param":"level","time":(from.1 + offset).0,"value":-6.0})).unwrap();
        s.execute("timeline.select", json!({"clips":[from.0.0],"linked":false})).unwrap();
        s.execute("edit.copy", json!({})).unwrap();
        s.execute("timeline.select", json!({"clips":[to.0.0],"linked":false})).unwrap();
        s.execute("edit.pasteAttributes", json!({"volume":true,"scaleTimes":false,"clips":[to.0.0]})).unwrap();
        let it = s.active_sequence().unwrap().find_item(to.0).unwrap().1;
        let keys: Vec<Tick> = it.effect("volume").unwrap().param("level").unwrap().keyframes.iter().map(|k| k.time - to.2).collect();
        assert_eq!(keys, vec![offset], "the key kept its distance from the clip's start");
    }
}
