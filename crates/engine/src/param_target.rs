//! The parameter a command names: an effect's, a mask's, or one coordinate of a point (`position.x`).
use std::borrow::Cow;

use filmcraft_project::{Axis, EffectInstance, Param, ParamDef, ParamValue, TrackItem};

use crate::Result;

/// The id of the parameter that holds `pid`: `position` for `position.x`, and `pid` itself for any other.
pub(crate) fn base<'a>(e: &EffectInstance, pid: &'a str) -> &'a str {
    match Axis::split_id(pid) {
        Some((point, _)) if !e.params.contains_key(pid) => point,
        _ => pid,
    }
}

fn is_point(param: &Param) -> bool {
    matches!(param.value, ParamValue::Vec2(_))
}

/// What defines the parameter named: the effect, or the mask it belongs to. `None` for one coordinate of a point.
pub(crate) fn def(e: &EffectInstance, mask: Option<usize>, pid: &str) -> Option<&'static ParamDef> {
    if mask.is_some() {
        return filmcraft_project::mask::mask_param_defs().iter().find(|d| d.id == pid);
    }
    e.def()?.param(pid)
}

/// The parameter named, to read. A coordinate reads as a number with its own keyframes, separated or not.
pub fn read<'a>(e: &'a EffectInstance, mask: Option<usize>, pid: &str) -> Option<Cow<'a, Param>> {
    if let Some(mask) = mask {
        return e.masks.get(mask)?.param(pid).map(Cow::Borrowed);
    }
    if let Some(param) = e.params.get(pid) {
        return Some(Cow::Borrowed(param));
    }
    let (point, axis) = Axis::split_id(pid)?;
    e.params.get(point).filter(|p| is_point(p))?.axis(axis).map(Cow::Owned)
}

/// [`read`] of the effect at `index` of `start`, an earlier state of a clip; `None` when another effect stood there.
pub(crate) fn read_before<'a>(start: &'a TrackItem, index: usize, effect: &str, mask: Option<usize>, pid: &str) -> Option<Cow<'a, Param>> {
    read(start.effects.get(index).filter(|e| e.effect == effect)?, mask, pid)
}

/// Whether the parameter named has a keyframe at `time`, told without copying the curve of a coordinate.
pub fn has_keyframe_at(e: &EffectInstance, mask: Option<usize>, pid: &str, time: filmcraft_time::Tick) -> bool {
    let param = match mask {
        Some(mask) => e.masks.get(mask).and_then(|m| m.param(pid)),
        None => e.params.get(pid),
    };
    if let Some(param) = param {
        return param.has_keyframe_at(time);
    }
    let Some((point, axis)) = Axis::split_id(pid).filter(|_| mask.is_none()) else { return false };
    match e.params.get(point).filter(|p| is_point(p)).map(Param::lanes) {
        Some([x, y]) => if axis == Axis::X { x } else { y }.has_keyframe_at(time),
        Some([linked]) => linked.has_keyframe_at(time),
        _ => false,
    }
}

/// Changes the parameter named with `edit`. The first change to one coordinate of an animated point gives X and Y their
/// own keyframes; an edit that changes nothing leaves the point as it is, and a point left without keyframes has one
/// value again. `None` when there is no such parameter.
pub(crate) fn edit<R>(e: &mut EffectInstance, mask: Option<usize>, pid: &str, edit: impl FnOnce(&mut Param) -> Result<R>) -> Option<Result<R>> {
    if let Some(mask) = mask {
        return e.masks.get_mut(mask)?.param_mut(pid).map(edit);
    }
    // a hidden flag such as `reference_sign` is not declared by its effect: no command sets or keyframes it
    if e.def().is_some_and(|d| d.param(base(e, pid)).is_none()) {
        return None;
    }
    if let Some(param) = e.params.get_mut(pid) {
        let result = edit(param);
        param.rejoin_when_still();
        return Some(result);
    }
    let (point, axis) = Axis::split_id(pid)?;
    let param = e.params.get_mut(point).filter(|p| is_point(p))?;
    let mut apart = param.clone();
    apart.separate();
    let [x, y] = apart.lanes_mut() else { return None };
    let lane = if axis == Axis::X { x } else { y };
    let before = lane.clone();
    let result = edit(lane);
    if result.is_ok() && *lane != before {
        apart.rejoin_when_still();
        *param = apart;
    }
    Some(result)
}
