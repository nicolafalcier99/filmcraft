//! Craft Link: sequences dragged OUT of the window, like a Premiere sequence dragged into After Effects.
//!
//! A drag of project items behaves as before while the pointer stays in the window. When it leaves the
//! window with the button still held and the drag carries sequences, [`watch`] writes one `.craftlink`
//! file per sequence (engine `link.copySequence`) and posts their paths as a request. [`serve`] hands the
//! request to the host's [`HostHooks::start_file_drag`](crate::hooks::HostHooks::start_file_drag) (the
//! desktop app: an AppKit drag of those FILES), then the panel's own drag ends so nothing drops in this
//! window. EffectCraft (or Finder) receives the drop as files.
//!
//! The system drag takes the mouse from the window, so the window never sees the button go up:
//! [`release_after_drag`] (from the raw-input hook) adds that release once.
//!
//! The state lives in the egui context's temporary data, so tests drive it with a bare context.
//! Ported from EffectCraft's `craft_link_drag.rs` (CraftLink/done2/E-DRAG-port.md).

use std::path::PathBuf;

use egui::{Context, Event, Id, PointerButton, Pos2, RawInput};
use filmcraft_project::ItemId;
use serde_json::{Value, json};

use crate::FilmcraftApp;
use crate::drag::DragPayload;

/// What the host's drag starter answers while the event being handled is no mouse press or drag:
/// the request waits for the next frame.
pub const NOT_IN_DRAG: &str = "not during a mouse drag";

/// Where an outward drag is.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Phase {
    /// No drag out: the panel's own drag (if any) is still in the window.
    #[default]
    Idle,
    /// Link files written; waiting for the host to start the system drag.
    Pending(Vec<PathBuf>),
    /// The system drag runs; the window owes egui a button release.
    Started,
    /// Nothing to drag out this time (no sequence, or the files could not be written); back to
    /// [`Phase::Idle`] when the button goes up.
    Declined,
}

fn key() -> Id {
    Id::unique("craft_link_drag_out")
}

/// The current phase.
pub fn phase(ctx: &Context) -> Phase {
    ctx.data(|d| d.get_temp::<Phase>(key())).unwrap_or_default()
}

fn set_phase(ctx: &Context, phase: Phase) {
    ctx.data_mut(|d| d.insert_temp(key(), phase));
}

/// The files the host should drag out now, if a drag left the window.
pub fn pending(ctx: &Context) -> Option<Vec<PathBuf>> {
    match phase(ctx) {
        Phase::Pending(files) => Some(files),
        _ => None,
    }
}

/// The host started the system drag: the panel's own drag ends without a drop, and the next input gets
/// the release the window will not see.
pub fn started(ctx: &Context) {
    craft::ui::runtime::drag::cancel(ctx, craft::behavior::CancelReason::Blur);
    set_phase(ctx, Phase::Started);
}

/// The system drag could not start: the panel's drag goes on in the window; `error` is shown.
pub(crate) fn failed(app: &mut FilmcraftApp, ctx: &Context, error: &str) {
    app.ui.status = tlf!("Craft Link: cannot drag out of the window: {error}", error);
    set_phase(ctx, Phase::Declined);
}

/// Whether the pointer is out of `window` while the primary button is held (`latest`: the last position
/// egui knows; `hover`: none once the pointer left the window).
pub fn left_window(window: egui::Rect, primary_down: bool, latest: Option<Pos2>, hover: Option<Pos2>) -> bool {
    primary_down && (hover.is_none() || latest.is_some_and(|p| !window.contains(p)))
}

/// Whether the pointer is over another FilmCraft window (a floating panel's): a drag there stays FilmCraft's.
fn in_another_window(ctx: &Context) -> bool {
    let here = ctx.viewport_id();
    let others: Vec<egui::ViewportId> = ctx.input(|i| i.raw.viewports.keys().copied().filter(|v| *v != here).collect());
    let host = craft::ui::runtime::windows::WindowHost::of(ctx);
    others.into_iter().any(|v| host.pointer_in(v).is_some())
}

/// The sequences among the dragged items, in their order (a merged clip shows as a clip: not one).
fn sequences_of(app: &FilmcraftApp, items: &[ItemId]) -> Vec<u64> {
    items.iter().filter(|id| app.session.project.sequence(**id).is_some_and(|q| q.merged.is_none())).map(|id| id.0).collect()
}

/// The paths of a `link.copySequence` answer.
fn answer_paths(answer: &Value) -> Vec<PathBuf> {
    answer["files"].as_array().map(|list| list.iter().filter_map(Value::as_str).map(PathBuf::from).collect()).unwrap_or_default()
}

/// Once per frame: turns a drag of sequences that leaves the window into a request for the host.
/// Inside the window nothing changes.
pub(crate) fn watch(app: &mut FilmcraftApp, ctx: &Context) {
    let (primary_down, latest, hover) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos(), i.pointer.hover_pos()));
    let current = phase(ctx);
    if !primary_down {
        // the button went up: a drag that never left (or was declined) is over; `Started` waits for its
        // release in `release_after_drag`
        if matches!(current, Phase::Pending(_) | Phase::Declined) {
            set_phase(ctx, Phase::Idle);
        }
        return;
    }
    if current != Phase::Idle || !left_window(ctx.content_rect(), primary_down, latest, hover) || in_another_window(ctx) {
        return;
    }
    let Some(payload) = craft::ui::runtime::drag::active::<DragPayload>(ctx) else { return };
    let DragPayload::Item(items) = &*payload else { return };
    let sequences = sequences_of(app, items);
    if sequences.is_empty() {
        set_phase(ctx, Phase::Declined);
        return;
    }
    match app.session.execute(crate::craft_link_copy::COPY, json!({"items": sequences})) {
        Ok(answer) if !answer_paths(&answer).is_empty() => set_phase(ctx, Phase::Pending(answer_paths(&answer))),
        Ok(_) => {
            app.ui.status = tl!("Craft Link: no link file was written").into();
            set_phase(ctx, Phase::Declined);
        }
        Err(e) => {
            let e = e.to_string();
            app.ui.status = tlf!("Craft Link: {e}", e);
            set_phase(ctx, Phase::Declined);
        }
    }
}

/// Once per frame after [`watch`]: start the requested system drag through the host.
pub(crate) fn serve(app: &mut FilmcraftApp, ctx: &Context) {
    let Some(files) = pending(ctx) else { return };
    let answer = match app.hooks.start_file_drag.as_mut() {
        Some(start) => start(&files),
        None => Err("this build cannot drag files out of the window; use Edit > Copy as Craft Link".to_string()),
    };
    match answer {
        Ok(()) => started(ctx),
        Err(e) if e == NOT_IN_DRAG => ctx.request_repaint(),
        Err(e) => failed(app, ctx, &e),
    }
}

/// From the raw-input hook: after the system drag started, give egui the button release the window did
/// not get (once), at the last pointer position.
pub fn release_after_drag(ctx: &Context, raw: &mut RawInput) {
    if phase(ctx) != Phase::Started {
        return;
    }
    let pos = ctx.input(|i| i.pointer.latest_pos()).unwrap_or(Pos2::ZERO);
    raw.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: ctx.input(|i| i.modifiers) });
    raw.events.push(Event::PointerGone);
    set_phase(ctx, Phase::Idle);
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2};

    use super::*;

    fn window() -> Rect {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0))
    }

    #[test]
    fn a_drag_leaves_the_window_only_outside_it_with_the_button_held() {
        assert!(!left_window(window(), true, Some(pos2(10.0, 10.0)), Some(pos2(10.0, 10.0))), "inside");
        assert!(left_window(window(), true, Some(pos2(-5.0, 10.0)), Some(pos2(-5.0, 10.0))), "outside");
        assert!(left_window(window(), true, Some(pos2(10.0, 10.0)), None), "gone");
        assert!(!left_window(window(), false, Some(pos2(-5.0, 10.0)), None), "button up");
    }

    #[test]
    fn a_started_drag_releases_the_button_once() {
        let ctx = Context::default();
        set_phase(&ctx, Phase::Pending(vec![PathBuf::from("/a/x.craftlink")]));
        assert_eq!(pending(&ctx), Some(vec![PathBuf::from("/a/x.craftlink")]));
        started(&ctx);
        assert!(pending(&ctx).is_none());
        let mut raw = RawInput::default();
        release_after_drag(&ctx, &mut raw);
        assert!(raw.events.iter().any(|e| matches!(e, Event::PointerButton { pressed: false, button: PointerButton::Primary, .. })));
        assert_eq!(phase(&ctx), Phase::Idle);
        let mut again = RawInput::default();
        release_after_drag(&ctx, &mut again);
        assert!(again.events.is_empty());
    }

    /// Without a host that can drag files, the request is answered in the status line, not dropped.
    #[test]
    fn a_host_that_cannot_drag_says_so() {
        let ctx = Context::default();
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default(), &ctx);
        app.hooks.start_file_drag = None;
        set_phase(&ctx, Phase::Pending(vec![PathBuf::from("/a/x.craftlink")]));
        serve(&mut app, &ctx);
        assert_eq!(phase(&ctx), Phase::Declined);
        assert!(app.ui.status.contains("Copy as Craft Link"), "{}", app.ui.status);

        let started_with = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = started_with.clone();
        app.hooks.start_file_drag = Some(Box::new(move |files: &[PathBuf]| {
            seen.lock().unwrap().extend_from_slice(files);
            Ok(())
        }));
        set_phase(&ctx, Phase::Pending(vec![PathBuf::from("/a/x.craftlink")]));
        serve(&mut app, &ctx);
        assert_eq!(phase(&ctx), Phase::Started);
        assert_eq!(*started_with.lock().unwrap(), vec![PathBuf::from("/a/x.craftlink")]);
    }
}
