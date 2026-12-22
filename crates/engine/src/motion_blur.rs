//! Motion blur of the moves someone animates: Motion ▸ Motion Blur and Transform ▸ Use Effect Shutter Angle, with their
//! Shutter Angle.
//!
//! With Settings ▸ Timeline ▸ "Turn on motion blur for clips I animate" on, the keyframe that makes a clip's Motion or
//! a Transform move switches the blur on in the same edit. The setting is only read here, while a clip is edited: what
//! is drawn comes from the clip, so a project looks the same on every machine and old clips stay as they are.
//! `clip.motionBlurOn` switches it on for clips that already move.

use filmcraft_project::effect::{MOTION_BLUR, SHUTTER_ANGLE, SHUTTER_OFF_BY_HAND};
use filmcraft_project::{ClipId, EffectInstance, Param, ParamValue, TrackItem};
use serde_json::{Value, json};

use crate::commands::{bad, clips_p, f64_p, unlocked_effect_targets};
use crate::{EngineError, Result, Session};

/// Transform's switch for its own shutter.
const OWN_SHUTTER: &str = "shutter_override";

/// The shutter angle the setting gives clips as they start to move; `None` while it is off.
pub(crate) fn angle_for_new_moves(s: &Session) -> Option<f64> {
    let prefs = &s.prefs.timeline;
    prefs.motion_blur_on_keyframes.then(|| prefs.motion_blur_angle())
}

/// Which effects of a clip move its picture, to see after an edit which began to ([`switch_on_new_moves`]).
pub(crate) fn moving(it: &TrackItem) -> Vec<bool> {
    it.effects.iter().map(EffectInstance::moves).collect()
}

/// Switch the blur on in every effect of `it` that moves now and did not `before`, unless someone switched it off
/// there. Effects added since count as still before. Nothing happens without an `angle` ([`angle_for_new_moves`]).
pub(crate) fn switch_on_new_moves(it: &mut TrackItem, before: &[bool], angle: Option<f64>) {
    let Some(angle) = angle else { return };
    for (i, e) in it.effects.iter_mut().enumerate() {
        if e.moves() && !before.get(i).copied().unwrap_or(false) && !is_on(e) && !off_by_hand(e) {
            switch_on(e, angle);
        }
    }
}

/// Note in Transform that its shutter was switched by hand, so that a later move leaves an off one off. Motion needs no
/// note: it stores its switch only once it was set.
pub(crate) fn switched_by_hand(e: &mut EffectInstance, param: &str) {
    if e.effect != "transform" || param != OWN_SHUTTER {
        return;
    }
    if is_on(e) {
        e.params.remove(SHUTTER_OFF_BY_HAND);
    } else {
        e.params.insert(SHUTTER_OFF_BY_HAND.into(), Param::new(ParamValue::Bool(true)));
    }
}

/// Carry the note that `old`'s shutter was switched off by hand over to `new`, which takes its place.
pub(crate) fn keep_off_by_hand(new: &mut EffectInstance, old: &EffectInstance) {
    if new.effect == "transform" && off_by_hand(old) && !is_on(new) {
        new.params.insert(SHUTTER_OFF_BY_HAND.into(), Param::new(ParamValue::Bool(true)));
    }
}

fn switch(e: &EffectInstance) -> &'static str {
    if e.effect == "motion" { MOTION_BLUR } else { OWN_SHUTTER }
}

fn is_on(e: &EffectInstance) -> bool {
    e.param(switch(e)).and_then(|p| p.value.as_bool()).unwrap_or(false)
}

fn off_by_hand(e: &EffectInstance) -> bool {
    !is_on(e) && e.param(if e.effect == "motion" { MOTION_BLUR } else { SHUTTER_OFF_BY_HAND }).is_some()
}

/// Switch the blur of `e` on. A shutter angle someone already gave it stays.
fn switch_on(e: &mut EffectInstance, angle: f64) {
    e.params.insert(switch(e).into(), Param::new(ParamValue::Bool(true)));
    e.params.remove(SHUTTER_OFF_BY_HAND);
    let default = e.def().and_then(|d| d.param(SHUTTER_ANGLE)).map(|d| Param::new(d.default.clone()));
    if e.param(SHUTTER_ANGLE).is_none_or(|p| Some(p) == default.as_ref()) {
        e.params.insert(SHUTTER_ANGLE.into(), Param::new(ParamValue::Float(angle)));
    }
}

/// `clip.motionBlurOn`: the blur of the clips that move, the selected ones, or all of the sequence where nothing is
/// selected. A selected clip gets it also where someone switched it off; in the whole sequence such a clip stays off.
pub(crate) fn switch_on_animated(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "clip.motionBlurOn";
    let angle = match f64_p(p, "angle") {
        Some(a) if (0.0..=360.0).contains(&a) => a,
        Some(_) => return Err(bad(CMD, "`angle` must be between 0 and 360")),
        None => s.prefs.timeline.motion_blur_angle(),
    };
    let picked = clips_p(s, p);
    let all = picked.is_empty();
    let targets: Vec<ClipId> = if all {
        let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
        q.video_tracks.iter().filter(|t| !t.locked).flat_map(|t| &t.items).map(|it| it.id).collect()
    } else {
        unlocked_effect_targets(s, &picked)?
    };
    let clips: Vec<&TrackItem> = {
        let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
        targets.iter().filter_map(|c| q.find_item(*c)).map(|(_, it)| it).filter(|it| it.effects.iter().any(EffectInstance::moves)).collect()
    };
    if clips.is_empty() {
        let none = if all { "no clip in this sequence has keyframes that move it" } else { "no selected clip has keyframes that move it" };
        return Err(bad(CMD, none));
    }
    let wants = |e: &EffectInstance| e.moves() && !is_on(e) && !(all && off_by_hand(e));
    let change: Vec<ClipId> = clips.iter().filter(|it| it.effects.iter().any(wants)).map(|it| it.id).collect();
    let unchanged = clips.len() - change.len();
    if !change.is_empty() {
        s.edit_sequence("Turn On Motion Blur", |q, _, _| {
            for c in &change {
                let Some((_, it)) = q.find_item_mut(*c) else { continue };
                it.effects.iter_mut().filter(|e| wants(e)).for_each(|e| switch_on(e, angle));
            }
            Ok(())
        })?;
    }
    Ok(json!({"clips": change.len(), "unchanged": unchanged}))
}
