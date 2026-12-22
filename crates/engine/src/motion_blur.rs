//! Motion blur of the moves someone animates: Motion ▸ Motion Blur and Transform ▸ Use Effect Shutter Angle, with their
//! Shutter Angle.
//!
//! With Settings ▸ Timeline ▸ "Turn on motion blur for clips I animate" on, the edit that makes a clip's Motion or a
//! Transform move switches the blur on in the same step. The setting is only read here, while a clip is edited: what
//! is drawn comes from the clip, so a project looks the same on every machine and old clips stay as they are.
//! An effect pasted whole, or Motion pasted with Motion Blur among the chosen parameters, is no such edit: its blur is
//! as in the clip it was copied from, whatever the setting. Pasted keyframes of Motion without its switch are one.
//! `clip.motionBlurOn` switches it on for clips that already move.

use filmcraft_project::effect::{MOTION_BLUR, SHUTTER_ANGLE, SHUTTER_OFF_BY_HAND};
use filmcraft_project::{ClipId, EffectInstance, Param, ParamValue, TrackItem};
use serde_json::{Value, json};

use crate::commands::{bad, target_clips_p, unlocked_effect_targets};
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
/// Returns the places of the effects it switched on, and whether each got the angle too.
pub(crate) fn switch_on_new_moves(it: &mut TrackItem, before: &[bool], angle: Option<f64>) -> Vec<(usize, bool)> {
    let Some(angle) = angle else { return Vec::new() };
    let mut on = Vec::new();
    for (i, e) in it.effects.iter_mut().enumerate() {
        if e.moves() && !before.get(i).copied().unwrap_or(false) && !is_on(e) && !off_by_hand(e) {
            on.push((i, switch_on(e, angle, false)));
        }
    }
    on
}

/// [`switch_on_new_moves`] for an edit of one clip that can be a part of a drag ([`Session::edit_merged`]). The drag is
/// one step, so the clip is compared with what it was before the first edit of it: one that moved then keeps what it
/// has, wherever the drag passes, and one that is still again in the end gives back the blur the drag switched on.
pub(crate) struct NewMoves {
    angle: Option<f64>,
    /// The clip before the step, where this edit joins one.
    start: Option<TrackItem>,
    /// What the step switched on so far ([`switch_on_new_moves`]) and nobody set by hand since.
    on: Vec<(usize, bool)>,
}

impl NewMoves {
    /// For the edit of `clip` about to be made with this `label` and `merge` key.
    pub fn of(s: &Session, clip: ClipId, label: &str, merge: Option<&str>) -> Self {
        let joined = merge.is_some_and(|key| s.joins_last_step(label, key));
        let before = s.history.undo.last().filter(|_| joined).map(|u| &u.1);
        let start = before.zip(s.state.active_sequence).and_then(|(p, q)| p.sequence(q)?.find_item(clip)).map(|(_, it)| it.clone());
        let on = if start.is_some() { s.history.blur_switched_on.clone() } else { Vec::new() };
        Self { angle: angle_for_new_moves(s), start, on }
    }

    /// Which effects moved before the step; `it` is the clip before this edit.
    pub fn before(&self, it: &TrackItem) -> Vec<bool> {
        moving(self.start.as_ref().unwrap_or(it))
    }

    /// `param` of the effect `e` at `index` was set by this edit: a choice that is never taken back.
    pub fn set_by_hand(&mut self, e: &EffectInstance, index: usize, param: &str) {
        if param == switch(e) {
            self.on.retain(|(i, _)| *i != index);
        } else if param == SHUTTER_ANGLE {
            self.on.iter_mut().filter(|(i, _)| *i == index).for_each(|(_, angle)| *angle = false);
        }
    }

    /// After the change: switch on what `before` did not move and now does, and take back what no longer does.
    pub fn apply(&mut self, it: &mut TrackItem, before: &[bool]) {
        let new = switch_on_new_moves(it, before, self.angle);
        self.on.extend(new);
        let start = self.start.as_ref();
        self.on.retain(|&(i, angle)| {
            let Some(e) = it.effects.get_mut(i).filter(|e| !e.moves()) else { return true };
            for id in [switch(e), SHUTTER_OFF_BY_HAND, SHUTTER_ANGLE].into_iter().take(if angle { 3 } else { 2 }) {
                match start.and_then(|it| it.effects.get(i)).and_then(|e| e.param(id)) {
                    Some(old) => drop(e.params.insert(id.into(), old.clone())),
                    None => drop(e.params.remove(id)),
                }
            }
            false
        });
    }

    /// Remember for the next edit of the step, once this one is made.
    pub fn keep(self, s: &mut Session) {
        s.history.blur_switched_on = self.on;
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

/// Leave the shutter on where the Transform `new` of a preset takes the place of `old`, whose shutter is on: one saved
/// without blur is no choice to switch it off, unless someone switched it off by hand there. `old`'s shutter angle stays
/// too, unless the preset gives one. Nothing happens without an `angle` ([`angle_for_new_moves`]).
pub(crate) fn keep_on(new: &mut EffectInstance, old: &EffectInstance, angle: Option<f64>) {
    let Some(angle) = angle else { return };
    let off = new.effect == "transform" && new.moves() && !is_on(new) && !off_by_hand(new);
    if off
        && is_on(old)
        && switch_on(new, angle, false)
        && let Some(kept) = old.param(SHUTTER_ANGLE)
    {
        new.params.insert(SHUTTER_ANGLE.into(), kept.clone());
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

/// Switch the blur of `e` on, and return whether it got the `angle`. A shutter angle someone already gave it stays
/// unless this one was `named`.
fn switch_on(e: &mut EffectInstance, angle: f64, named: bool) -> bool {
    e.params.insert(switch(e).into(), Param::new(ParamValue::Bool(true)));
    e.params.remove(SHUTTER_OFF_BY_HAND);
    // Motion stores an angle only once it was given one. Transform always does: there the default is one nobody gave.
    let default = e.def().filter(|d| !d.optional(SHUTTER_ANGLE)).and_then(|d| d.param(SHUTTER_ANGLE)).map(|d| Param::new(d.default.clone()));
    let takes = named || e.param(SHUTTER_ANGLE).is_none_or(|p| Some(p) == default.as_ref());
    if takes {
        e.params.insert(SHUTTER_ANGLE.into(), Param::new(ParamValue::Float(angle)));
    }
    takes
}

/// `clip.motionBlurOn`: the blur of the clips that move, the named or selected ones, or all on the unlocked tracks of
/// the sequence where nothing is selected. A named or selected clip gets it also where someone switched it off; in the
/// whole sequence such a clip stays off. A blur that is on already stays as it is.
pub(crate) fn switch_on_animated(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "clip.motionBlurOn";
    let named = match p.get("angle") {
        Some(a) => Some(a.as_f64().filter(|a| (0.0..=360.0).contains(a)).ok_or_else(|| bad(CMD, "`angle` must be a number between 0 and 360"))?),
        None => None,
    };
    let angle = named.unwrap_or_else(|| s.prefs.timeline.motion_blur_angle());
    let mut picked = target_clips_p(s, p, CMD)?.unwrap_or_else(|| s.state.selection.clone());
    let mut seen = std::collections::HashSet::new();
    picked.retain(|c| seen.insert(*c));
    let all = picked.is_empty();
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let moves = |it: &&TrackItem| it.effects.iter().any(EffectInstance::moves);
    let clips: Vec<&TrackItem> = if all {
        let (locked, open): (Vec<_>, Vec<_>) = q.video_tracks.iter().partition(|t| t.locked);
        let open: Vec<_> = open.into_iter().flat_map(|t| &t.items).filter(moves).collect();
        if open.is_empty() && locked.into_iter().flat_map(|t| &t.items).any(|it| moves(&it)) {
            return Err(filmcraft_edit::EditError::Locked.into());
        }
        open
    } else {
        let moving = |clips: &[ClipId]| -> Vec<&TrackItem> { clips.iter().filter_map(|c| q.find_item(*c)).map(|(_, it)| it).filter(moves).collect() };
        let open = moving(&unlocked_effect_targets(s, &picked)?);
        // the clips on locked tracks are left out: where one of them is what moves, the lock is the reason
        if open.is_empty() && !moving(&picked).is_empty() {
            return Err(filmcraft_edit::EditError::Locked.into());
        }
        open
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
                for e in it.effects.iter_mut().filter(|e| wants(e)) {
                    switch_on(e, angle, named.is_some());
                }
            }
            Ok(())
        })?;
    }
    Ok(json!({"clips": change.len(), "unchanged": unchanged}))
}
