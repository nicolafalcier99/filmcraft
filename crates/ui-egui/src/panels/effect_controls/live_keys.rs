//! A keyframe drag in Effect Controls, made in the project while it runs: the Timeline's line and waveform, the picture and
//! the sound follow it, not only the lane.
//!
//! The lane counts its drag from where the keyframes stood and draws them moved by itself, so the panel is laid out over
//! the project as it was: [`step_back`] puts that in place before a pass of the panel and [`step_on`] the moved one after
//! it. The drop is one undo step, made from the project as it was; Escape leaves none.

use std::sync::Arc;

use craft::behavior::EditEvent;
use filmcraft_engine::UndoMark;
use filmcraft_project::Project;
use filmcraft_time::Tick;
use serde_json::json;

use crate::FilmcraftApp;

pub(crate) struct LiveKeys {
    mark: UndoMark,
    original: Arc<Project>,
    moved: Arc<Project>,
    /// How far the keyframes are moved, and whether they are copies.
    by: (Tick, bool),
}

/// Whether the project is where the drag left it: another edit since takes it over.
fn holds(app: &FilmcraftApp, live: &LiveKeys) -> bool {
    Arc::ptr_eq(&app.session.project, &live.moved)
}

pub(super) fn step_back(app: &mut FilmcraftApp) {
    let Some(live) = app.live_keys.take() else { return };
    if holds(app, &live) {
        app.session.project = live.original.clone();
        app.live_keys = Some(live);
    }
}

pub(super) fn step_on(app: &mut FilmcraftApp) {
    let Some(live) = app.live_keys.take() else { return };
    // an edit made in the panel meanwhile stays
    if Arc::ptr_eq(&app.session.project, &live.original) {
        app.session.project = live.moved.clone();
        app.live_keys = Some(live);
    }
}

/// Takes `event` of the lanes' drag, `copy` with Alt held. A drop is only taken back here: [`super::keys::apply`] makes it.
pub(super) fn follow(app: &mut FilmcraftApp, event: &EditEvent<Tick>, copy: bool) {
    match event {
        EditEvent::Begin { .. } => {
            let project = app.session.project.clone();
            app.live_keys = Some(LiveKeys { mark: app.session.undo_mark(), original: project.clone(), moved: project, by: (Tick::ZERO, false) });
        }
        EditEvent::Update { value, .. } => {
            let Some(mut live) = app.live_keys.take() else { return };
            let by = (*value, copy && *value != Tick::ZERO);
            if by != live.by {
                app.session.project = live.moved.clone();
                app.session.revert_to(live.mark.clone());
                if *value != Tick::ZERO {
                    let params = json!({"keyframes": app.ui.keyframe_selection, "delta": value.0, "copy": by.1});
                    if let Err(error) = app.session.execute("effects.moveKeyframes", params) {
                        app.ui.status = error.to_string();
                    }
                }
                live.moved = std::mem::replace(&mut app.session.project, live.original.clone());
                live.by = by;
            }
            app.live_keys = Some(live);
        }
        EditEvent::Commit { .. } | EditEvent::Cancel { .. } => {
            let Some(live) = app.live_keys.take() else { return };
            app.session.project = live.moved;
            app.session.revert_to(live.mark);
        }
        _ => {}
    }
}

/// Ends a drag whose panel went away under the pointer, once per frame: the keyframes go back.
pub(crate) fn settle(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let held = app.live_keys.is_none() || ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
    if let Some(live) = app.live_keys.take_if(|_| !held)
        && holds(app, &live)
    {
        app.session.revert_to(live.mark);
    }
}
