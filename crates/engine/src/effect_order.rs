//! The order of a clip's effects (`effects.reorder`): a standard effect moves up or down among the clip's other
//! standard effects, and the picture is drawn in the new order. Motion, Opacity, Volume and the other fixed effects
//! keep their places (the renderer applies them after the standard ones whatever their place), and graphic layers keep
//! theirs: Arrange (`graphics.arrangeLayer`) orders those.

use filmcraft_project::{ClipId, EffectInstance, ItemId, Project};
use serde_json::{Value, json};

use crate::commands::{CommandSpec, NamedKeys, bad, clip_p, has_seq, u64_p, unlocked_effect_targets};
use crate::{EffectSel, EngineError, Result, Session};

const CMD: &str = "effects.reorder";

/// Whether `e` moves in the stack: an effect added to the clip, not a fixed one or a graphic layer.
pub fn movable(e: &EffectInstance) -> bool {
    e.def().is_some_and(|d| !d.intrinsic) && !filmcraft_project::graphic::is_layer(e)
}

/// The effects of `effects` after effect `from` takes the place of effect `to`: the movable effects are put in their
/// new order into the places the movable effects held, so every other effect stays where it was. `None` when either
/// is not a movable effect, or when they are the same one.
pub fn reordered(effects: &[EffectInstance], from: usize, to: usize) -> Option<Vec<EffectInstance>> {
    let places: Vec<usize> = (0..effects.len()).filter(|i| movable(&effects[*i])).collect();
    let at = places.iter().position(|i| *i == from)?;
    let goes = places.iter().position(|i| *i == to)?;
    if at == goes {
        return None;
    }
    let mut order: Vec<EffectInstance> = places.iter().map(|i| effects[*i].clone()).collect();
    let moved = order.remove(at);
    order.insert(goes, moved);
    let mut out = effects.to_vec();
    for (place, effect) in places.into_iter().zip(order) {
        out[place] = effect;
    }
    Some(out)
}

/// `effects.reorder`: effect `from` of `clip` takes the place of effect `to` (indices in the clip's effects), the effects
/// between them shifting by one, in one undo step. Both must be standard effects; the selected effect, the selected
/// mask and a running mask track stay with their effect.
fn reorder(s: &mut Session, p: &Value) -> Result<Value> {
    let clip = clip_p(p, "clip").ok_or_else(|| bad(CMD, "need `clip`"))?;
    let index = |k: &str| u64_p(p, k).and_then(|i| usize::try_from(i).ok()).ok_or_else(|| bad(CMD, format!("need `{k}`")));
    let (from, to) = (index("from")?, index("to")?);
    unlocked_effect_targets(s, &[clip])?;
    let effects = s.active_sequence().ok_or(EngineError::NoSequence)?.find_item(clip).ok_or_else(|| bad(CMD, "no such clip"))?.1.effects.clone();
    let n = effects.len();
    if from >= n || to >= n {
        return Err(bad(CMD, format!("clip {} has no effect at index {} (it has {n})", clip.0, from.max(to))));
    }
    if !movable(&effects[from]) || !movable(&effects[to]) {
        return Err(bad(CMD, "fixed effects and graphic layers keep their places; move an effect among the clip's other effects"));
    }
    let next = reordered(&effects, from, to).ok_or_else(|| bad(CMD, "the effect is there already"))?;
    // the selected effect of this clip, found again in the new order
    let selected = s.state.selected_effect.clone().filter(|sel| sel.clip == clip).and_then(|sel| sel.index(&effects));
    let follows = selected.and_then(|i| EffectSel::of(clip, &next, new_place(&effects, from, to, i)?));
    // the mask selection and the mask tracks name their effect by its index
    let mask = s.state.selected_mask.map(|mut m| {
        if m.clip == clip
            && let Some(place) = new_place(&effects, from, to, m.effect)
        {
            m.effect = place;
        }
        m
    });
    let seq = s.state.active_sequence;
    let shown = next.clone();
    s.edit_sequence("Move Effect", |q, _, _| {
        let (_, it) = q.find_item_mut(clip).ok_or(filmcraft_edit::EditError::NoItem(clip))?;
        it.effects = shown;
        Ok(())
    })?;
    if selected.is_some() {
        s.state.selected_effect = follows;
    }
    s.state.selected_mask = mask;
    for job in &mut s.mask_jobs {
        if Some(job.seq) == seq
            && job.target.clip == clip
            && let Some(place) = new_place(&effects, from, to, job.target.effect)
        {
            job.target.effect = place;
        }
    }
    Ok(json!({"clip": clip.0, "index": to, "effect": next[to].effect}))
}

/// Where effect `i` of `effects` is once effect `from` has taken the place of effect `to` (both movable); `None` when
/// there is no effect `i`. What names an effect of the clip by its index follows a move with this.
pub fn new_place(effects: &[EffectInstance], from: usize, to: usize, i: usize) -> Option<usize> {
    let effect = effects.get(i)?;
    if i == from {
        return Some(to);
    }
    if !movable(effect) {
        return Some(i);
    }
    let places: Vec<usize> = (0..effects.len()).filter(|k| movable(&effects[*k])).collect();
    let (at, goes, me) = (places.iter().position(|k| *k == from)?, places.iter().position(|k| *k == to)?, places.iter().position(|k| *k == i)?);
    let shifted = if at < goes && me > at && me <= goes {
        me - 1
    } else if goes < at && me >= goes && me < at {
        me + 1
    } else {
        me
    };
    places.get(shifted).copied()
}

/// Where each effect of `from` is in `to`, when `to` holds the same effects in another order: each is matched to an
/// equal one, equal ones in order of occurrence. `None` when the order is the same or the effects are not.
pub fn moved_places(from: &[EffectInstance], to: &[EffectInstance]) -> Option<Vec<usize>> {
    if from.len() != to.len() || from == to {
        return None;
    }
    let mut taken = vec![false; to.len()];
    from.iter()
        .map(|effect| {
            let (place, taken) = taken.iter_mut().enumerate().find(|(i, taken)| !**taken && to.get(*i) == Some(effect))?;
            *taken = true;
            Some(place)
        })
        .collect()
}

/// Where each effect of `from` is in `to`, when `to` holds them in another order ([`moved_places`]), or has effects
/// added or taken away at one place; an effect taken away has none. `None` for any other change.
pub fn places_between(from: &[EffectInstance], to: &[EffectInstance]) -> Option<Vec<Option<usize>>> {
    if from.len() == to.len() {
        return Some(moved_places(from, to)?.into_iter().map(Some).collect());
    }
    let (short, long) = if from.len() < to.len() { (from, to) } else { (to, from) };
    let n = long.len() - short.len();
    // a preset also sets the fixed effects, which stay the clip's own
    let same = |a: &EffectInstance, b: &EffectInstance| a == b || a.effect == b.effect && a.def().is_some_and(|d| d.intrinsic);
    let at = short.iter().zip(long).take_while(|(a, b)| same(a, b)).count();
    if !short.iter().zip(long.iter().skip(n)).skip(at).all(|(a, b)| same(a, b)) {
        return None;
    }
    let place = |i: usize| match i {
        _ if i < at => Some(i),
        _ if from.len() < to.len() => Some(i + n),
        _ => i.checked_sub(n).filter(|to| *to >= at),
    };
    Some((0..from.len()).map(place).collect())
}

/// The effects of `clip` of sequence `seq` in `before` and in `after`, and where each of the first went
/// ([`places_between`]); `None` when they are the same or that does not tell.
pub fn effects_between<'a, 'b>(
    before: &'a Project,
    after: &'b Project,
    seq: ItemId,
    clip: ClipId,
) -> Option<(&'a [EffectInstance], &'b [EffectInstance], Vec<Option<usize>>)> {
    let from = &before.sequence(seq)?.find_item(clip)?.1.effects;
    let to = &after.sequence(seq)?.find_item(clip)?.1.effects;
    Some((from, to, places_between(from, to)?))
}

/// The `before` of a command that adds effects to `clips`: the standard effect they go in front of, by its index in the
/// clip's effects. `None` where it is not given: they go to the end.
pub(crate) fn before_param(s: &Session, p: &Value, cmd: &str, clips: &[ClipId]) -> Result<Option<usize>> {
    if p.get("before").is_none_or(Value::is_null) {
        return Ok(None);
    }
    let before = u64_p(p, "before").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| bad(cmd, "`before` is the index of an effect"))?;
    let [clip] = clips else { return Err(bad(cmd, "`before` names an effect of one clip: give one clip")) };
    let effects = &s.active_sequence().ok_or(EngineError::NoSequence)?.find_item(*clip).ok_or_else(|| bad(cmd, "no such clip"))?.1.effects;
    match effects.get(before) {
        Some(e) if movable(e) => Ok(Some(before)),
        Some(_) => Err(bad(cmd, "fixed effects and graphic layers keep their places; name one of the clip's other effects")),
        None => Err(bad(cmd, format!("clip {} has no effect at index {before} (it has {})", clip.0, effects.len()))),
    }
}

/// After a history step, or effects added between others, left `before`: the selected effect, the selected mask and the
/// running mask tracks name their effect by its place, so they go with it where that place changed
/// ([`places_between`]), and the selections go where their effect did.
pub(crate) fn follow_history(s: &mut Session, before: &Project) {
    for job in &mut s.mask_jobs {
        if job.epoch == s.document_epoch
            && let Some((_, _, places)) = effects_between(before, &s.project, job.seq, job.target.clip)
            && let Some(Some(place)) = places.get(job.target.effect)
        {
            job.target.effect = *place;
        }
    }
    let Some(seq) = s.state.active_sequence else { return };
    if let Some(mask) = s.state.selected_mask
        && let Some((_, _, places)) = effects_between(before, &s.project, seq, mask.clip)
        && let Some(place) = places.get(mask.effect)
    {
        s.state.selected_mask = place.map(|effect| crate::masks::MaskSel { effect, ..mask });
    }
    let selected = s.state.selected_effect.as_ref().and_then(|sel| {
        let (from, to, places) = effects_between(before, &s.project, seq, sel.clip)?;
        Some(places.get(sel.index(from)?)?.and_then(|place| EffectSel::of(sel.clip, to, place)))
    });
    if let Some(selected) = selected {
        s.state.selected_effect = selected;
    }
}

/// Whether effect `index` of `clip` can move one place up (`-1`) or down (`1`), and the effect whose place it takes.
pub fn neighbour(effects: &[EffectInstance], index: usize, step: isize) -> Option<usize> {
    if !effects.get(index).is_some_and(movable) {
        return None;
    }
    let places: Vec<usize> = (0..effects.len()).filter(|i| movable(&effects[*i])).collect();
    let at = places.iter().position(|i| *i == index)?;
    places.get(at.checked_add_signed(step)?).copied()
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: CMD,
        label: "Move Effect",
        menu: &[],
        shortcut: None,
        params: r#"{"clip":id,"from":index,"to":index} (indices in the clip's effects: the effect at `from` takes the place of the one at `to`; only standard effects move, fixed effects and graphic layers keep their places)"#,
        enabled: has_seq,
        run: reorder,
        journal: true,
        named: NamedKeys::NONE,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(id: &str) -> EffectInstance {
        filmcraft_project::find_effect(id).unwrap().instance()
    }

    fn ids(effects: &[EffectInstance]) -> Vec<&str> {
        effects.iter().map(|e| e.effect.as_str()).collect()
    }

    /// The standard effects change places around a fixed effect that sits among them, which stays where it was.
    #[test]
    fn a_fixed_effect_among_the_standard_ones_keeps_its_place() {
        let effects = [effect("crop"), effect("motion"), effect("gaussian_blur"), effect("tint")];
        assert_eq!(ids(&reordered(&effects, 3, 0).unwrap()), ["tint", "motion", "crop", "gaussian_blur"]);
        assert_eq!(ids(&reordered(&effects, 0, 3).unwrap()), ["gaussian_blur", "motion", "tint", "crop"]);
        assert!(reordered(&effects, 1, 0).is_none() && reordered(&effects, 0, 1).is_none() && reordered(&effects, 2, 2).is_none());
        assert_eq!(neighbour(&effects, 2, -1), Some(0), "Move Up skips the fixed effect");
        assert_eq!(neighbour(&effects, 0, -1), None, "the first one has no place above it");
        assert_eq!(neighbour(&effects, 1, 1), None, "a fixed effect does not move");
        let next = reordered(&effects, 3, 0).unwrap();
        assert_eq!(new_place(&effects, 3, 0, 9), None, "no effect there");
        for (i, e) in effects.iter().enumerate() {
            let at = new_place(&effects, 3, 0, i).unwrap();
            assert_eq!(next[at].effect, e.effect, "effect {i} is found again where it went");
        }
    }
}
