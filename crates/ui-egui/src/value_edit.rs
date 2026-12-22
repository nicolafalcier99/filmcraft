//! Value gestures as undo steps: one gesture is one undo step, however many updates it sends.

use craft::behavior::EditEvent;
use filmcraft_time::Tick;
use serde_json::Value;

use crate::FilmcraftApp;

/// Runs one edit event of a value gesture through `command`. Begin records `session.undo_mark()`
/// and runs the command with `begin: true, merge: merge_key`; Update runs it with
/// `merge: merge_key`; Commit forgets the mark; Cancel (Escape) reverts to the mark with no undo
/// step. A `Set` is a step of its own: the command runs once, unmerged. So is a Commit whose
/// gesture this never began (a caller that passes on only the committed value, as a text field
/// submitted with Enter): its value is the edit, where a begun gesture's commit only ends it.
///
/// `params` carries no `merge` or `begin` key; the gesture owns both.
pub(crate) fn run<V>(app: &mut FilmcraftApp, event: &EditEvent<V>, command: &str, params: Value, merge_key: &str) -> Result<Value, String> {
    let commit_only = matches!(event, EditEvent::Commit { id, .. } if !app.edit_marks.contains_key(id));
    track(app, event);
    let (merge, begin) = match event {
        EditEvent::Begin { .. } => (true, true),
        EditEvent::Update { .. } => (true, false),
        EditEvent::Set { .. } => (false, false),
        EditEvent::Commit { .. } if commit_only => (false, false),
        _ => return Ok(Value::Null),
    };
    let Value::Object(mut params) = params else {
        return Err(format!("{command}: the parameters must be an object"));
    };
    if merge {
        params.insert("merge".into(), Value::from(merge_key));
        params.insert("begin".into(), Value::from(begin));
    }
    app.session.execute(command, Value::Object(params)).map_err(|e| e.to_string())
}

/// Records the undo mark of a gesture without running a command: Begin records the mark under
/// the gesture id, Commit forgets it, Cancel reverts to it. `run` is built on it.
///
/// A cancel because the document moved under the gesture (an undo, a change by the app) only
/// forgets the mark: a revert would take that change back too.
pub(crate) fn track<V>(app: &mut FilmcraftApp, event: &EditEvent<V>) {
    match event {
        EditEvent::Begin { id, .. } => {
            let mark = app.session.undo_mark();
            app.edit_marks.insert(*id, mark);
        }
        EditEvent::Commit { id, .. } => {
            app.edit_marks.remove(id);
        }
        EditEvent::Cancel { id, reason, .. } => {
            if let Some(mark) = app.edit_marks.remove(id)
                && !reason.document_moved()
            {
                app.session.revert_to(mark);
            }
        }
        _ => {}
    }
}

/// Where the project and the playhead stand: a proposal holds while both are where its edit left them.
pub(crate) type Moment = (u64, Tick);

pub(crate) fn moment(app: &FilmcraftApp) -> Moment {
    (app.session.revision, app.session.playhead())
}

/// The state a control is given while it is dragged: what the drag proposed, as long as the project and the playhead are
/// where its last edit left them. A keyframe that stands beside the playhead's frame takes the edit, so what is seen on
/// the frame can lie a little beside the proposal or stay as it was, and a given state other than the proposal ends a
/// drag.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Proposed<T> {
    left: Moment,
    state: T,
}

impl<T: Clone + Send + Sync + 'static> Proposed<T> {
    /// What the drag kept under `id` proposed, while that holds at `now`.
    pub(crate) fn held(now: Moment, ctx: &egui::Context, id: egui::Id) -> Option<T> {
        ctx.data(|d| d.get_temp::<Self>(id)).filter(|kept| kept.left == now).map(|kept| kept.state)
    }

    /// Keeps the `state` that `event` proposes under `id`, after its edit was made; the end of the drag drops it.
    pub(crate) fn keep<V>(app: &FilmcraftApp, ctx: &egui::Context, id: egui::Id, event: &EditEvent<V>, state: T) {
        let runs = matches!(event, EditEvent::Begin { .. } | EditEvent::Update { .. });
        let left = moment(app);
        ctx.data_mut(|d| {
            if runs {
                d.insert_temp(id, Self { left, state });
            } else {
                d.remove::<Self>(id);
            }
        });
    }
}

/// The value to give the control `id`: its own proposal while its drag's edit is the last one ([`Proposed`]), else
/// `seen`, the value at the playhead.
pub(crate) fn given<T: Clone + Send + Sync + 'static>(now: Moment, ctx: &egui::Context, id: egui::Id, seen: T) -> T {
    Proposed::held(now, ctx, id).unwrap_or(seen)
}

/// Keeps what `event` of the control `id` proposes for [`given`], after its edit was made.
pub(crate) fn keep<T: Clone + Send + Sync + 'static>(app: &FilmcraftApp, ctx: &egui::Context, id: egui::Id, event: &EditEvent<T>) {
    let state = match event {
        EditEvent::Begin { before, .. } => before.same(),
        _ => event.value(),
    };
    if let Some(state) = state {
        Proposed::keep(app, ctx, id, event, state.clone());
    } else if event.landed().is_some() || matches!(event, EditEvent::Cancel { .. }) {
        ctx.data_mut(|d| d.remove::<Proposed<T>>(id));
    }
}

/// The coordinate of a point that the control `id` does not change, for its `event` with the playhead at `playhead`: `seen`
/// as the drag came to that frame, as long as the playhead stays there. What the frame shows of it can move while a
/// keyframe beside the frame takes the drag, and only the value from before says that this one stays. On another frame
/// that value would be a change: there it is `seen` anew.
pub(crate) fn other_coordinate<V>(ctx: &egui::Context, id: egui::Id, event: &EditEvent<V>, seen: f64, playhead: Tick) -> f64 {
    let id = id.with("other coordinate");
    ctx.data_mut(|d| {
        let kept = d.get_temp::<(Tick, f64)>(id).filter(|(at, _)| *at == playhead).map(|(_, value)| value);
        match event {
            EditEvent::Begin { .. } => {
                d.insert_temp(id, (playhead, seen));
                seen
            }
            EditEvent::Update { .. } => {
                let value = kept.unwrap_or(seen);
                d.insert_temp(id, (playhead, value));
                value
            }
            _ => {
                d.remove::<(Tick, f64)>(id);
                kept.unwrap_or(seen)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use craft::behavior::{CancelReason, GestureId, Mixed};
    use serde_json::json;

    use super::*;

    fn begin(id: u64) -> EditEvent<f64> {
        EditEvent::begin(GestureId::new(id), Mixed::Same(100.0), "Opacity".into(), None)
    }

    fn update(id: u64, value: f64) -> EditEvent<f64> {
        EditEvent::update(GestureId::new(id), value)
    }

    fn commit(id: u64, after: f64) -> EditEvent<f64> {
        EditEvent::commit(GestureId::new(id), Mixed::Same(100.0), after)
    }

    /// The first clip of the demo project and the opacity it holds.
    fn demo() -> (FilmcraftApp, u64) {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let clip = session.active_sequence().unwrap().video_tracks[0].items[0].id.0;
        (FilmcraftApp::new(session, &egui::Context::default()), clip)
    }

    fn opacity(app: &FilmcraftApp, clip: u64) -> f64 {
        let sequence = app.session.active_sequence().unwrap();
        let item = sequence.find_item(filmcraft_project::ClipId(clip)).unwrap().1;
        item.effects.iter().find(|e| e.effect == "opacity").unwrap().params["opacity"].value.as_f64().unwrap()
    }

    fn set(app: &mut FilmcraftApp, clip: u64, event: &EditEvent<f64>, value: f64, merge_key: &str) {
        let params = json!({"clip": clip, "effect": "opacity", "param": "opacity", "value": value});
        run(app, event, "effects.setParam", params, merge_key).unwrap();
    }

    /// A commit that comes alone (a text field passes on only its submitted value) is the edit, one undo step; the
    /// commit of a gesture that began runs nothing more.
    #[test]
    fn a_commit_without_its_begin_is_the_edit() {
        let (mut app, clip) = demo();
        let base = app.session.history.undo.len();
        set(&mut app, clip, &commit(7, 42.0), 42.0, "opacity");
        assert_eq!(opacity(&app, clip), 42.0);
        assert_eq!(app.session.history.undo.len(), base + 1);
        set(&mut app, clip, &begin(8), 30.0, "opacity");
        set(&mut app, clip, &commit(8, 30.0), 30.0, "opacity");
        assert_eq!(app.session.history.undo.len(), base + 2, "a begun gesture's commit adds no second step");
    }

    /// An undo step per gesture, not per update: the engine merges by key, and only the gesture's
    /// begin starts a new step, so two gestures under one key stay two steps. A paused value
    /// (idle passes between updates) and a second parameter under the same key stay in the step.
    /// Escape takes back everything since the begin and leaves no step.
    #[test]
    fn each_gesture_is_its_own_undo_step() {
        let (mut app, clip) = demo();
        let start = opacity(&app, clip);
        let steps = |app: &FilmcraftApp| app.session.history.undo.len();
        let base = steps(&app);

        // two gestures under one merge key: two steps
        set(&mut app, clip, &begin(1), 90.0, "opacity");
        set(&mut app, clip, &update(1, 70.0), 70.0, "opacity");
        set(&mut app, clip, &update(1, 70.0), 70.0, "opacity"); // the value pauses: an idle pass sends it again
        track(&mut app, &commit(1, 70.0));
        assert_eq!(steps(&app), base + 1, "one gesture, one step");
        set(&mut app, clip, &begin(2), 50.0, "opacity");
        set(&mut app, clip, &update(2, 40.0), 40.0, "opacity");
        track(&mut app, &commit(2, 40.0));
        assert_eq!(steps(&app), base + 2, "the second gesture is its own step");
        assert!(app.edit_marks.is_empty(), "a commit forgets its mark");

        // several parameters of one gesture under one key: still one step
        let before = steps(&app);
        set(&mut app, clip, &begin(3), 30.0, "opacity");
        let position = json!({"clip": clip, "effect": "motion", "param": "position", "value": [530.0, 330.0]});
        run(&mut app, &update(3, 20.0), "effects.setParam", position, "opacity").unwrap();
        track(&mut app, &commit(3, 20.0));
        assert_eq!(steps(&app), before + 1);

        // Escape: back to the mark, no step
        let before = steps(&app);
        let held = opacity(&app, clip);
        set(&mut app, clip, &begin(4), 10.0, "opacity");
        set(&mut app, clip, &update(4, 5.0), 5.0, "opacity");
        assert_ne!(opacity(&app, clip), held);
        track(&mut app, &EditEvent::<f64>::cancel(GestureId::new(4), CancelReason::Escape, Some(Mixed::Same(100.0))));
        assert_eq!(opacity(&app, clip), held, "Escape restores the value at the begin");
        assert_eq!(steps(&app), before, "and leaves no undo step");
        assert_ne!(held, start, "the earlier gestures stay");
        assert!(app.edit_marks.is_empty());

        // a cancel because the document moved under the gesture keeps the document as it is
        set(&mut app, clip, &begin(5), 90.0, "opacity");
        let moved = opacity(&app, clip);
        track(&mut app, &EditEvent::<f64>::cancel(GestureId::new(5), CancelReason::HostChanged, None));
        assert_eq!(opacity(&app, clip), moved, "a document move is not taken back");
        assert!(app.edit_marks.is_empty());
    }
}
