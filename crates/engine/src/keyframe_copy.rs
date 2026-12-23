//! Copying keyframes to other times and clips, and running a curve backwards.
use std::collections::{BTreeMap, BTreeSet, HashSet};

use filmcraft_project::{ClipId, Param, Sequence, TrackId, TrackItem, TrackKind};
use filmcraft_time::Tick;
use serde_json::{Value, json};

use crate::keyframe_move::{Key, Lane, MAX_KEYS, blur_new_moves, edit_lane, found, lanes_of};
use crate::{EngineError, Result, Session, commands::bad, motion_blur, param_target};

const COPY: &str = "effects.copyKeyframes";
const PASTE: &str = "effects.pasteKeyframes";
const REVERSE: &str = "effects.reverseKeyframes";

/// Two times of one keyframe this close are the same: a clip's speed rounds them.
const ROUNDING: u64 = 16;

/// Copied keyframes (`effects.copyKeyframes`).
#[derive(Clone, Debug, PartialEq)]
pub struct KeyframeCopy {
    curves: Vec<CopiedCurve>,
}

/// The copied keyframes of one parameter of one clip.
#[derive(Clone, Debug, PartialEq)]
struct CopiedCurve {
    clip: ClipId,
    track: TrackId,
    kind: TrackKind,
    /// The effect's id, and which of the clip's effects with that id it is.
    effect: String,
    instance: usize,
    mask: Option<usize>,
    param: String,
    /// How far the earliest copied keyframe of all stood from the start of this clip.
    from_start: Tick,
    /// The keyframes, in sequence time from the earliest copied one of all.
    keys: Param,
}

fn keys_p(p: &Value, command: &str) -> Result<Vec<Key>> {
    let raw = p.get("keyframes").and_then(Value::as_array).ok_or_else(|| bad(command, "need keyframes"))?;
    if raw.is_empty() || raw.len() > MAX_KEYS {
        return Err(bad(command, "keyframe count must be between 1 and 4096"));
    }
    let keys: Vec<Key> = serde_json::from_value(Value::Array(raw.clone())).map_err(|_| bad(command, "invalid keyframe reference"))?;
    let unique: HashSet<&Key> = keys.iter().collect();
    if unique.len() != keys.len() || keys.iter().any(|key| key.param.len() > 256) {
        return Err(bad(command, "duplicate or invalid keyframe reference"));
    }
    Ok(keys)
}

/// `keys` with each time taken through `time` and the slopes along with the clip's speed. In a clip that plays backwards
/// the media runs against the sequence: the curve is turned round on the way.
fn between_clocks(mut keys: Param, reverse: bool, speed: f64, time: impl Fn(Tick) -> Tick) -> Param {
    let ends = (keys.keyframes.first().map(|k| k.time), keys.keyframes.last().map(|k| k.time));
    let (Some(first), Some(last)) = ends else { return keys };
    if reverse {
        keys.mirror_keyframes(first, last);
    }
    keys.retime(speed, |t| time(if reverse { first + (last - t) } else { t }));
    keys
}

/// Puts the named keyframes on the clipboard, in place of what was copied before.
pub(crate) fn copy(s: &mut Session, p: &Value) -> Result<Value> {
    let keys = keys_p(p, COPY)?;
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let lanes = lanes_of(q, &keys, COPY)?;
    let item = |lane: &Lane| q.find_item(ClipId(lane.0));
    let earliest =
        lanes.iter().filter_map(|(lane, times)| Some((item(lane)?.1, times))).flat_map(|(it, times)| times.iter().map(|t| it.timeline_time_of(*t))).min();
    let earliest = earliest.ok_or_else(|| bad(COPY, "need keyframes"))?;
    let mut curves = Vec::new();
    for (lane, times) in &lanes {
        let Some((track, it)) = item(lane) else { continue };
        let Some(effect) = it.effects.get(lane.1) else { continue };
        let Some(param) = param_target::read(effect, lane.2, &lane.3) else { continue };
        let mut picked = param.into_owned();
        picked.keyframes.retain(|k| times.contains(&k.time));
        curves.push(CopiedCurve {
            clip: it.id,
            track,
            kind: q.track(track).map(|t| t.kind).unwrap_or_default(),
            effect: effect.effect.clone(),
            instance: it.effects.iter().take(lane.1).filter(|e| e.effect == effect.effect).count(),
            mask: lane.2,
            param: lane.3.clone(),
            from_start: earliest - it.start,
            keys: between_clocks(picked, it.reverse, it.speed.abs(), |t| it.timeline_time_of(t) - earliest),
        });
    }
    let st = &mut s.state;
    st.clipboard.clear();
    st.clipboard_markers.clear();
    st.clipboard_transitions.clear();
    st.caption_clipboard.clear();
    st.effect_clipboard = None;
    st.attribute_choice = None;
    st.clipboard_copies += 1;
    st.keyframe_clipboard = Some(std::sync::Arc::new(KeyframeCopy { curves }));
    Ok(json!({"copied": keys.len()}))
}

/// Which clip each copied curve goes on, and where in the sequence its time 0 is there.
///
/// Curves of one clip go on every selected clip of its kind, or with none selected on the clip at the playhead on the
/// track they were copied from: with the first keyframe at the playhead, and on a clip the playhead is not on as far from
/// its start as on the one it is on, or else as in the clip copied from. Curves of several clips keep their distances:
/// each goes on what is at its new time on its own track.
fn places<'a>(q: &Sequence, copied: &'a KeyframeCopy, picked: &[ClipId], playhead: Tick) -> Vec<(&'a CopiedCurve, ClipId, Tick)> {
    let on = |track: TrackId, t: Tick| q.track(track)?.items.iter().find(|it| it.range().contains(t)).map(|it| it.id);
    let selected = |kind: TrackKind| -> Vec<&TrackItem> {
        let of_kind = |c: &ClipId| q.find_item(*c).filter(|(t, _)| q.track(*t).is_some_and(|t| t.kind == kind)).map(|(_, it)| it);
        picked.iter().filter_map(of_kind).collect()
    };
    let at_playhead = picked.iter().filter_map(|c| q.find_item(*c)).find(|(_, it)| it.range().contains(playhead)).map(|(_, it)| playhead - it.start);
    let mut out = Vec::new();
    for curve in &copied.curves {
        let several = copied.curves.iter().any(|other| other.kind == curve.kind && other.clip != curve.clip);
        let clips = if several { Vec::new() } else { selected(curve.kind) };
        if clips.is_empty() {
            let first = curve.keys.keyframes.first().map_or(Tick::ZERO, |k| k.time);
            out.extend(on(curve.track, playhead + if several { first } else { Tick::ZERO }).map(|clip| (curve, clip, playhead)));
            continue;
        }
        out.extend(clips.into_iter().map(|it| {
            let at = if it.range().contains(playhead) { playhead } else { it.start + at_playhead.unwrap_or(curve.from_start) };
            (curve, it.id, at)
        }));
    }
    out
}

/// Puts the keyframes of `curve` on `it` with its time 0 at `at`, over the ones that stand there; the keyframes as the
/// commands name them, none where the clip has no such effect or parameter or ends before them.
fn put(it: &mut TrackItem, curve: &CopiedCurve, at: Tick) -> Vec<Key> {
    let clip = it.id.0;
    let first = curve.keys.keyframes.first().map_or(Tick::ZERO, |k| k.time);
    let of_its_kind: Vec<usize> = it.effects.iter().enumerate().filter(|(_, e)| e.effect == curve.effect).map(|(i, _)| i).collect();
    let Some(index) = of_its_kind.get(curve.instance).or(of_its_kind.first()).copied().filter(|_| it.range().contains(at + first)) else { return Vec::new() };
    let mut keys = between_clocks(curve.keys.clone(), it.reverse, 1.0 / it.speed.abs().max(1e-6), |t| it.moving_source_time_at(at + t));
    let mut times: BTreeSet<Tick> = keys.keyframes.iter().map(|k| k.time).collect();
    let Some(effect) = it.effects.get_mut(index) else { return Vec::new() };
    let done = param_target::edit(effect, curve.mask, &curve.param, |param| {
        let fits = keys.keyframes.first().is_some_and(|k| std::mem::discriminant(&k.value) == std::mem::discriminant(&param.value));
        if !fits {
            times.clear();
            return Ok(());
        }
        if param.is_separated() {
            keys.separate();
        }
        for (lane, new) in param.lanes_mut().iter_mut().zip(keys.lanes()) {
            let taken = |t: Tick| new.keyframes.iter().any(|k| k.time.0.abs_diff(t.0) <= ROUNDING);
            lane.keyframes.retain(|k| !taken(k.time));
            lane.keyframes.extend(new.keyframes.iter().cloned());
            lane.keyframes.sort_by_key(|k| k.time);
        }
        Ok(())
    });
    if done.is_none() {
        return Vec::new();
    }
    let param = if curve.mask.is_some() { curve.param.clone() } else { param_target::base(effect, &curve.param).to_owned() };
    times.into_iter().map(|time| Key { clip, effect: index, param: param.clone(), mask: curve.mask, time }).collect()
}

/// Paste with copied keyframes; see [`places`] for where they go. Clips on locked tracks are left alone. When nothing can
/// take them the paste is refused, so no undo step is left that undoes nothing.
pub(crate) fn paste(s: &mut Session, p: &Value) -> Result<Value> {
    let copied = s.state.keyframe_clipboard.clone().ok_or_else(|| bad(PASTE, "no keyframe was copied"))?;
    let picked = crate::commands::target_clips_p(s, p, PASTE)?.unwrap_or_else(|| s.state.selection.clone());
    let picked = crate::commands::with_links(s, &picked);
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let mut places = places(q, &copied, &picked, s.playhead());
    if places.is_empty() {
        return Err(bad(PASTE, "select the clip to paste the copied keyframes on"));
    }
    let open = crate::commands::unlocked_effect_targets(s, &places.iter().map(|(_, clip, _)| *clip).collect::<Vec<_>>())?;
    places.retain(|(_, clip, _)| open.contains(clip));
    let blur_angle = motion_blur::angle_for_new_moves(s);
    let keys = s.edit_sequence("Paste Keyframes", |sequence, _, _| {
        blur_new_moves(sequence, open.iter().map(|c| c.0), blur_angle, |sequence| {
            let mut keys: Vec<Key> = Vec::new();
            for (curve, clip, at) in &places {
                let Some((_, it)) = sequence.find_item_mut(*clip) else { continue };
                for key in put(it, curve, *at) {
                    // X and Y of one point are one keyframe where they share a time
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
            if keys.is_empty() {
                return Err(bad(PASTE, "the clip does not have the effect the keyframes were copied from, or ends before them"));
            }
            Ok(keys)
        })
    })?;
    Ok(json!({"keyframes": keys}))
}

/// Runs the curve of each parameter backwards between the first and the last of its named keyframes, with those between
/// them; with `all` between the first and the last it has.
pub(crate) fn reverse(s: &mut Session, p: &Value) -> Result<Value> {
    let mut keys = keys_p(p, REVERSE)?;
    let all = p.get("all").and_then(Value::as_bool).unwrap_or(false);
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let listed: HashSet<Key> = keys.iter().cloned().collect();
    let mut spans: BTreeMap<Lane, (Tick, Tick)> = BTreeMap::new();
    // where a point is named, it takes its X and Y along
    let mut named = Vec::new();
    for key in keys.drain(..) {
        let (_, it) = q.find_item(ClipId(key.clip)).ok_or_else(|| bad(REVERSE, "clip does not exist"))?;
        found(it, &key, &listed, REVERSE)?;
        let effect = it.effects.get(key.effect).ok_or_else(|| bad(REVERSE, "effect does not exist"))?;
        let point = param_target::base(effect, &key.param);
        if key.mask.is_none() && point != key.param && listed.iter().any(|k| k.param == point && (k.clip, k.effect, k.mask) == (key.clip, key.effect, None)) {
            continue;
        }
        let mut ends = (key.time, key.time);
        if all && let Some(param) = param_target::read(effect, key.mask, &key.param) {
            let times = param.lanes().iter().flat_map(|lane| &lane.keyframes).map(|k| k.time);
            ends = times.fold(ends, |(a, b), t| (a.min(t), b.max(t)));
        }
        let span = spans.entry((key.clip, key.effect, key.mask, key.param.clone())).or_insert(ends);
        *span = (span.0.min(ends.0), span.1.max(ends.1));
        named.push(key);
    }
    spans.retain(|_, (from, to)| from < to);
    if spans.is_empty() {
        return Err(bad(REVERSE, "select two or more keyframes of one parameter"));
    }
    for key in &mut named {
        if let Some((from, to)) = spans.get(&(key.clip, key.effect, key.mask, key.param.clone())) {
            key.time = *from + (*to - key.time);
        }
    }
    let blur_angle = motion_blur::angle_for_new_moves(s);
    s.edit_sequence("Reverse Keyframes", |sequence, _, _| {
        blur_new_moves(sequence, spans.keys().map(|lane| lane.0), blur_angle, |sequence| {
            for (lane, (from, to)) in &spans {
                edit_lane(sequence, lane, REVERSE, |param| {
                    param.mirror_keyframes(*from, *to);
                    Ok(())
                })?;
            }
            Ok(())
        })
    })?;
    Ok(json!({"keyframes": named}))
}

#[cfg(test)]
#[path = "keyframe_copy_tests.rs"]
mod tests;
