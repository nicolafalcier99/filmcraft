//! Keyframe identities, selection and commands for Effect Controls.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};

use craft::behavior::{EditEvent, Selection, SelectionChange};
use craft::timeline::ui::{KeyEvents, KeyframeId, KeyframeInterpolation, KeyframeMark};
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _};
use craft::ui::display::Divider;
use craft::ui::menu::{Menu, MenuItem};
use filmcraft_engine::effect_order::effects_between;
use filmcraft_project::{ClipId, EffectInstance, Interpolation, ItemId, Param, Project, TrackItem};
use filmcraft_time::{FrameRate, Tick};
use serde_json::json;

use crate::{
    FilmcraftApp,
    state::{KeyframeRef, UiState},
};

/// Marks and their corresponding project references, in lane order.
#[derive(Clone, Debug, Default)]
pub(crate) struct LaneKeys {
    /// Marks drawn on the lane.
    pub marks: Vec<KeyframeMark>,
    /// Project reference for each mark.
    pub refs: Vec<KeyframeRef>,
}

/// A stable identity derived from the complete project reference.
pub(crate) fn key_id(r: &KeyframeRef) -> KeyframeId {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (r.clip, r.effect, r.mask, &r.param, r.time.0).hash(&mut h);
    KeyframeId::new(h.finish())
}

/// Builds the lane marks and their project references.
pub(crate) fn lane_keys(clip: ClipId, it: &TrackItem, effect: usize, mask: Option<usize>, param: &str, p: &Param) -> LaneKeys {
    let mut lane = LaneKeys::default();
    let mut keys: Vec<(Tick, Interpolation)> = p.lanes().iter().flat_map(|lane| &lane.keyframes).map(|k| (k.time, k.interp)).collect();
    if p.is_separated() {
        // one mark where X and Y both have a keyframe, of X's kind as `interp_at` has it
        keys.sort_by_key(|(time, _)| *time);
        keys.dedup_by_key(|(time, _)| *time);
    }
    for (time, interp) in keys {
        let r = KeyframeRef { clip: clip.0, effect, mask, param: param.to_owned(), time };
        let mark = KeyframeMark::new(key_id(&r), super::timeline_time_of(it, time), interpolation(interp));
        lane.marks.push(mark.key(time.0.to_string()));
        lane.refs.push(r);
    }
    lane
}

/// How the curve leaves the keyframe of `p` at `time`; of a point whose X and Y both have one there, X's.
pub(crate) fn interp_at(p: &Param, time: Tick) -> Option<Interpolation> {
    p.lanes().iter().flat_map(|lane| &lane.keyframes).find(|k| k.time == time).map(|k| k.interp)
}

/// The framework's interpolation of a project keyframe, for its lane mark and its graph key.
pub(crate) fn interpolation(interp: Interpolation) -> KeyframeInterpolation {
    match interp {
        Interpolation::Linear => KeyframeInterpolation::Linear,
        Interpolation::Hold => KeyframeInterpolation::Hold,
        Interpolation::Bezier => KeyframeInterpolation::Bezier,
        Interpolation::AutoBezier => KeyframeInterpolation::AutoBezier,
        Interpolation::ContinuousBezier => KeyframeInterpolation::ContinuousBezier,
        Interpolation::EaseIn => KeyframeInterpolation::EaseIn,
        Interpolation::EaseOut => KeyframeInterpolation::EaseOut,
    }
}

/// Applies a lane's or the graph's selection change to the selected keyframes; `refs` are the keys it was made over.
pub(crate) fn select(app: &mut FilmcraftApp, change: &SelectionChange<KeyframeId>, refs: &[KeyframeRef]) {
    let find = |id: KeyframeId| refs.iter().find(|r| key_id(r) == id).cloned();
    match change {
        SelectionChange::Set(ids) => app.ui.keyframe_selection = ids.iter().filter_map(|id| find(*id)).collect(),
        SelectionChange::Toggle(id) => {
            if let Some(r) = find(*id) {
                if let Some(i) = app.ui.keyframe_selection.iter().position(|k| *k == r) {
                    app.ui.keyframe_selection.remove(i);
                } else {
                    app.ui.keyframe_selection.push(r);
                }
            }
        }
        SelectionChange::Clear => app.ui.keyframe_selection.clear(),
        _ => {}
    }
}

/// The current project selection expressed as lane identities.
pub(crate) fn selection(app: &FilmcraftApp) -> Selection<KeyframeId> {
    let items: Vec<_> = app.ui.keyframe_selection.iter().map(key_id).collect();
    Selection::new(items.clone(), items.last().copied(), items.first().copied())
}

pub(crate) fn keyframe_exists(it: &TrackItem, k: &KeyframeRef) -> bool {
    let Some(e) = it.effects.get(k.effect) else { return false };
    filmcraft_engine::param_target::has_keyframe_at(e, k.mask, &k.param, k.time)
}

fn keyframe_disabled(it: &TrackItem, k: &KeyframeRef, ph: Tick, rate: FrameRate) -> bool {
    k.mask.is_none() && it.effects.get(k.effect).is_some_and(|e| param_disabled(it, e, &k.param, super::effect_time_now(it, ph, rate)))
}

// A key's time is part of its identity. Keep both sets of references for each move,
// without keeping the project snapshots alive or writing selection into the project.
#[derive(Default)]
pub(crate) struct KeyMoves {
    current: Weak<Project>,
    steps: Vec<KeyMove>,
    /// The last effect moved from Effect Controls, for what names an effect of its clip by its place.
    pub(crate) moved_effect: Option<EffectMove>,
}

/// Effect `from` of `clip` took the place of effect `to`, in the edit after revision `revision`.
pub(crate) struct EffectMove {
    pub revision: u64,
    pub clip: ClipId,
    pub from: usize,
    pub to: usize,
    /// The clip's effects before the move.
    pub before: Vec<EffectInstance>,
}

struct KeyMove {
    before: Weak<Project>,
    after: Weak<Project>,
    original: Vec<KeyframeRef>,
    moved: Vec<KeyframeRef>,
}

impl KeyMoves {
    /// Puts `moved` in place of the selected keys after the edit just made, which gave those keys new references, so
    /// that undoing and redoing that edit moves the selection along.
    pub(super) fn record(&mut self, session: &filmcraft_engine::Session, selected: &mut Vec<KeyframeRef>, moved: Vec<KeyframeRef>) {
        if moved != *selected
            && let Some(step) = session.history.undo.last()
        {
            // Consecutive nudges can evict history without ever leaving restore's fast path.
            self.discard_expired();
            self.current = Arc::downgrade(&session.project);
            self.steps.push(KeyMove { before: Arc::downgrade(&step.1), after: self.current.clone(), original: std::mem::take(selected), moved: moved.clone() });
        }
        *selected = moved;
    }

    fn discard_expired(&mut self) {
        self.steps.retain(|m| m.before.strong_count() > 0 && m.after.strong_count() > 0);
    }

    /// Takes the project as followed: what names an effect by its place is up to date with it.
    pub(super) fn seen(&mut self, session: &filmcraft_engine::Session) {
        self.current = Arc::downgrade(&session.project);
    }

    /// Follows the history steps made since the last call: the selected keys and the rows' kept states go with their
    /// effects where a step changed their order, or added or took away others.
    pub(super) fn restore(&mut self, session: &filmcraft_engine::Session, ui: &mut UiState) {
        let current = Arc::as_ptr(&session.project);
        if self.current.as_ptr() == current {
            return;
        }
        self.discard_expired();
        // followed with no recorded moves too: keys selected after an effect moved still go with it through undo
        let previous = std::mem::replace(&mut self.current, Arc::downgrade(&session.project));
        let Some(states) = states_since(session, &previous) else { return };
        for step in states.windows(2) {
            if let [from, to] = step {
                self.remap(session.state.active_sequence, from, to, ui);
            }
        }
    }

    fn remap(&self, seq: Option<ItemId>, from: &Arc<Project>, to: &Arc<Project>, ui: &mut UiState) {
        if let Some(seq) = seq {
            follow_rows(ui, |clip, effect| match effects_between(from, to, seq, ClipId(clip)).and_then(|(_, _, places)| places.get(effect).copied()) {
                Some(Some(place)) => Place::At(place),
                Some(None) => Place::Gone,
                None => Place::Kept,
            });
        }
        let selected = &mut ui.keyframe_selection;
        let (left, restored) = (Arc::as_ptr(from), Arc::as_ptr(to));
        for m in self.steps.iter().rev() {
            if left == m.after.as_ptr() && restored == m.before.as_ptr() && *selected == m.moved {
                selected.clone_from(&m.original);
                return;
            }
            if left == m.before.as_ptr() && restored == m.after.as_ptr() && *selected == m.original {
                selected.clone_from(&m.moved);
                return;
            }
        }
        // another selection than the recorded ones: its keys go with their effects
        let Some(seq) = seq else { return };
        selected.retain_mut(|key| {
            let place = effects_between(from, to, seq, ClipId(key.clip)).and_then(|(_, _, places)| places.get(key.effect).copied());
            key.effect = place.flatten().unwrap_or(key.effect);
            place != Some(None)
        });
    }
}

/// The project states from `seen` to the current one, one history step apart, both ends included; `None` when `seen`
/// has left the history.
pub(crate) fn states_since<'a>(session: &'a filmcraft_engine::Session, seen: &Weak<Project>) -> Option<Vec<&'a Arc<Project>>> {
    // A History panel jump can cross several steps between frames. Undo pushes the snapshots it leaves onto redo in
    // traversal order, and redo does the reverse. Start at the actual previous snapshot so an unrelated edit can't
    // replay a move.
    for stack in [&session.history.undo, &session.history.redo] {
        let Some(index) = stack.iter().rposition(|s| Arc::as_ptr(&s.1) == seen.as_ptr()) else { continue };
        return Some(stack.iter().skip(index).map(|s| &s.1).chain([&session.project]).collect());
    }
    None
}

/// Where an effect of a clip is after an edit.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    /// Where it was, or the edit does not tell.
    Kept,
    At(usize),
    /// The edit took it away.
    Gone,
}

/// The closed effects, closed groups and masks, open graphs and graph ranges of Effect Controls name their effect by
/// its index in the clip: `place` says where effect `index` of clip `clip` is now, and what an effect that is gone kept
/// goes with it. Keys of other panels, which the same lists hold, are left as they are.
pub(super) fn follow_rows(ui: &mut UiState, place: impl Fn(u64, usize) -> Place) {
    // the key's new name; `Some(None)` for a key whose effect is gone
    let renamed = |key: &str| -> Option<Option<String>> {
        let (kind, rest) = ["group:", "graph:", "mask:"].into_iter().find_map(|kind| Some((kind, key.strip_prefix(kind)?))).unwrap_or(("", key));
        let (clip, rest) = rest.split_once(':')?;
        let (index, tail) = rest.split_once(':').map_or((rest, None), |(index, tail)| (index, Some(tail)));
        // an effect's own row is `clip:index`; every other key has a kind before and a name after
        if kind.is_empty() != tail.is_none() {
            return None;
        }
        let (clip, index) = (clip.parse::<u64>().ok()?, index.parse::<usize>().ok()?);
        let to = match place(clip, index) {
            Place::At(to) if to != index => to,
            Place::Gone => return Some(None),
            Place::At(_) | Place::Kept => return None,
        };
        Some(Some(match tail {
            Some(tail) => format!("{kind}{clip}:{to}:{tail}"),
            None => format!("{clip}:{to}"),
        }))
    };
    // each key is renamed once, so two effects can change places
    for keys in [&mut ui.collapsed_fx, &mut ui.expanded_fx] {
        keys.retain_mut(|key| match renamed(key) {
            Some(Some(new)) => {
                *key = new;
                true
            }
            Some(None) => false,
            None => true,
        });
    }
    let moves: Vec<(String, Option<String>)> = ui.graph_ranges.keys().filter_map(|key| Some((key.clone(), renamed(key)?))).collect();
    let ranges: Vec<_> = moves.into_iter().filter_map(|(old, new)| ui.graph_ranges.remove(&old).and_then(|range| Some((new?, range)))).collect();
    ui.graph_ranges.extend(ranges);
}

/// Removes keys that no longer exist or cannot be selected on the displayed clips.
pub(crate) fn prune(app: &mut FilmcraftApp, clips: &[ClipId]) {
    app.key_moves.restore(&app.session, &mut app.ui);
    let ph = app.session.playhead();
    let rate = app.session.sequence_rate();
    let Some(seq) = app.session.active_sequence() else {
        app.ui.keyframe_selection.clear();
        return;
    };
    let retained: Vec<_> = app
        .ui
        .keyframe_selection
        .iter()
        .filter(|k| {
            clips.contains(&ClipId(k.clip))
                && seq.find_item(ClipId(k.clip)).is_some_and(|(_, it)| keyframe_exists(it, k) && !keyframe_disabled(it, k, ph, rate))
        })
        .cloned()
        .collect();
    app.ui.keyframe_selection = retained;
}

/// Delete the same editable keys whether the lane or the panel received the shortcut.
pub(crate) fn delete_selection(app: &mut FilmcraftApp) {
    let clips: Vec<_> = super::selected_clips(app).iter().map(|(clip, _, _)| *clip).collect();
    prune(app, &clips);
    if !app.ui.keyframe_selection.is_empty() {
        match app.session.execute("effects.deleteKeyframes", json!({"keyframes": app.ui.keyframe_selection})) {
            Ok(_) => app.ui.keyframe_selection.clear(),
            Err(error) => app.ui.status = error.to_string(),
        }
    }
}

/// Applies only the key events reported by this pass. When `copy` (Alt held for the
/// drag) a commit duplicates the selected keys instead of moving them, as in Premiere's
/// Effect Controls: originals stay, the drop creates copies, one undo step selects the copies.
pub(crate) fn apply(app: &mut FilmcraftApp, keys: &KeyEvents, refs: &[KeyframeRef], copy: bool) {
    let find = |id: KeyframeId| refs.iter().find(|r| key_id(r) == id).cloned();
    if let Some(change) = &keys.select {
        select(app, change, refs);
    }
    if let Some(r) = keys.clicked.and_then(find)
        && let Some((_, it)) = app.session.active_sequence().and_then(|s| s.find_item(ClipId(r.clip)))
    {
        // to the frame the keyframe belongs to, which can be the one after it: there the button and a value find it
        let rate = app.session.sequence_rate();
        let time = rate.tick_of(it.key_clock(app.session.playhead(), rate).frame_of(r.time));
        if let Err(e) = app.session.execute("playhead.set", json!({"time": time.0})) {
            app.ui.status = e.to_string();
        }
    }
    if keys.delete {
        delete_selection(app);
        return;
    }
    if let Some(event) = &keys.delta {
        super::live_keys::follow(app, event, copy);
        // A row may have become disabled during the gesture.
        let clips: Vec<_> = super::selected_clips(app).iter().map(|(clip, _, _)| *clip).collect();
        prune(app, &clips);
        let (is_commit, after) = match event {
            EditEvent::Commit { after, .. } => (true, *after),
            EditEvent::Set { after, .. } => (false, *after),
            _ => return,
        };
        if after == Tick::ZERO || app.ui.keyframe_selection.is_empty() {
            return;
        }
        let mut params = json!({"keyframes": app.ui.keyframe_selection, "delta": after.0});
        // Keyboard nudges (Set) always move: only a drag commit copies, so Alt held for a
        // nudge does not duplicate keys.
        let duplicate = copy && is_commit;
        if duplicate {
            params["copy"] = json!(true);
        }
        match app.session.execute("effects.moveKeyframes", params) {
            Ok(result) => {
                if let Ok(selection) = serde_json::from_value::<Vec<KeyframeRef>>(result["keyframes"].clone()) {
                    if duplicate {
                        app.ui.keyframe_selection = selection;
                    } else {
                        app.key_moves.record(&app.session, &mut app.ui.keyframe_selection, selection);
                    }
                }
            }
            Err(e) => app.ui.status = e.to_string(),
        }
    }
}

/// Selects the keyframes an engine command names in its reply, as the edit before it left the selection to undo.
pub(crate) fn select_named(app: &mut FilmcraftApp, done: &serde_json::Value) {
    if let Ok(named) = serde_json::from_value::<Vec<KeyframeRef>>(done["keyframes"].clone()) {
        app.key_moves.record(&app.session, &mut app.ui.keyframe_selection, named);
    }
}

/// Copies `keyframes`, the engine's references. Their name goes to the system clipboard as text, as a copied effect's does:
/// a picture another app copied before is then older than our copy, and Paste in the Timeline leaves it out.
pub(crate) fn copy(app: &mut FilmcraftApp, ctx: &egui::Context, keyframes: &serde_json::Value) -> Result<serde_json::Value, String> {
    let done = app.session.execute("effects.copyKeyframes", json!({"keyframes": keyframes})).map_err(|e| e.to_string());
    match &done {
        Ok(_) => {
            craft::ui::runtime::commands::ClipboardHandle::of(ctx).put(&[craft::ui::runtime::commands::ClipItem::Text(tl!("Keyframes").to_string().into())])
        }
        Err(e) => app.ui.status = e.clone(),
    }
    done
}

/// Pastes the copied keyframes and selects them, here and on the Timeline's Volume lines.
pub(crate) fn paste(app: &mut FilmcraftApp) -> Result<serde_json::Value, String> {
    let done = app.session.execute("effects.pasteKeyframes", json!({})).map_err(|e| e.to_string());
    match &done {
        Ok(done) => {
            select_named(app, done);
            crate::panels::timeline::line_keys::select_named(app, done);
        }
        Err(e) => app.ui.status = e.clone(),
    }
    done
}

/// Opens the interpolation and deletion menu for a lane key.
pub(crate) fn key_menu(app: &mut FilmcraftApp, ui: &mut egui::Ui, opener: &egui::Response, target: &KeyframeRef, current: Interpolation) {
    let mut params = json!({"clip": target.clip, "effect": target.effect, "param": target.param, "mediaTime": target.time.0});
    if let Some(mask) = target.mask {
        params["mask"] = json!(mask);
    }
    // A selected keyframe stands for the whole selection, as when dragging it (#1916): Clear acts on this key
    // only, the interpolation rows act on all.
    let selected = if app.ui.keyframe_selection.contains(target) { json!({"keyframes": app.ui.keyframe_selection}) } else { params.clone() };
    Menu::context(tl!("Keyframe"), opener).show(ui, |ui, _| {
        if MenuItem::new(tl!("Copy")).automation_key("effectControls.keyframeMenu.copy").show(ui).ran {
            let picked = if app.ui.keyframe_selection.contains(target) { app.ui.keyframe_selection.clone() } else { vec![target.clone()] };
            let _ = copy(app, ui.ctx(), &json!(picked));
        }
        let pastes = app.session.state.keyframe_clipboard.is_some();
        if MenuItem::new(tl!("Paste")).enabled(pastes).automation_key("effectControls.keyframeMenu.paste").show(ui).ran {
            let _ = paste(app);
        }
        // one keyframe alone stands for its whole curve
        let several = app.ui.keyframe_selection.len() > 1 && app.ui.keyframe_selection.contains(target);
        let label = if several { tl!("Reverse Keyframes") } else { tl!("Reverse All Keyframes") };
        if MenuItem::new(label).automation_key("effectControls.keyframeMenu.reverse").show(ui).ran {
            let picked = if several { app.ui.keyframe_selection.clone() } else { vec![target.clone()] };
            match app.session.execute("effects.reverseKeyframes", json!({"keyframes": picked, "all": !several})) {
                Ok(done) => select_named(app, &done),
                Err(e) => app.ui.status = e.to_string(),
            }
        }
        Divider::horizontal().show(ui);
        if MenuItem::new(tl!("Clear")).automation_key("effectControls.keyframeMenu.clear").show(ui).ran
            && let Err(e) = app.session.execute("effects.deleteKeyframe", params.clone())
        {
            app.ui.status = e.to_string();
        }
        Divider::horizontal().show(ui);
        for (label, name, interpolation) in [
            (tl!("Linear"), "linear", Interpolation::Linear),
            (tl!("Bezier"), "bezier", Interpolation::Bezier),
            (tl!("Auto Bezier"), "autoBezier", Interpolation::AutoBezier),
            (tl!("Continuous Bezier"), "continuousBezier", Interpolation::ContinuousBezier),
            (tl!("Hold"), "hold", Interpolation::Hold),
            (tl!("Ease In"), "easeIn", Interpolation::EaseIn),
            (tl!("Ease Out"), "easeOut", Interpolation::EaseOut),
        ] {
            if name == "easeIn" {
                Divider::horizontal().show(ui);
            }
            if MenuItem::new(label).automation_key(format!("effectControls.keyframeMenu.{name}")).check(current == interpolation).show(ui).ran {
                let mut p = selected.clone();
                p["interpolation"] = json!(name);
                if let Err(e) = app.session.execute("effects.setInterpolation", p) {
                    app.ui.status = e.to_string();
                }
            }
        }
    });
}

/// Keep value editing, key selection and keyframe gestures in sync for inactive parameters.
pub(crate) fn param_disabled(it: &TrackItem, e: &EffectInstance, param: &str, mt: Tick) -> bool {
    if e.effect == "vr_color_gradients" {
        return filmcraft_project::effect::VR_GRADIENT_POINTS[e.vr_gradient_point_count()..].iter().any(|ids| ids.contains(&param));
    }
    if e.effect == "color_key" {
        return !e.param_applies(param);
    }
    if e.effect == "turbulent_displace" && param == "cycle_revs" {
        return !e.param("cycle").and_then(|p| p.value.as_bool()).unwrap_or(false);
    }
    uniform_scale_ignores(it, e, param, mt) || closed_shutter_ignores(e, param)
}

/// Whether a shutter angle does nothing because its shutter is switched off: Motion's.
fn closed_shutter_ignores(e: &EffectInstance, param: &str) -> bool {
    use filmcraft_project::effect::{MOTION_BLUR, SHUTTER_ANGLE};
    e.effect == "motion" && param == SHUTTER_ANGLE && !e.param(MOTION_BLUR).and_then(|p| p.value.as_bool()).unwrap_or(false)
}

/// Whether Scale Width is ignored, using the same Uniform Scale value as the renderer.
/// Motion reads the stored value and defaults to on; Transform reads the stored value and
/// defaults to off. Graphic layers evaluate keyframes at graphic time and use the definition's
/// default when the parameter is missing.
pub(crate) fn uniform_scale_ignores(it: &TrackItem, e: &EffectInstance, param: &str, mt: Tick) -> bool {
    if param != "scale_width" {
        return false;
    }
    let uniform = e.param("uniform_scale");
    if filmcraft_project::graphic::is_layer(e) {
        let t = filmcraft_render::graphic_clip::graphic_time(it, mt).0;
        let value = match uniform {
            Some(p) => Some(p.value_at(t)),
            None => e.def().and_then(|d| d.param("uniform_scale")).map(|d| d.default.clone()),
        };
        return value.and_then(|v| v.as_bool()).unwrap_or(false);
    }
    uniform.and_then(|p| p.value.as_bool()).unwrap_or(e.effect == "motion")
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_engine::param_target;
    use filmcraft_project::ParamValue;

    /// X and Y with their own keyframes share the lane of Position: one mark for each time that has a keyframe, of the
    /// kind the menu shows for it. A keyframe is there for the selection where the curve it stands on has it.
    #[test]
    fn a_lane_of_x_and_y_marks_each_time_once() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let mut it = session.active_sequence().unwrap().video_tracks[0].items[0].clone();
        let motion = it.effects.iter().position(|e| e.effect == "motion").unwrap();
        let point = it.effects[motion].param_mut("position").unwrap();
        let at = |seconds: i64| Tick::from_seconds_f64(seconds as f64);
        for seconds in [1, 3] {
            point.put_keyframe(at(seconds), ParamValue::Vec2(filmcraft_geom::Vec2::new(100.0 * seconds as f64, 50.0)));
        }
        assert!(point.separate());
        let [x, y] = point.lanes_mut() else { panic!("X and Y") };
        x.put_keyframe(at(4), ParamValue::Float(10.0));
        y.put_keyframe(at(2), ParamValue::Float(20.0));
        y.set_interpolation(0, Interpolation::Hold);
        let e = &it.effects[motion];
        let point = &e.params["position"];
        let lane = lane_keys(it.id, &it, motion, None, "position", point);
        assert_eq!(lane.refs.iter().map(|r| r.time).collect::<Vec<_>>(), [1, 2, 3, 4].map(at));
        let kinds = |time: Tick| interp_at(point, time).map(interpolation);
        assert!(lane.marks.iter().zip(&lane.refs).all(|(mark, r)| Some(mark.interpolation) == kinds(r.time)));
        assert_eq!(kinds(at(1)), Some(KeyframeInterpolation::Linear), "X's, where Y holds");
        for id in ["position", "position.x", "position.y", "position.z", "scale", "nothing"] {
            for seconds in 0..=5 {
                let read = param_target::read(e, None, id).is_some_and(|p| p.has_keyframe_at(at(seconds)));
                assert_eq!(param_target::has_keyframe_at(e, None, id, at(seconds)), read, "{id} at {seconds}");
            }
        }
    }

    #[test]
    fn consecutive_nudges_release_selections_evicted_from_history() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let clip = session.active_sequence().unwrap().video_tracks[0].items[0].id;
        session.execute("timeline.select", json!({"clips": [clip.0]})).unwrap();
        let frame = session.sequence_rate().frame_duration();
        let key = session.execute("effects.addKeyframe", json!({"clip": clip.0, "effect": "motion", "param": "scale", "time": frame.0})).unwrap();
        let time = Tick(key["mediaTime"].as_i64().unwrap());
        let it = session.active_sequence().unwrap().find_item(clip).unwrap().1;
        let effect = it.effects.iter().position(|e| e.effect == "motion").unwrap();
        session.history.undo.clear();
        session.history.limit = 2;
        let mut app = FilmcraftApp::new(session, &egui::Context::default());
        app.ui.keyframe_selection.push(KeyframeRef { clip: clip.0, effect, param: "scale".into(), mask: None, time });
        let mut events = KeyEvents::default();
        for delta in [frame, -frame, frame, -frame] {
            events.delta = Some(EditEvent::set(craft::behavior::Mixed::Same(Tick::ZERO), delta, "Nudge".into(), None));
            apply(&mut app, &events, &[], false);
        }
        assert_eq!(app.session.history.undo.len(), 2);
        assert_eq!(app.key_moves.steps.len(), app.session.history.undo.len());
        app.session.undo().unwrap();
        prune(&mut app, &[clip]);
        assert_eq!(app.ui.keyframe_selection[0].time, time + frame);
    }
}
