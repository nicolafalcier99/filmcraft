//! Moving and stretching markers on the Timeline ruler (#1348), through the framework's marker strip: a drag on a
//! range marker's end changes its duration, Option-drag on a flag gives a point marker a range, a plain drag on a flag
//! moves the marker, Escape commits nothing, and each gesture is one undo step. A range whose end is out of view has no
//! end handle at the ruler's edge.

use crate::support::{Drive, Launch, driver};
use filmcraft_time::Tick;
use serde_json::json;

driver!(Driver);

impl Driver {
    fn rect(&mut self, id: &str) -> [f64; 4] {
        self.element_rect(id).unwrap_or_else(|| panic!("no element {id}"))
    }
    fn centre(&mut self, id: &str) -> (f64, f64) {
        let r = self.rect(id);
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }
    fn send(&mut self, e: egui::Event) {
        self.harness.input_mut().events.push(e);
        self.frames(1);
    }
    fn button(&mut self, pos: egui::Pos2, pressed: bool) {
        self.send(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
    }
}

fn marker(d: &Driver, id: u64) -> filmcraft_project::Marker {
    d.harness.state().session.active_sequence().unwrap().markers.iter().find(|m| m.id.0 == id).unwrap().clone()
}

fn add(d: &mut Driver, frames: u64, name: &str) -> u64 {
    d.exec("markers.clearAll", json!({}));
    let id = d.exec("markers.add", json!({"frame": 30, "durationFrames": frames, "name": name}))["marker"].as_u64().unwrap();
    d.frames(2);
    id
}

#[test]
fn dragging_a_range_end_changes_the_duration_and_undo_restores_it() {
    let mut d = Driver::demo();
    let id = add(&mut d, 30, "Range");
    let before = marker(&d, id);
    let (x, y) = d.centre(&format!("timeline.markerEnd.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 120.0, "y": y}, "steps": 10}));
    d.frames(3);
    let after = marker(&d, id);
    assert_eq!(after.start, before.start, "the start stays");
    assert!(after.duration > before.duration, "the range grew: {:?} -> {:?}", before.duration, after.duration);
    let rate = d.harness.state().session.sequence_rate();
    assert_eq!(rate.snap_nearest(after.duration), after.duration, "the duration lands on a frame");
    assert_eq!(after.name, "Range");
    d.exec("edit.undo", json!({}));
    d.frames(2);
    assert_eq!(marker(&d, id).duration, before.duration, "one undo step");

    // dragging the end to the left of the start leaves a point marker, never a negative range
    let (x, y) = d.centre(&format!("timeline.markerEnd.{id}"));
    let flag = d.rect(&format!("timeline.marker.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": flag[0] - 200.0, "y": y}, "steps": 10}));
    d.frames(3);
    let m = marker(&d, id);
    assert_eq!(m.duration, Tick::ZERO);
    assert_eq!(m.start, before.start);
}

/// Only a moved start lands on a frame: a start between frames (set through `markers.edit`) survives a drag of the end.
#[test]
fn dragging_only_the_end_keeps_a_start_between_frames() {
    let mut d = Driver::demo();
    let id = add(&mut d, 30, "Between");
    let rate = d.harness.state().session.sequence_rate();
    let start = Tick(rate.tick_of(30).0 + 1);
    d.exec("markers.edit", json!({"marker": id, "time": start.0}));
    d.frames(2);
    assert_eq!(marker(&d, id).start, start, "set between frames");
    let before = marker(&d, id);
    let (x, y) = d.centre(&format!("timeline.markerEnd.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 120.0, "y": y}, "steps": 10}));
    d.frames(3);
    let after = marker(&d, id);
    assert!(after.duration > before.duration, "the end moved: {:?} -> {:?}", before.duration, after.duration);
    assert_eq!(after.start, start, "the start the drag left alone keeps its exact tick");
}

#[test]
fn option_drag_on_a_point_marker_gives_it_a_range() {
    let mut d = Driver::demo();
    let id = add(&mut d, 0, "Point");
    let before = marker(&d, id);
    let (x, y) = d.centre(&format!("timeline.marker.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 150.0, "y": y}, "steps": 10, "modifiers": {"alt": true}}));
    d.frames(3);
    let m = marker(&d, id);
    assert!(m.duration > Tick::ZERO, "Option-drag made a range");
    assert_eq!(m.start, before.start, "the start stays");
    assert_eq!(m.name, "Point");
}

#[test]
fn a_plain_drag_on_a_flag_moves_the_marker() {
    let mut d = Driver::demo();
    let id = add(&mut d, 48, "Move");
    let before = marker(&d, id);
    let rate = d.harness.state().session.sequence_rate();

    // later, same duration, one undo step
    let (x, y) = d.centre(&format!("timeline.marker.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 150.0, "y": y}, "steps": 10}));
    d.frames(3);
    let m = marker(&d, id);
    assert!(m.start > before.start, "moved right: {:?} -> {:?}", before.start, m.start);
    assert_eq!(rate.snap_nearest(m.start), m.start, "lands on a frame");
    assert_eq!(m.duration, before.duration, "a move keeps the duration");
    d.exec("edit.undo", json!({}));
    d.frames(2);
    assert_eq!(marker(&d, id).start, before.start, "one undo step");

    // dragged far left it stops at zero
    let (x, y) = d.centre(&format!("timeline.marker.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x - 2000.0, "y": y}, "steps": 10}));
    d.frames(3);
    let m = marker(&d, id);
    assert_eq!(m.start, Tick::ZERO);
    assert_eq!(m.duration, before.duration);
}

#[test]
fn escape_during_a_marker_drag_commits_nothing() {
    let mut d = Driver::demo();
    let id = add(&mut d, 24, "Aim");
    let before = marker(&d, id);
    let history = d.harness.state().session.history.undo.len();
    let (x, y) = d.centre(&format!("timeline.marker.{id}"));
    let from = egui::pos2(x as f32, y as f32);
    d.send(egui::Event::PointerMoved(from));
    d.button(from, true);
    for k in 1..=8 {
        d.send(egui::Event::PointerMoved(from + egui::vec2(15.0 * k as f32, 0.0)));
    }
    d.frames(2);
    assert_eq!(marker(&d, id).start, before.start, "nothing is committed before release");
    d.send(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() });
    d.button(from + egui::vec2(120.0, 0.0), false);
    d.frames(3);
    let m = marker(&d, id);
    assert_eq!((m.start, m.duration), (before.start, before.duration), "Escape commits nothing");
    assert_eq!(d.harness.state().session.history.undo.len(), history, "and leaves no undo step");
}

#[test]
fn a_range_ending_off_screen_has_no_end_handle_at_the_ruler_edge() {
    let mut d = Driver::demo();
    let id = add(&mut d, 1_000_000, "Long");
    let before = marker(&d, id);
    assert!(d.element_rect(&format!("timeline.markerEnd.{id}")).is_none(), "the end is out of view, so it has no handle");
    let ruler = d.rect("timeline.ruler");
    let band = d.rect(&format!("timeline.markerRange.{id}"));
    let (x, y) = (ruler[0] + ruler[2] - 1.0, band[1] + band[3] / 2.0);
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x - 60.0, "y": y}, "steps": 10}));
    d.frames(3);
    let m = marker(&d, id);
    assert_eq!((m.start, m.duration), (before.start, before.duration), "the clipped band edge is not the marker's end");
}

/// The monitors' time bars move a dragged flag's marker as the Timeline ruler does, instead of springing back on release.
#[test]
fn a_drag_on_a_program_monitor_flag_moves_the_marker() {
    let mut d = Driver::demo();
    let id = add(&mut d, 0, "Program");
    let before = marker(&d, id);
    let rate = d.harness.state().session.sequence_rate();
    let (x, y) = d.centre(&format!("program.marker.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 100.0, "y": y}, "steps": 10}));
    d.frames(3);
    let m = marker(&d, id);
    assert!(m.start > before.start, "moved right: {:?} -> {:?}", before.start, m.start);
    assert_eq!(rate.snap_nearest(m.start), m.start, "lands on a frame");
    assert_eq!(m.duration, before.duration, "a move keeps the duration");
    let moved = d.rect(&format!("program.marker.{id}"));
    assert!((moved[0] + moved[2] / 2.0 - (x + 100.0)).abs() < 20.0, "the flag stays near the release point: {moved:?}");
    d.exec("edit.undo", json!({}));
    d.frames(2);
    assert_eq!(marker(&d, id).start, before.start, "one undo step");
}

/// A sound-only source counts its bar in samples, while a marker's length is told in the clip's frames.
#[test]
fn a_range_marker_keeps_its_length_in_a_source_that_counts_samples() {
    let mut d = Driver::demo();
    d.exec("source.open", json!({"item": 11}));
    let view = |d: &Driver| filmcraft_engine::clip_ops::source_view(&d.harness.state().session, filmcraft_project::ItemId(11)).unwrap();
    let rate = view(&d).rate;
    let second = rate.frame_at(Tick(filmcraft_time::TICKS_PER_SECOND));
    let id =
        d.exec("markers.add", json!({"target": "source", "time": 2 * filmcraft_time::TICKS_PER_SECOND, "durationFrames": second}))["marker"].as_u64().unwrap();
    // a length between two frames, as an imported marker may have
    let between = rate.tick_of(second) + Tick(1);
    let project = std::sync::Arc::make_mut(&mut d.harness.state_mut().session.project);
    match &mut project.item_mut(filmcraft_project::ItemId(11)).unwrap().kind {
        filmcraft_project::ItemKind::Media(m) => m.markers.iter_mut().for_each(|m| m.duration = between),
        _ => panic!("item 11 is media"),
    }
    d.harness.state_mut().ui.source.time_zoom = Some([0.0, 0.3]);
    d.frames(3);
    let marker = |d: &Driver| view(d).markers.iter().find(|m| m.id.0 == id).unwrap().clone();
    let before = marker(&d);

    let (x, y) = d.centre(&format!("source.marker.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 80.0, "y": y}, "steps": 10}));
    d.frames(3);
    let moved = marker(&d);
    assert!(moved.start > before.start, "moved right: {:?} -> {:?}", before.start, moved.start);
    assert_eq!(moved.duration, between, "a move keeps the length");

    let (x, y) = d.centre(&format!("source.markerEnd.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 60.0, "y": y}, "steps": 10}));
    d.frames(3);
    let stretched = marker(&d);
    assert!(stretched.duration > between, "the end moved: {:?}", stretched.duration);
    assert!(stretched.start + stretched.duration < view(&d).end, "and by the drag, not by a sample count read as frames");
    assert_eq!(stretched.start, moved.start);
}

#[test]
fn a_drag_on_a_source_monitor_flag_moves_the_clip_marker() {
    let mut d = Driver::demo();
    d.exec("source.open", json!({"item": 5}));
    let id = d.exec("markers.add", json!({"target": "source", "time": filmcraft_time::TICKS_PER_SECOND, "name": "Source"}))["marker"].as_u64().unwrap();
    d.frames(3);
    let source = |d: &Driver| {
        let view = filmcraft_engine::clip_ops::source_view(&d.harness.state().session, filmcraft_project::ItemId(5)).unwrap();
        (view.rate, view.markers.iter().find(|m| m.id.0 == id).unwrap().clone())
    };
    let (rate, before) = source(&d);
    let sequence = d.harness.state().session.active_sequence().unwrap().markers.clone();
    let (x, y) = d.centre(&format!("source.marker.{id}"));
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 100.0, "y": y}, "steps": 10}));
    d.frames(3);
    let (_, m) = source(&d);
    assert!(m.start > before.start, "moved right: {:?} -> {:?}", before.start, m.start);
    assert_eq!(rate.snap_nearest(m.start), m.start, "lands on a frame");
    assert_eq!(d.harness.state().session.active_sequence().unwrap().markers, sequence, "the sequence's markers stay");
    d.exec("edit.undo", json!({}));
    d.frames(2);
    assert_eq!(source(&d).1.start, before.start, "one undo step");
}
