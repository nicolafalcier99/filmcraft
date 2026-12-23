//! The selected keyframes of the clips' Volume lines, which move and are deleted together.
//!
//! The Timeline reports the picks ([`TimelineEdit::SelectLineKeys`]) and which selected keyframe the pointer drags; this
//! module keeps the selection and gives every selected keyframe the same step in time and in decibels. A keyframe is
//! named by its clip and its media time, so it stays selected when the clip moves.
//!
//! [`TimelineEdit::SelectLineKeys`]: craft::timeline::ui::TimelineEdit::SelectLineKeys

use craft::behavior::{EditEvent, GestureId, Mixed, SelectionChange};
use craft::timeline::ui::{LineKey, LineOwner, ValueLineEdit};
use filmcraft_project::{ClipId, ItemId, TrackItem};
use filmcraft_time::Tick;
use serde_json::{Value, json};

use crate::FilmcraftApp;
use crate::panels::mixer::{FADER_RANGE, FADER_SCALE};
use crate::panels::timeline_volume::{VolumesDrag, all_keys};

/// A keyframe of a clip's Volume: the clip and the keyframe's media time.
type Key = (ClipId, Tick);

/// The selected keyframes and their running drag.
#[derive(Default)]
pub(crate) struct LineKeys {
    keys: Vec<Key>,
    /// The document (`Session::document_epoch`), the sequence and the clip selection they were picked in. Another one of
    /// any ends the selection, so Delete never takes keyframes picked before the clip that is selected now.
    picked_in: (u64, Option<ItemId>, Vec<ClipId>),
    /// The keyframes as the last drag took them and as it left them: undo and redo bring the selection along.
    moved: Option<(Vec<Key>, Vec<Key>)>,
    drag: Option<Drag>,
    /// The Delete key took keyframes and may still be down.
    deleting: bool,
}

/// A running drag of one of several selected keyframes.
struct Drag {
    id: GestureId,
    /// Where the dragged keyframe stood in the sequence.
    from: Tick,
    /// The keyframes as they were, each with the place of the Volume effect in its clip.
    keys: Vec<(Key, usize)>,
    /// How far they can go back and forth together: until one of them would reach a keyframe that is not selected.
    room: (Tick, Tick),
    /// Their levels, which change by the same decibels.
    levels: VolumesDrag,
}

fn here(app: &FilmcraftApp) -> (u64, Option<ItemId>, Vec<ClipId>) {
    let state = &app.session.state;
    (app.session.document_epoch, state.active_sequence, state.selection.clone())
}

fn clip(app: &FilmcraftApp, clip: ClipId) -> Option<&TrackItem> {
    app.session.active_sequence()?.find_item(clip).map(|(_, it)| it)
}

fn exists(app: &FilmcraftApp, (of, media): &Key) -> bool {
    clip(app, *of).is_some_and(|it| all_keys(it).any(|key| key.media == *media))
}

/// The selected keyframes, none when the selection has ended or the Timeline leaves keyframes out: zoomed out past
/// them, or on a small track.
pub(super) fn selected(app: &FilmcraftApp) -> &[Key] {
    let held = &app.line_keys;
    let (document, sequence, clips) = &held.picked_in;
    let state = &app.session.state;
    let ends = (*document, *sequence) != (app.session.document_epoch, state.active_sequence) || *clips != state.selection;
    let small = app.ui.timeline.audio_track_h < super::SMALL_TRACK_BELOW;
    if ends || small || super::keys_hidden(app) { &[] } else { &held.keys }
}

/// The selected keyframes as the Timeline names them: by the time they stand at.
pub(super) fn shown(app: &FilmcraftApp) -> Vec<LineKey> {
    let at = |(of, media): &Key| {
        let key = all_keys(clip(app, *of)?).find(|key| key.media == *media)?;
        Some(LineKey::new(LineOwner::Clip(craft::timeline::ClipId(of.0)), key.at))
    };
    selected(app).iter().filter_map(at).collect()
}

/// Forgets the keyframes that are gone, once per pass before the Timeline is shown. After an undo or a redo of their last
/// drag the selection is on them where they are again.
pub(super) fn follow(app: &mut FilmcraftApp) {
    if app.line_keys.keys.is_empty() || app.line_keys.keys.iter().all(|key| exists(app, key)) {
        return;
    }
    let held = &app.line_keys;
    let other = held.moved.as_ref().and_then(|(before, after)| match () {
        () if held.keys == *after => Some(before),
        () if held.keys == *before => Some(after),
        () => None,
    });
    app.line_keys.keys = match other.filter(|keys| keys.iter().all(|key| exists(app, key))) {
        Some(keys) => keys.clone(),
        None => held.keys.iter().filter(|key| exists(app, key)).copied().collect(),
    };
}

/// Ends the selection: something else was picked.
pub(crate) fn clear(app: &mut FilmcraftApp) {
    app.line_keys.keys.clear();
}

/// Applies a pick. A track's own line has no such selection: a pick of one of its keyframes ends the clips'.
pub(super) fn select(app: &mut FilmcraftApp, change: &SelectionChange<LineKey>) {
    let named = |key: &LineKey| match key.line {
        LineOwner::Clip(of) => {
            let of = ClipId(of.0);
            all_keys(clip(app, of)?).find(|k| k.shown && k.at == key.at).map(|k| (of, k.media))
        }
        _ => None,
    };
    let keys = match change {
        SelectionChange::Set(keys) => keys.iter().filter_map(named).collect(),
        SelectionChange::Toggle(key) => {
            let Some(key) = named(key) else { return };
            let mut keys = selected(app).to_vec();
            match keys.iter().position(|k| *k == key) {
                Some(n) => drop(keys.remove(n)),
                None => keys.push(key),
            }
            keys
        }
        _ => Vec::new(),
    };
    app.line_keys.picked_in = here(app);
    app.line_keys.keys = keys;
}

/// Whether `edit` of the line of `owner` is of several selected keyframes, and then does it: the drag of one of them,
/// or its Delete. Any other edit is the line's own.
pub(super) fn edit(app: &mut FilmcraftApp, owner: LineOwner, event: &EditEvent<ValueLineEdit>) -> bool {
    match event {
        EditEvent::Begin { id, before: Mixed::Same(ValueLineEdit::MoveKey { from, position, .. }), .. } => {
            // one left by a drag whose lane went away under the pointer
            app.line_keys.drag = None;
            let Some(drag) = named(app, owner, *from).and_then(|lead| begin(app, *id, lead, *position)) else { return false };
            app.line_keys.drag = Some(drag);
            crate::value_edit::track(app, event);
            true
        }
        EditEvent::Set { after: ValueLineEdit::DeleteKey { at, .. }, .. } => {
            let taken = named(app, owner, *at).is_some();
            if taken {
                delete(app);
            }
            taken
        }
        _ => {
            let Some(drag) = app.line_keys.drag.take_if(|drag| event.id() == Some(drag.id)) else { return false };
            let before: Vec<Key> = drag.keys.iter().map(|(key, _)| *key).collect();
            match event {
                EditEvent::Update { value: ValueLineEdit::MoveKey { to, position, .. }, .. } => {
                    update(app, &drag, *to, *position);
                    app.line_keys.drag = Some(drag);
                }
                EditEvent::Commit { .. } => {
                    crate::value_edit::track(app, event);
                    app.line_keys.moved = Some((before, app.line_keys.keys.clone()));
                }
                _ => {
                    crate::value_edit::track(app, event);
                    app.line_keys.keys = before;
                }
            }
            true
        }
    }
}

/// The keyframe at `at` of the line of `owner`, when it is one of several selected ones.
fn named(app: &FilmcraftApp, owner: LineOwner, at: Tick) -> Option<Key> {
    let LineOwner::Clip(of) = owner else { return None };
    let of = ClipId(of.0);
    let keys = selected(app);
    let key = all_keys(clip(app, of)?).find(|key| key.shown && key.at == at && keys.contains(&(of, key.media)))?;
    (keys.len() > 1).then_some((of, key.media))
}

/// The drag of the selected keyframes that starts on `lead` with the pointer at `position` of its line. The keyframes on a
/// locked track stay where they are.
fn begin(app: &FilmcraftApp, id: GestureId, lead: Key, position: f32) -> Option<Drag> {
    let seq = app.session.active_sequence()?;
    let picked = selected(app);
    let (mut from, mut room) = (Tick::ZERO, (Tick(i64::MIN), Tick(i64::MAX)));
    let (mut dragged, mut levels) = (Vec::new(), Vec::new());
    for track in seq.audio_tracks.iter().filter(|track| !track.locked) {
        let step = super::audio_units::grid(app, seq, track.id).unwrap_or(seq.settings.frame_rate).frame_duration();
        for it in &track.items {
            let is_picked = |media: Tick| picked.contains(&(it.id, media));
            if !picked.iter().any(|(of, _)| *of == it.id) {
                continue;
            }
            let Some(effect) = it.effects.iter().position(|e| e.effect == "volume") else { continue };
            let mut keys: Vec<_> = all_keys(it).collect();
            keys.sort_by_key(|key| key.at);
            for (n, key) in keys.iter().enumerate().filter(|(_, key)| is_picked(key.media)) {
                // the nearest keyframe on each side that does not come along; one closer than a step gives no room
                if let Some(other) = keys[..n].iter().rfind(|other| !is_picked(other.media)) {
                    room.0 = room.0.max((other.at + step - key.at).min(Tick::ZERO));
                }
                if let Some(other) = keys[n + 1..].iter().find(|other| !is_picked(other.media)) {
                    room.1 = room.1.min((other.at - step - key.at).max(Tick::ZERO));
                }
                if (it.id, key.media) == lead {
                    from = key.at;
                }
                dragged.push(((it.id, key.media), effect));
                levels.push((it.id, (Some(key.media), key.level)));
            }
        }
    }
    let level = FADER_SCALE.value_at(&FADER_RANGE, f64::from(position));
    Some(Drag { id, from, keys: dragged, room, levels: VolumesDrag::of_levels(&app.session, id, lead.0, level, levels) })
}

/// Moves the keyframes of `drag` from where they were at its start: the dragged one to `to` and `position`, the others by
/// as much. The step before is taken back first, so the drag is one undo step and nothing adds up on the way.
fn update(app: &mut FilmcraftApp, drag: &Drag, to: Tick, position: f32) {
    if let Some(mark) = app.edit_marks.get(&drag.id).cloned() {
        app.session.revert_to(mark);
    }
    app.line_keys.keys = drag.keys.iter().map(|(key, _)| *key).collect();
    let step = (to - drag.from).clamp(drag.room.0, drag.room.1);
    let level = FADER_SCALE.value_at(&FADER_RANGE, f64::from(position));
    let raised = drag.levels.change(level) != 0.0;
    if step == Tick::ZERO && !raised {
        return;
    }
    let mut params = json!({"keyframes": named_params(&drag.keys), "delta": step.0});
    if raised {
        params["values"] = drag.levels.moved_by(level, true).map(|(_, _, value)| Value::from(value)).collect();
    }
    match app.session.execute("effects.moveKeyframes", params) {
        Ok(done) => {
            let times = done["keyframes"].as_array().into_iter().flatten().map(|key| key["time"].as_i64());
            for (key, time) in app.line_keys.keys.iter_mut().zip(times) {
                key.1 = time.map_or(key.1, Tick);
            }
        }
        Err(error) => app.ui.status = error.to_string(),
    }
}

/// `keys` as the engine's keyframe commands name them.
fn named_params(keys: &[(Key, usize)]) -> Value {
    keys.iter().map(|((of, media), effect)| json!({"clip": of.0, "effect": effect, "param": "level", "time": media.0})).collect()
}

/// What the engine's keyframe commands are given for the selected keyframes, `None` with none selected. The keyframes on a
/// locked track stay.
fn params(app: &FilmcraftApp) -> Option<Value> {
    let seq = app.session.active_sequence()?;
    let of = |key: &Key| {
        let (track, it) = seq.find_item(key.0)?;
        let open = seq.track(track).is_some_and(|track| !track.locked) && exists(app, key);
        Some((*key, it.effects.iter().position(|e| e.effect == "volume").filter(|_| open)?))
    };
    let keys: Vec<_> = selected(app).iter().filter_map(of).collect();
    (!keys.is_empty()).then(|| json!({"keyframes": named_params(&keys)}))
}

/// The keyframes Copy and Cut take in the Timeline: the selected ones.
pub(crate) fn picked(app: &FilmcraftApp) -> Option<Value> {
    params(app).map(|mut params| params["keyframes"].take())
}

/// Selects the Volume keyframes an engine command names in its reply.
pub(crate) fn select_named(app: &mut FilmcraftApp, done: &Value) {
    let named = |key: &Value| (key["param"] == "level").then_some((ClipId(key["clip"].as_u64()?), Tick(key["time"].as_i64()?)));
    let keys: Vec<Key> = done["keyframes"].as_array().into_iter().flatten().filter_map(named).filter(|key| exists(app, key)).collect();
    app.line_keys.picked_in = here(app);
    app.line_keys.keys = keys;
}

/// Runs the curves the menu of a keyframe names backwards. The selected ones stay selected.
pub(crate) fn reverse(app: &mut FilmcraftApp, params: Value) -> Result<Value, String> {
    let before = selected(app).to_vec();
    let done = app.session.execute("effects.reverseKeyframes", params).map_err(|e| e.to_string())?;
    if before.len() > 1 {
        select_named(app, &done);
        app.line_keys.moved = Some((before, app.line_keys.keys.clone()));
    }
    Ok(done)
}

/// What the menu of the keyframe at `at` gives its commands when that is one of several selected ones: they take all.
pub(super) fn menu_keys(app: &FilmcraftApp, owner: LineOwner, at: Tick) -> Option<Value> {
    named(app, owner, at).and_then(|_| params(app))
}

/// Deletes the selected keyframes.
pub(crate) fn delete(app: &mut FilmcraftApp) {
    let Some(params) = params(app) else { return };
    app.line_keys.deleting = true;
    match app.session.execute("effects.deleteKeyframes", params) {
        Ok(_) => clear(app),
        Err(error) => app.ui.status = error.to_string(),
    }
}

/// The Delete key in the Timeline, `repeat` while it is held: it deletes the selected keyframes, not the clip they are
/// on. Whether it was theirs; the repeats of a press that took keyframes are, so holding the key takes no clip either.
pub(crate) fn delete_key(app: &mut FilmcraftApp, repeat: bool) -> bool {
    if repeat {
        return app.line_keys.deleting;
    }
    app.line_keys.deleting = false;
    delete(app);
    app.line_keys.deleting
}

/// What the tip of the running drag `gesture` of several keyframes reads with the dragged one at `position`: the decibels
/// they all change by.
pub(super) fn change(app: &FilmcraftApp, gesture: Option<GestureId>, position: f32) -> Option<f64> {
    let drag = app.line_keys.drag.as_ref().filter(|drag| gesture == Some(drag.id))?;
    Some(drag.levels.change(FADER_SCALE.value_at(&FADER_RANGE, f64::from(position))))
}
