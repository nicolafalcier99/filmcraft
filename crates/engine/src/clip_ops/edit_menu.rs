use filmcraft_project::{Marker, MarkerId};

use super::common::{is_removable, remove_items, retime_effect, retimed, used_items};
use super::{
    BTreeMap, BTreeSet, ClipId, EngineError, ItemId, ItemKind, Label, MediaRef, Result, Session, TrackKind, Value, bad, bool_p, clips_p, json, with_links,
};

// ---------------------------------------------------------------------------------------------
// Edit
// ---------------------------------------------------------------------------------------------

pub(super) fn apply_label(s: &mut Session, p: &Value, l: Label) -> Result<Value> {
    let items = match p.get("items").and_then(Value::as_array) {
        Some(a) => a.iter().filter_map(|v| v.as_u64().map(ItemId)).collect(),
        None if p.get("clips").is_some() => Vec::new(),
        None => s.state.project_selection.clone(),
    };
    let clips = match p.get("clips").and_then(Value::as_array) {
        Some(a) => a.iter().filter_map(|v| v.as_u64().map(ClipId)).collect(),
        None if p.get("items").is_some() => Vec::new(),
        None => s.state.selection.clone(),
    };
    if items.is_empty() && clips.is_empty() {
        return Err(EngineError::Other("select clips or project items".into()));
    }
    let seq = s.state.active_sequence;
    let n = s.edit(&format!("Label {}", l.name()), |pr, _| {
        let mut n = 0;
        for i in &items {
            // one that already shows the label is not counted (and so the edit makes no step)
            if let Some(it) = pr.item_mut(*i).filter(|it| it.label != l || it.custom_label_color.is_some()) {
                it.label = l;
                it.custom_label_color = None;
                n += 1;
            }
        }
        if let Some(q) = seq.and_then(|q| pr.sequence_mut(q)) {
            for c in &clips {
                if let Some((_, it)) = q.find_item_mut(*c).filter(|(_, it)| it.label != l || it.custom_label_color.is_some()) {
                    it.label = l;
                    it.custom_label_color = None;
                    n += 1;
                }
            }
        }
        Ok(n)
    })?;
    Ok(json!({"label": l.name(), "labelled": n}))
}

pub(super) fn select_label_group(s: &mut Session, _: &Value) -> Result<Value> {
    let key = |label: Label, custom: Option<filmcraft_project::HexColor>| (if custom.is_some() { "" } else { label.name() }, custom);
    if !s.state.selection.is_empty() {
        let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
        let labels: BTreeSet<_> = s.state.selection.iter().filter_map(|c| q.find_item(*c).map(|(_, i)| key(i.label, i.custom_label_color))).collect();
        let sel: Vec<ClipId> =
            q.all_tracks().flat_map(|t| t.items.iter()).filter(|i| labels.contains(&key(i.label, i.custom_label_color))).map(|i| i.id).collect();
        s.state.selection = sel;
        return Ok(json!({"clips": s.state.selection.iter().map(|c| c.0).collect::<Vec<_>>()}));
    }
    let labels: BTreeSet<_> = s.state.project_selection.iter().filter_map(|i| s.project.item(*i).map(|it| key(it.label, it.custom_label_color))).collect();
    let mut all = Vec::new();
    s.project.root.all_items(&mut all);
    let sel: Vec<ItemId> = all.into_iter().filter(|i| s.project.item(*i).is_some_and(|it| labels.contains(&key(it.label, it.custom_label_color)))).collect();
    s.state.project_selection = sel;
    Ok(json!({"items": s.state.project_selection.iter().map(|i| i.0).collect::<Vec<_>>()}))
}

pub(super) fn select_all_matching(s: &mut Session, p: &Value) -> Result<Value> {
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let sources: BTreeSet<ItemId> = clips_p(s, p).iter().filter_map(|c| q.find_item(*c).map(|(_, i)| i.item)).collect();
    let sel: Vec<ClipId> = q.all_tracks().flat_map(|t| t.items.iter()).filter(|i| sources.contains(&i.item)).map(|i| i.id).collect();
    s.state.selection = sel;
    Ok(json!({"clips": s.state.selection.iter().map(|c| c.0).collect::<Vec<_>>()}))
}

pub(super) fn remove_unused(s: &mut Session, _: &Value) -> Result<Value> {
    let used = used_items(&s.project);
    let unused: Vec<ItemId> = s.project.items.keys().copied().filter(|i| is_removable(&s.project, *i) && !used.contains(i)).collect();
    if unused.is_empty() {
        return Ok(json!({"removed": []}));
    }
    let gone = unused.clone();
    s.edit("Remove Unused", |pr, st| {
        remove_items(pr, &gone);
        st.project_selection.retain(|i| !gone.contains(i));
        if st.source_item.is_some_and(|i| gone.contains(&i)) {
            st.source_item = None;
        }
        Ok(())
    })?;
    for i in &unused {
        s.media.remove(*i);
    }
    Ok(json!({"removed": unused.iter().map(|i| i.0).collect::<Vec<_>>()}))
}

/// Media items with the same source, interpretation, offline state, shape and timecode
/// are duplicates. The oldest one is kept and every reference to the others moves to it.
pub(super) fn consolidate_duplicates(s: &mut Session, _: &Value) -> Result<Value> {
    let mut groups: BTreeMap<String, Vec<ItemId>> = BTreeMap::new();
    for it in s.project.items.values() {
        if let ItemKind::Media(m) = &it.kind {
            let generator_rate = if matches!(&m.media, MediaRef::Generator(filmcraft_media::Generator::CountingLeader)) {
                m.info.video.as_ref().map(|v| v.frame_rate)
            } else {
                None
            };
            let shape = (m.info.video.is_some(), m.info.has_audio(), m.info.duration, generator_rate, m.info.start_timecode, m.info.drop_frame_timecode);
            let key = serde_json::to_string(&(&m.media, &m.interpret, m.offline, shape)).unwrap_or_default();
            groups.entry(key).or_default().push(it.id);
        }
    }
    let mut remap: BTreeMap<ItemId, ItemId> = BTreeMap::new();
    for ids in groups.values().filter(|g| g.len() > 1) {
        for d in &ids[1..] {
            remap.insert(*d, ids[0]);
        }
    }
    if remap.is_empty() {
        return Ok(json!({"removed": []}));
    }
    let map = remap.clone();
    s.edit("Consolidate Duplicates", |pr, st| {
        for it in pr.items.values_mut() {
            match &mut it.kind {
                ItemKind::Sequence(q) => {
                    let q = std::sync::Arc::make_mut(q);
                    for t in q.all_tracks_mut() {
                        for i in &mut t.items {
                            if let Some(k) = map.get(&i.item) {
                                i.item = *k;
                            }
                        }
                    }
                }
                ItemKind::Subclip { parent, .. } => {
                    if let Some(k) = map.get(parent) {
                        *parent = *k;
                    }
                }
                ItemKind::Script(doc)
                    if doc.slates.iter().flat_map(|slate| &slate.takes).any(|take| take.source.is_some_and(|source| map.contains_key(&source))) =>
                {
                    for take in std::sync::Arc::make_mut(doc).slates.iter_mut().flat_map(|slate| &mut slate.takes) {
                        if let Some(kept) = take.source.and_then(|source| map.get(&source)) {
                            take.source = Some(*kept);
                        }
                    }
                }
                _ => {}
            }
        }
        // keep the marks / markers of the kept item; carry markers of duplicates over
        let dups: Vec<ItemId> = map.keys().copied().collect();
        for d in &dups {
            let markers = pr.item(*d).and_then(|i| i.as_media()).map(|m| m.markers.clone()).unwrap_or_default();
            if let Some(m) = pr.item_mut(map[d]).and_then(|i| i.as_media_mut()) {
                for mk in markers {
                    if !m.markers.iter().any(|x| x.start == mk.start && x.name == mk.name) {
                        m.markers.push(mk);
                    }
                }
                m.markers.sort_by_key(|x| x.start);
            }
        }
        remove_items(pr, &dups);
        for i in st.project_selection.iter_mut() {
            if let Some(k) = map.get(i) {
                *i = *k;
            }
        }
        st.project_selection.dedup();
        if let Some(k) = st.source_item.and_then(|i| map.get(&i)) {
            st.source_item = Some(*k);
        }
        Ok(())
    })?;
    for d in remap.keys() {
        s.media.remove(*d);
    }
    Ok(json!({"removed": remap.keys().map(|i| i.0).collect::<Vec<_>>(), "kept": remap.values().map(|i| i.0).collect::<BTreeSet<_>>()}))
}

/// The part of a fixed effect a Paste / Remove Attributes call touches.
enum Part {
    Whole,
    /// These parameters; [`MASKS`] names the effect's masks.
    Params(Vec<String>),
}

/// The name of an effect's masks in a list of its parameters.
const MASKS: &str = "masks";

/// Which attributes a Paste / Remove Attributes call touches.
struct AttrSel {
    intrinsic: Vec<(&'static filmcraft_project::EffectDef, Part)>,
    /// None = every standard effect; Some(ids) = those effects (Some(empty) = none).
    effects: Option<Vec<String>>,
    label: bool,
    markers: bool,
}

fn attr_sel(command: &str, p: &Value) -> Result<AttrSel> {
    let mut intrinsic = Vec::new();
    for (k, id) in [
        ("motion", "motion"),
        ("opacity", "opacity"),
        ("timeRemapping", "time_remap"),
        ("volume", "volume"),
        ("channelVolume", "channel_volume"),
        ("panner", "panner"),
    ] {
        let Some(def) = filmcraft_project::find_effect(id) else { continue };
        match p.get(k) {
            Some(Value::Bool(false)) => {}
            Some(Value::Array(ids)) => {
                let mut params = Vec::new();
                for v in ids {
                    let param =
                        v.as_str().filter(|x| *x == MASKS || def.param(x).is_some()).ok_or_else(|| bad(command, format!("{k} has no parameter {v}")))?;
                    params.push(param.to_string());
                }
                intrinsic.push((def, Part::Params(params)));
            }
            _ => intrinsic.push((def, Part::Whole)),
        }
    }
    let effects = match p.get("effects") {
        Some(Value::Bool(false)) => Some(Vec::new()),
        Some(Value::Array(a)) => Some(a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()),
        _ => None,
    };
    let on = |k: &str| bool_p(p, k).unwrap_or(false);
    Ok(AttrSel { intrinsic, effects, label: on("label"), markers: on("markers") })
}

/// Put `part` of `from` into the clip's effect of the same kind. A clip without that effect gets it as `fresh` first
/// when only a part is put in.
fn put_attributes(
    it: &mut filmcraft_project::TrackItem,
    from: filmcraft_project::EffectInstance,
    part: &Part,
    fresh: impl FnOnce() -> filmcraft_project::EffectInstance,
) {
    let at = it.effects.iter().position(|x| x.effect == from.effect);
    let Part::Params(ids) = part else {
        match at {
            Some(i) => it.effects[i] = from,
            None => it.effects.push(from),
        }
        return;
    };
    if ids.is_empty() {
        return;
    }
    let at = at.unwrap_or_else(|| {
        it.effects.push(fresh());
        it.effects.len() - 1
    });
    let slot = &mut it.effects[at];
    for id in ids {
        if id == MASKS {
            slot.masks = from.masks.clone();
        } else if let Some(param) = from.params.get(id) {
            slot.params.insert(id.clone(), param.clone());
        } else if slot.def().is_some_and(|d| d.optional(id)) {
            // not stored is a value too: the default
            slot.params.remove(id);
        }
    }
}

/// The frame size of the active sequence and the picture size of each of `clips`, for effects at their defaults.
fn clip_sizes(s: &Session, clips: &[ClipId]) -> Result<((u32, u32), BTreeMap<ClipId, (u32, u32)>)> {
    let seq = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let frame = (seq.settings.width, seq.settings.height);
    let size = |c: &ClipId| seq.find_item(*c).map(|(_, i)| (*c, filmcraft_render::source_size(&s.project, i.item).unwrap_or(frame)));
    Ok((frame, clips.iter().filter_map(size).collect()))
}

/// A fixed effect at its defaults on a clip of picture size `source`.
fn fresh_effect(def: &filmcraft_project::EffectDef, frame: (u32, u32), source: (u32, u32)) -> filmcraft_project::EffectInstance {
    let mut fresh = def.instance();
    filmcraft_project::resolve_auto_points(&mut fresh, frame, source);
    fresh
}

/// Whether Paste / Remove Attributes copies or removes this effect: an effect added to the clip,
/// not an intrinsic one (Motion, Volume…), a graphic layer or one Essential Sound / Graphics manages.
pub fn is_attribute_effect(e: &filmcraft_project::EffectInstance) -> bool {
    e.def().is_some_and(|d| !d.intrinsic) && !filmcraft_project::graphic::is_layer(e) && !e.essential
}

fn wants_effect(sel: &AttrSel, e: &filmcraft_project::EffectInstance) -> bool {
    sel.effects.as_ref().is_none_or(|ids| ids.contains(&e.effect))
}

pub(super) fn paste_attributes(s: &mut Session, p: &Value) -> Result<Value> {
    let sel = attr_sel("edit.pasteAttributes", p)?;
    let scale = bool_p(p, "scaleTimes").unwrap_or(true);
    let src_v = s.state.clipboard.iter().find(|c| c.0 == TrackKind::Video).map(|c| c.2.clone());
    let src_a = s.state.clipboard.iter().find(|c| c.0 == TrackKind::Audio).map(|c| c.2.clone());
    let asked = clips_p(s, p);
    if crate::commands::names_clips(p) {
        crate::commands::refuse_unknown_clips(s, &asked)?;
    }
    let picked = with_links(s, &asked);
    let targets = crate::commands::unlocked_effect_targets(s, &picked)?;
    let skipped = picked.len() - targets.len();
    let (frame, sizes) = clip_sizes(s, &targets)?;
    // a paste that brings Motion's switch looks like its source; one that brings only its keyframes makes a new move
    let brings_moves_only = |(def, part): &(&filmcraft_project::EffectDef, Part)| match part {
        Part::Params(ids) => def.id == "motion" && !ids.iter().any(|id| id == filmcraft_project::effect::MOTION_BLUR),
        Part::Whole => false,
    };
    let blur_angle = crate::motion_blur::angle_for_new_moves(s).filter(|_| sel.intrinsic.iter().any(brings_moves_only));
    let n = s.edit_sequence("Paste Attributes", |q, ctx, _| {
        let mut n = 0;
        for c in &targets {
            let Some((tid, _)) = q.find_item(*c) else { continue };
            let kind = q.track(tid).map(|t| t.kind).unwrap_or_default();
            let Some(src) = (if kind == TrackKind::Video { src_v.as_ref() } else { src_a.as_ref() }) else { continue };
            let Some((_, dst)) = q.find_item_mut(*c) else { continue };
            let before = dst.clone();
            for (def, part) in &sel.intrinsic {
                let Some(e) = src.effect(def.id) else { continue };
                let mut e = e.clone();
                retime_effect(&mut e, src, &before, scale);
                put_attributes(dst, e, part, || fresh_effect(def, frame, sizes.get(c).copied().unwrap_or(frame)));
            }
            // before the copied effects are added: those keep the shutter they had
            crate::motion_blur::switch_on_new_moves(dst, &crate::motion_blur::moving(&before), blur_angle);
            for e in src.effects.iter().filter(|e| is_attribute_effect(e) && wants_effect(&sel, e)) {
                let mut e = e.clone();
                retime_effect(&mut e, src, &before, scale);
                dst.effects.push(e);
            }
            if sel.label {
                dst.label = src.label;
                dst.custom_label_color = src.custom_label_color;
            }
            if sel.markers {
                let at = retimed(src, &before, scale);
                // what the clip has already, so a second paste does not double them
                let had = dst.markers.clone();
                for m in &src.markers {
                    let start = at(m.start);
                    let pasted = Marker { start, duration: at(m.start + m.duration) - start, ..m.clone() };
                    if !had.iter().any(|x| Marker { id: pasted.id, ..x.clone() } == pasted) {
                        dst.markers.push(Marker { id: MarkerId(ctx.alloc()), ..pasted });
                    }
                }
                dst.markers.sort_by_key(|m| m.start);
            }
            if *dst != before {
                n += 1;
            }
        }
        Ok(n)
    })?;
    Ok(json!({"clips": n, "skippedLocked": skipped}))
}

/// `effects.copy`: the effect selected in Effect Controls, or the one named, becomes what Paste pastes.
pub(super) fn copy_effect(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "effects.copy";
    let (clip, index) = picked_effect(s, CMD, p)?;
    let id = put_effect_on_clipboard(s, CMD, clip, index)?;
    Ok(json!({"effect": id}))
}

/// `effects.cut`: the effect `effects.copy` would copy is copied and taken off its clip, in one undo step; the clip
/// stays in the Timeline. Motion and the other fixed effects cannot be taken off a clip (Remove Effect refuses them),
/// so Cut copies one and leaves it, with no undo step, and says so with `"removed": false`. A clip on a locked track is
/// refused before anything is copied.
pub(super) fn cut_effect(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "effects.cut";
    let (clip, index) = picked_effect(s, CMD, p)?;
    crate::commands::unlocked_effect_targets(s, &[clip])?;
    let fixed =
        s.active_sequence().and_then(|q| q.find_item(clip)).and_then(|(_, it)| it.effects.get(index).and_then(|e| e.def())).is_some_and(|def| def.intrinsic);
    let id = put_effect_on_clipboard(s, CMD, clip, index)?;
    if !fixed {
        crate::commands::remove_effect(s, clip, index, "Cut Effect")?;
    }
    Ok(json!({"effect": id, "removed": !fixed}))
}

/// The clip and index of the effect `cmd` takes: the one `p` names (`clip` and `effect`, an index or an effect id), or
/// the one selected in Effect Controls.
fn picked_effect(s: &Session, cmd: &str, p: &Value) -> Result<(ClipId, usize)> {
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let picked = match p.get("clip").and_then(Value::as_u64).map(ClipId) {
        Some(clip) => {
            let (_, it) = q.find_item(clip).ok_or_else(|| bad(cmd, "no such clip"))?;
            let index = match p.get("effect") {
                Some(Value::Number(n)) => n.as_u64().and_then(|i| usize::try_from(i).ok()).filter(|i| *i < it.effects.len()),
                Some(Value::String(id)) => it.effects.iter().position(|e| &e.effect == id),
                _ => None,
            };
            index.map(|index| (clip, index))
        }
        None => s.state.selected_effect.as_ref().and_then(|sel| Some((sel.clip, sel.index(&q.find_item(sel.clip)?.1.effects)?))),
    };
    picked.ok_or_else(|| bad(cmd, "select an effect in Effect Controls first, or give `clip` and `effect`"))
}

/// Puts effect `index` of `clip` on the clipboard, in place of the clips, captions or effect copied before; returns
/// its id.
fn put_effect_on_clipboard(s: &mut Session, cmd: &str, clip: ClipId, index: usize) -> Result<String> {
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let (track, it) = q.find_item(clip).ok_or_else(|| bad(cmd, "no such clip"))?;
    let kind = q.track(track).map(|t| t.kind).unwrap_or_default();
    let effect = it.effects.get(index).cloned().ok_or_else(|| bad(cmd, "no such effect on clip"))?;
    let id = effect.effect.clone();
    let copy = crate::EffectCopy { kind, from: it.clone(), effect };
    let st = &mut s.state;
    st.clipboard.clear();
    st.clipboard_markers.clear();
    st.clipboard_transitions.clear();
    st.caption_clipboard.clear();
    st.attribute_choice = None;
    st.clipboard_copies += 1;
    st.keyframe_clipboard = None;
    st.effect_clipboard = Some(std::sync::Arc::new(copy));
    Ok(id)
}

/// Paste with a copied effect: it goes over the same effect of every selected clip of its kind (the effect selected in
/// Effect Controls where it is that one, else the clip's first of that kind), its keyframes at the same distance from
/// the clip's start. A clip without it gets it added, when it is an effect that can be added. On the clip it came from,
/// pasted there alone, an effect that can be added is always added, under the one selected, and becomes the selected
/// one: over itself the paste would change nothing. Only the selected clips
/// (and their linked ones) are pasted on: an effect selected on some other clip does not make that clip a target.
/// When none of them can take the effect the paste is refused, so no undo step is left that undoes nothing. Clips on
/// locked tracks are left alone, and an effect Essential Sound manages is never the one pasted over.
pub(crate) fn paste_effect(s: &mut Session) -> Result<Value> {
    const CMD: &str = "edit.paste";
    let Some(copy) = s.state.effect_clipboard.clone() else { return Err(bad(CMD, "no effect was copied")) };
    let chosen = s.state.selected_effect.clone();
    let targets = with_links(s, &s.state.selection);
    if targets.is_empty() {
        return Err(bad(CMD, "select the clip to paste the copied effect on"));
    }
    let id = copy.effect.effect.clone();
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let fitting: Vec<ClipId> =
        targets.into_iter().filter(|c| q.find_item(*c).is_some_and(|(tid, _)| q.track(tid).map(|t| t.kind).unwrap_or_default() == copy.kind)).collect();
    let open = crate::commands::unlocked_effect_targets(s, &fitting)?;
    let skipped = fitting.len() - open.len();
    let own = fitting == [copy.from.id];
    let mut added = None;
    let n = s.edit_sequence("Paste Effect", |q, _, _| {
        let (mut n, mut took) = (0, false);
        for c in &open {
            let Some((_, dst)) = q.find_item_mut(*c) else { continue };
            let before = dst.clone();
            let mut e = copy.effect.clone();
            // the copy is the clip's own effect, as one saved in a preset is
            e.essential = false;
            retime_effect(&mut e, &copy.from, &before, false);
            if own && is_attribute_effect(&e) {
                let under = chosen.as_ref().filter(|sel| sel.clip == *c).and_then(|sel| sel.index(&before.effects));
                let at = under.filter(|i| is_attribute_effect(&before.effects[*i])).map_or(before.effects.len(), |i| i + 1);
                dst.effects.insert(at, e);
                added = crate::EffectSel::of(*c, &dst.effects, at);
                (n, took) = (n + 1, true);
                continue;
            }
            let over = chosen
                .as_ref()
                .filter(|sel| sel.clip == *c && sel.effect == id)
                .and_then(|sel| sel.index(&before.effects))
                .filter(|i| before.effects.get(*i).is_some_and(|x| !x.essential));
            match over.or_else(|| before.effects.iter().position(|x| x.effect == id && !x.essential)) {
                Some(index) => dst.effects[index] = e,
                None if is_attribute_effect(&e) => dst.effects.push(e),
                None => continue,
            }
            took = true;
            if *dst != before {
                n += 1;
            }
        }
        if !took {
            let kind = if copy.kind == TrackKind::Audio { "audio" } else { "video" };
            return Err(bad(
                CMD,
                if !open.is_empty() {
                    "the selected clips do not have the copied effect, and it cannot be added to a clip".to_string()
                } else {
                    format!("the copied effect is for {kind} clips: select one")
                },
            ));
        }
        Ok(n)
    })?;
    if added.is_some() {
        s.state.selected_effect = added;
    }
    Ok(json!({"effect": id, "clips": n, "skippedLocked": skipped}))
}

pub(super) fn remove_attributes(s: &mut Session, p: &Value) -> Result<Value> {
    let sel = attr_sel("edit.removeAttributes", p)?;
    let picked = with_links(s, &crate::commands::target_clips_p(s, p, "edit.removeAttributes")?.unwrap_or_else(|| s.state.selection.clone()));
    let targets = crate::commands::unlocked_effect_targets(s, &picked)?;
    let skipped = picked.len() - targets.len();
    let (frame, sizes) = clip_sizes(s, &targets)?;
    let n = s.edit_sequence("Remove Attributes", |q, _, _| {
        let mut n = 0;
        for c in &targets {
            let Some((_, it)) = q.find_item_mut(*c) else { continue };
            let before = it.clone();
            for (def, part) in &sel.intrinsic {
                if it.effect(def.id).is_some() {
                    let fresh = fresh_effect(def, frame, sizes.get(c).copied().unwrap_or(frame));
                    put_attributes(it, fresh.clone(), part, || fresh);
                }
            }
            it.effects.retain(|e| !(is_attribute_effect(e) && wants_effect(&sel, e)));
            if sel.markers {
                it.markers.clear();
            }
            if *it != before {
                n += 1;
            }
        }
        Ok(n)
    })?;
    Ok(json!({"clips": n, "skippedLocked": skipped}))
}
