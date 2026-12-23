//! Dragging a Project item over the Timeline previews every track the drop fills (#1887): an item
//! with picture and sound shows a box on its video track and on its audio track, not only on the
//! row under the pointer, and the drop then lands on exactly the previewed tracks.

use std::collections::BTreeSet;

use crate::support::{Drive, builder, demo_session, driver, egui_rect, launch, save_snapshot, start, with_snapshots};
use filmcraft_project::{BinEntry, ItemId};
use serde_json::json;

driver!(Driver);

impl Driver {
    /// The demo project with a new, empty sequence open.
    fn demo() -> Self {
        Self::demo_at(24.0)
    }
    /// The demo project with a new, empty sequence at `fps` open.
    fn demo_at(fps: f64) -> Self {
        let mut session = demo_session();
        session.execute("file.newSequence", json!({"name": "Drop preview", "width": 1280, "height": 720, "fps": fps})).expect("sequence");
        session.prefs.timeline.clip_mismatch_warning = false;
        let (harness, tx) = launch(session, with_snapshots(builder()));
        start(Driver { harness, tx })
    }
    fn ids(&mut self, prefix: &str) -> BTreeSet<String> {
        let v = self.ok("ui.elements", json!({"prefix": prefix}));
        v.as_array().unwrap().iter().filter_map(|e| e["id"].as_str().map(str::to_string)).collect()
    }
    fn rect(&mut self, id: &str) -> egui::Rect {
        egui_rect(self.expect_rect(id))
    }
    fn send(&mut self, e: egui::Event) {
        self.harness.input_mut().events.push(e);
        self.frames(1);
    }
    /// The demo's Footage bin open in the Project panel's list view: an item in it carrying
    /// `video` / `audio`, and its row's centre.
    fn footage_item(&mut self, video: bool, audio: bool) -> Option<(ItemId, egui::Pos2)> {
        let p = &self.harness.state().session.project;
        let bin = p.root.children.iter().find_map(|e| if let BinEntry::Bin(b) = e { (b.name == "Footage").then(|| b.clone()) } else { None })?;
        let item = bin.children.iter().find_map(|e| match e {
            BinEntry::Item(i) if p.source_streams(*i) == (video, audio) => Some(*i),
            _ => None,
        })?;
        self.ok("ui.panel.show", json!({"panel": "Project"}));
        self.ok("engine.execute", json!({"command": "project.view.set", "params": {"view": "list"}}));
        self.ok("ui.menu.invoke", json!({"id": "projectPanel.openBin", "params": {"bin": bin.id.0, "how": "inPlace"}}));
        self.frames(4);
        let row = self.rect(&format!("project.item.{}", item.0));
        Some((item, row.center()))
    }
    /// Drag from `from` to 60 px into the clip area of the track row labelled `track`; returns the
    /// drop previews shown there while the button is still down, then drops.
    fn drag_to_track(&mut self, from: egui::Pos2, track: &str) -> BTreeSet<String> {
        let row = self.rect(&format!("timeline.track.{track}.target"));
        let panel = self.rect("panel.Timeline");
        let to = egui::pos2(panel.min.x + self.harness.state().ui.timeline.header_w + 60.0, row.center().y);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.send(egui::Event::PointerMoved(from));
        self.send(button(from, true));
        for k in 1..=12 {
            self.send(egui::Event::PointerMoved(from.lerp(to, k as f32 / 12.0)));
        }
        self.frames(2);
        let shown = self.ids("timeline.dropPreview.");
        self.snapshot(&format!("drop-preview-over-{track}"));
        self.send(button(to, false));
        self.frames(4);
        shown
    }
    /// Drag from `from` over the clip area of the track row labelled `track`, measure the drop
    /// preview on that row while the button is still down, then drop.
    fn previewed_width(&mut self, from: egui::Pos2, track: &str) -> f32 {
        let row = self.rect(&format!("timeline.track.{track}.target"));
        let panel = self.rect("panel.Timeline");
        let to = egui::pos2(panel.min.x + self.harness.state().ui.timeline.header_w + 60.0, row.center().y);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.send(egui::Event::PointerMoved(from));
        self.send(button(from, true));
        for k in 1..=12 {
            self.send(egui::Event::PointerMoved(from.lerp(to, k as f32 / 12.0)));
        }
        self.frames(2);
        let width = self.rect(&format!("timeline.dropPreview.{track}")).width();
        self.snapshot(&format!("drop-preview-marked-over-{track}"));
        self.send(button(to, false));
        self.frames(4);
        width
    }
    fn snapshot(&mut self, name: &str) {
        save_snapshot(self, 0, &format!("{name}.png"));
    }
    /// Drag the Project selection from `from` to 60 px into A1's clip area and drop it: the drop preview boxes on A1
    /// while the button was down (left to right) and the clips placed on A1 as `(start, duration)` ticks, two of each.
    fn drag_selection_to_a1(&mut self, from: egui::Pos2, snapshot: &str) -> (Vec<egui::Rect>, Vec<(i64, i64)>) {
        let row = self.rect("timeline.track.A1.target");
        let panel = self.rect("panel.Timeline");
        let to = egui::pos2(panel.min.x + self.harness.state().ui.timeline.header_w + 60.0, row.center().y);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.send(egui::Event::PointerMoved(from));
        self.send(button(from, true));
        for k in 1..=12 {
            self.send(egui::Event::PointerMoved(from.lerp(to, k as f32 / 12.0)));
        }
        self.frames(2);
        let mut boxes: Vec<egui::Rect> = self.elements("timeline.dropPreview.A1").iter().map(|e| egui_rect(crate::support::rect_of(e))).collect();
        boxes.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
        self.snapshot(snapshot);
        self.send(button(to, false));
        self.frames(4);

        let q = self.harness.state().session.active_sequence().unwrap();
        let mut placed: Vec<_> = q.audio_tracks[0].items.iter().map(|c| (c.start.0, c.duration.0)).collect();
        placed.sort();
        assert_eq!(placed.len(), 2, "the drop places two clips on A1: {placed:?}");
        assert_eq!(boxes.len(), 2, "one box for each clip the drop places: {boxes:?}");
        (boxes, placed)
    }
    /// "V2" / "A1" labels of the active sequence's tracks that hold a clip of `item`.
    fn tracks_holding(&self, item: ItemId) -> BTreeSet<String> {
        let q = self.harness.state().session.active_sequence().unwrap();
        let named = |letter: char, tracks: &[filmcraft_project::Track]| {
            tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.items.iter().any(|c| c.item == item))
                .map(move |(k, _)| format!("{letter}{}", k + 1))
                .collect::<Vec<_>>()
        };
        named('V', &q.video_tracks).into_iter().chain(named('A', &q.audio_tracks)).collect()
    }
}

fn previews(tracks: &[&str]) -> BTreeSet<String> {
    tracks.iter().map(|t| format!("timeline.dropPreview.{t}")).collect()
}

#[test]
fn a_clip_with_picture_and_sound_previews_its_video_and_audio_tracks() {
    for (hover, expected) in [("V2", ["V2", "A2"]), ("A1", ["V1", "A1"])] {
        let mut d = Driver::demo();
        let (item, from) = d.footage_item(true, true).expect("the demo has a clip with picture and sound");
        let shown = d.drag_to_track(from, hover);
        assert_eq!(shown, previews(&expected), "hovering {hover}");
        let placed: BTreeSet<String> = d.tracks_holding(item).into_iter().map(|t| format!("timeline.dropPreview.{t}")).collect();
        assert_eq!(placed, shown, "the drop lands on the previewed tracks (hovering {hover})");
    }
}

/// Project items show the streams a drop would take beside the pointer over the Timeline, where Option and Control pick
/// one, and nothing on the way there.
#[test]
fn the_pointer_shows_the_streams_of_a_project_item_over_the_timeline() {
    let mut d = Driver::demo();
    let (_, from) = d.footage_item(true, true).expect("the demo has a clip with picture and sound");
    let row = d.rect("timeline.track.V1.target");
    let over = egui::pos2(d.rect("panel.Timeline").min.x + d.harness.state().ui.timeline.header_w + 60.0, row.center().y);
    let icons = |d: &mut Driver| -> Vec<_> {
        d.frames(2);
        craft::ui::runtime::drag::pointer_icons(&d.harness.ctx).iter().map(|icon| icon.name().to_owned()).collect()
    };
    d.send(egui::Event::PointerMoved(from));
    d.send(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
    d.send(egui::Event::PointerMoved(from + egui::vec2(0.0, 12.0)));
    assert!(icons(&mut d).is_empty(), "in the Project panel");
    d.send(egui::Event::PointerMoved(over));
    assert_eq!(icons(&mut d), ["film", "audio"], "over the Timeline");
    d.send(egui::Event::ModifiersChanged(egui::Modifiers { alt: true, ..Default::default() }));
    assert_eq!(icons(&mut d), ["audio"], "Option");
    d.send(egui::Event::ModifiersChanged(egui::Modifiers { ctrl: true, ..Default::default() }));
    assert_eq!(icons(&mut d), ["film"], "Control");
    d.send(egui::Event::PointerMoved(from));
    assert!(icons(&mut d).is_empty(), "back in the Project panel");
}

#[test]
fn a_picture_only_item_over_an_audio_track_previews_the_video_track_it_goes_to() {
    let mut d = Driver::demo();
    let made = d.ok("engine.execute", json!({"command": "file.newColorMatte", "params": {"width": 64, "height": 36, "color": "#ff0000"}}));
    let item = ItemId(made["item"].as_u64().expect("a color matte"));
    assert_eq!(d.harness.state().session.project.source_streams(item), (true, false));
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    d.ok("engine.execute", json!({"command": "project.view.set", "params": {"view": "list"}}));
    d.frames(4);
    let from = d.rect(&format!("project.item.{}", item.0)).center();
    let shown = d.drag_to_track(from, "A2");
    assert_eq!(shown, previews(&["V2"]));
    assert_eq!(d.tracks_holding(item), ["V2".to_string()].into_iter().collect());
}

/// Review on #2151: with the nest toggle off a sequence edits in as its clips, one track per
/// source track, counted from the track it is dropped on. Dropped on V2 (not V1), the previewed
/// rows are the rows the clips land on.
#[test]
fn a_sequence_dropped_unnested_on_v2_previews_the_tracks_its_clips_land_on() {
    let mut d = Driver::demo();
    d.ok("engine.execute", json!({"command": "sequence.nestSequences", "params": {"on": false}}));
    let (seq, bin) = {
        let s = &d.harness.state().session;
        let p = &s.project;
        let bin = p
            .root
            .children
            .iter()
            .find_map(|e| if let BinEntry::Bin(b) = e { (b.name == "Sequences").then(|| b.clone()) } else { None })
            .expect("the demo's Sequences bin");
        let seq = bin
            .children
            .iter()
            .find_map(|e| match e {
                BinEntry::Item(i) if p.sequence(*i).is_some() && Some(*i) != s.state.active_sequence => Some(*i),
                _ => None,
            })
            .expect("the demo sequence");
        (seq, bin.id)
    };
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    d.ok("engine.execute", json!({"command": "project.view.set", "params": {"view": "list"}}));
    d.ok("ui.menu.invoke", json!({"id": "projectPanel.openBin", "params": {"bin": bin.0, "how": "inPlace"}}));
    d.frames(4);
    let from = d.rect(&format!("project.item.{}", seq.0)).center();
    let shown = d.drag_to_track(from, "V2");
    let filled: BTreeSet<String> = {
        let q = d.harness.state().session.active_sequence().unwrap();
        let named = |letter: char, tracks: &[filmcraft_project::Track]| {
            tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.items.is_empty())
                .map(move |(k, _)| format!("timeline.dropPreview.{letter}{}", k + 1))
                .collect::<Vec<_>>()
        };
        named('V', &q.video_tracks).into_iter().chain(named('A', &q.audio_tracks)).collect()
    };
    assert!(filled.len() > 2, "the demo sequence spans several tracks: {filled:?}");
    assert!(!filled.contains("timeline.dropPreview.V1"), "nothing lands below the drop track: {filled:?}");
    assert_eq!(shown, filled, "the previewed rows are the rows the clips land on");
}

/// A Project item with In and Out marks is placed as its marked part, so its preview is as long as
/// that part, not as long as the whole file.
#[test]
fn an_item_with_in_and_out_marks_previews_the_part_the_drop_places() {
    let drag = |marked: bool| {
        let mut d = Driver::demo();
        let (item, from) = d.footage_item(true, true).expect("the demo has a clip with picture and sound");
        let full = d.harness.state().session.project.item(item).unwrap().duration().0;
        // zoomed out until the whole file is about 300 px long, so no preview is cut off by the view
        let time = &mut d.harness.state_mut().ui.timeline.time;
        (time.points_per_second, time.start) = (300.0 * filmcraft_time::TICKS_PER_SECOND as f64 / full as f64, filmcraft_time::Tick::ZERO);
        d.frames(2);
        if marked {
            d.ok("engine.execute", json!({"command": "project.setMarks", "params": {"item": item.0, "in": full / 4, "out": full / 2}}));
            d.frames(2);
        }
        // the preview is measured before the drop and the clip read from the project after it: the
        // Timeline may zoom when the first clip lands, so the placed clip's pixels are no measure
        let previewed = d.previewed_width(from, "A1");
        let q = d.harness.state().session.active_sequence().unwrap();
        let placed = q.audio_tracks[0].items.iter().find(|c| c.item == item).expect("the drop placed the clip on A1").duration;
        (previewed, placed.0 as f32)
    };
    let (whole_preview, whole_clip) = drag(false);
    let (marked_preview, marked_clip) = drag(true);
    let (previewed, placed) = (marked_preview / whole_preview, marked_clip / whole_clip);
    assert!(placed < 0.5, "the marks place a part of the file: {placed} of its length");
    assert!(
        (previewed - placed).abs() < 0.05,
        "the preview shrinks to the marked part as the placed clip does: preview {marked_preview} px of {whole_preview} px, clip {placed} of the file"
    );
}

/// Two Project items with sound, selected together, dragged over A1 and dropped: the drop preview boxes on A1 while
/// the button was down (left to right), the clips placed on A1 as `(start, duration)` ticks, and the zoom in points
/// per second. With `first_in_frames` the drop goes on a new sequence whose frame rate makes the first item that many
/// frames long, else on a 24 fps one.
fn drag_two_items(first_in_frames: Option<f64>) -> (Vec<egui::Rect>, Vec<(i64, i64)>, f64) {
    let mut d = Driver::demo();
    let (first, from) = d.footage_item(false, true).or_else(|| d.footage_item(true, true)).expect("the demo has an item with sound");
    let second = {
        let p = &d.harness.state().session.project;
        let with_sound = |i: &ItemId| *i != first && p.source_streams(*i).1 && p.item(*i).is_some_and(|it| it.duration().0 > 0);
        p.root.children.iter().find_map(|e| if let BinEntry::Bin(b) = e { Some(b) } else { None }).into_iter().flat_map(|b| &b.children).find_map(|e| match e {
            BinEntry::Item(i) if with_sound(i) => Some(*i),
            _ => None,
        })
    };
    let second = second.expect("the demo's first bin has a second item with sound");
    let long = [first, second].map(|i| d.harness.state().session.project.item(i).unwrap().duration().0);
    if let Some(frames) = first_in_frames {
        let fps = frames * filmcraft_time::TICKS_PER_SECOND as f64 / long[0] as f64;
        d.ok("engine.execute", json!({"command": "file.newSequence", "params": {"name": "Coarse", "width": 1280, "height": 720, "fps": fps}}));
        d.frames(3);
    }
    // zoomed out until both are about 400 px long together, so no preview is cut off by the view
    let pps = 400.0 * filmcraft_time::TICKS_PER_SECOND as f64 / (long[0] + long[1]) as f64;
    let time = &mut d.harness.state_mut().ui.timeline.time;
    (time.points_per_second, time.start) = (pps, filmcraft_time::Tick::ZERO);
    d.ok("engine.execute", json!({"command": "project.select", "params": {"items": [first.0, second.0]}}));
    d.frames(3);

    let (boxes, placed) = d.drag_selection_to_a1(from, &format!("drop-preview-of-two-items{}", if first_in_frames.is_some() { "-coarse" } else { "" }));
    (boxes, placed, pps)
}

/// Several Project items dragged together preview every clip the drop places: a box for each on the track, one after
/// the other and as long as its own clip, where a single box stood for the first item alone.
#[test]
fn several_dragged_items_preview_each_clip_one_after_the_other() {
    let (boxes, placed, _) = drag_two_items(None);
    assert!((boxes[1].min.x - boxes[0].max.x).abs() < 1.5, "the second box starts where the first ends: {boxes:?}");
    let (shown, real) = (boxes[1].width() / boxes[0].width(), placed[1].1 as f32 / placed[0].1 as f32);
    assert!((shown / real - 1.0).abs() < 0.05, "each box is as long as its clip: {shown} shown, {real} placed");
}

/// Placement puts each clip's start and end on the frame grid and starts the next clip where that one ended, so the
/// preview does too: on a sequence whose frames are so long that the first item lasts two and a half of them, its end
/// rounds by half a frame, and the second box still starts as far after the first as the second clip starts after the
/// first.
#[test]
fn several_dragged_items_preview_each_clip_on_the_frame_grid() {
    let (boxes, placed, pps) = drag_two_items(Some(2.5));
    let px = |ticks: i64| (ticks as f64 * pps / filmcraft_time::TICKS_PER_SECOND as f64) as f32;
    let (shown, real) = (boxes[1].min.x - boxes[0].min.x, px(placed[1].0 - placed[0].0));
    assert!((shown - real).abs() < 1.5, "the second box starts where the second clip is placed: {shown} px shown, {real} px placed");
}

/// With the nest toggle off a sequence goes in as its picture and sound clips, as long as they are: captions that run
/// past them are left out, and their end is not rounded to the frame grid. Dragged with another item onto a sequence
/// whose frames are so long that those clips last 2.7 of them, the sequence's box ends where its clips end, not where
/// its captions end or on a frame, and the second box starts where the drop puts the second clip.
#[test]
fn an_unnested_sequence_dragged_with_another_item_previews_its_clips_as_long_as_they_are() {
    let mut d = Driver::demo();
    d.ok("engine.execute", json!({"command": "sequence.nestSequences", "params": {"on": false}}));
    let (media, _) = d.footage_item(false, true).or_else(|| d.footage_item(true, true)).expect("the demo has an item with sound");
    let footage = {
        let p = &d.harness.state().session.project;
        p.root.children.iter().find_map(|e| if let BinEntry::Bin(b) = e { (b.name == "Footage").then_some(b.id) } else { None }).expect("the Footage bin")
    };
    // a sequence in the Footage bin holding the item from its start, with a caption running twice as long
    let made =
        d.ok("engine.execute", json!({"command": "file.newSequence", "params": {"name": "Captioned", "fps": 24, "fromItem": media.0, "bin": footage.0}}));
    let source = ItemId(made["sequence"].as_u64().expect("a sequence"));
    let clips_end = {
        let q = d.harness.state().session.project.sequence(source).unwrap();
        q.video_tracks.iter().chain(&q.audio_tracks).map(|t| t.end().0).max().unwrap()
    };
    let caption_seconds = 2.0 * clips_end as f64 / filmcraft_time::TICKS_PER_SECOND as f64;
    d.ok("engine.execute", json!({"command": "captions.add", "params": {"time": 0, "durationSeconds": caption_seconds}}));
    let source_len = d.harness.state().session.project.item(source).unwrap().duration().0;
    assert!(source_len > clips_end * 3 / 2, "the captions run past the clips: {source_len} against {clips_end}");

    let fps = 2.7 * filmcraft_time::TICKS_PER_SECOND as f64 / clips_end as f64;
    d.ok("engine.execute", json!({"command": "file.newSequence", "params": {"name": "Coarse", "width": 1280, "height": 720, "fps": fps}}));
    let media_len = d.harness.state().session.project.item(media).unwrap().duration().0;
    let pps = 400.0 * filmcraft_time::TICKS_PER_SECOND as f64 / (clips_end + media_len) as f64;
    let time = &mut d.harness.state_mut().ui.timeline.time;
    (time.points_per_second, time.start) = (pps, filmcraft_time::Tick::ZERO);
    d.ok("engine.execute", json!({"command": "project.select", "params": {"items": [source.0, media.0]}}));
    d.frames(4);
    let from = d.rect(&format!("project.item.{}", source.0)).center();
    let (boxes, placed) = d.drag_selection_to_a1(from, "drop-preview-of-an-unnested-sequence-and-an-item");

    let px = |ticks: i64| (ticks as f64 * pps / filmcraft_time::TICKS_PER_SECOND as f64) as f32;
    assert_eq!(placed[0].1, clips_end, "the sequence's clip goes in as long as it is: {placed:?}");
    let (shown, real) = (boxes[0].width(), px(placed[0].1));
    assert!((shown - real).abs() < 1.5, "the sequence's box is as long as its placed clip: {shown} px shown, {real} px placed");
    let (shown, real) = (boxes[1].min.x - boxes[0].min.x, px(placed[1].0 - placed[0].0));
    assert!((shown - real).abs() < 1.5, "the second box starts where the second clip is placed: {shown} px shown, {real} px placed");
}

/// Review on #6616: a marked part shorter than half a sequence frame is placed one sequence frame
/// long (the clip goes on the frame grid, at least one frame), so its preview is that long too.
#[test]
fn a_marked_part_under_half_a_sequence_frame_previews_the_one_frame_clip_the_drop_places() {
    let mut d = Driver::demo_at(10.0);
    let (item, from) = d.footage_item(true, true).expect("the demo has a clip with picture and sound");
    let source_frame = d.harness.state().session.project.item(item).unwrap().frame_rate().frame_duration().0;
    let sequence_frame = d.harness.state().session.sequence_rate().frame_duration().0;
    assert!(2 * source_frame < sequence_frame, "one source frame is under half a sequence frame: {source_frame} vs {sequence_frame}");
    // In and Out on the first frame: one source frame
    d.ok("engine.execute", json!({"command": "project.setMarks", "params": {"item": item.0, "in": 0, "out": 0}}));
    // zoomed in until one sequence frame is 200 px long
    let pps = 2000.0;
    let time = &mut d.harness.state_mut().ui.timeline.time;
    (time.points_per_second, time.start) = (pps, filmcraft_time::Tick::ZERO);
    d.frames(2);
    let previewed = d.previewed_width(from, "V1");
    let q = d.harness.state().session.active_sequence().unwrap();
    let placed = q.video_tracks[0].items.iter().find(|c| c.item == item).expect("the drop placed the clip on V1").duration;
    assert_eq!(placed.0, sequence_frame, "the drop places one sequence frame");
    let expected = (placed.0 as f64 / filmcraft_time::TICKS_PER_SECOND as f64 * pps) as f32;
    assert!((previewed - expected).abs() < expected * 0.05, "the preview is as long as the placed clip: {previewed} px, clip {expected} px");
}

/// A Project item dragged over the picture row with Option held, pressed once the drag is under way, previews and drops
/// its sound alone; with Control its picture alone; with neither, both.
#[test]
fn holding_option_or_control_over_a_dragged_project_item_keeps_one_stream() {
    for (held, shown, placed) in [
        (egui::Modifiers::NONE, vec!["timeline.dropPreview.A1", "timeline.dropPreview.V1"], vec!["A1", "V1"]),
        (egui::Modifiers { alt: true, ..Default::default() }, vec!["timeline.dropPreview.A1"], vec!["A1"]),
        (egui::Modifiers { ctrl: true, ..Default::default() }, vec!["timeline.dropPreview.V1"], vec!["V1"]),
    ] {
        let mut d = Driver::demo();
        let (item, from) = d.footage_item(true, true).expect("a footage item with picture and sound");
        let row = d.rect("timeline.track.V1.target");
        let panel = d.rect("panel.Timeline");
        let to = egui::pos2(panel.min.x + d.harness.state().ui.timeline.header_w + 60.0, row.center().y);
        let button = |pos, pressed, modifiers| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
        d.send(egui::Event::PointerMoved(from));
        d.send(button(from, true, Default::default()));
        for k in 1..=12 {
            d.send(egui::Event::PointerMoved(from.lerp(to, k as f32 / 12.0)));
        }
        d.send(egui::Event::ModifiersChanged(held));
        d.frames(2);
        let now = d.ids("timeline.dropPreview.");
        assert_eq!(now, shown.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>(), "{held:?}: the preview follows the key with the pointer still");
        d.send(button(to, false, held));
        d.frames(4);
        assert_eq!(d.tracks_holding(item), placed.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>(), "{held:?}: the drop lands the streams previewed");
    }
}

/// A sound whose length is not a whole number of frames ends on the last frame inside its media, so two of them
/// dropped together are shown as long and as far apart as they are placed.
#[test]
fn several_dragged_sounds_preview_the_frames_the_drop_places() {
    let mut d = Driver::demo_at(30.0);
    // 30.6 frames of the sequence each
    let items: Vec<u64> = ["One", "Two"]
        .iter()
        .map(|name| {
            let params = json!({"name": name, "video": false, "audio": true, "fps": 100, "seconds": 1.02});
            d.ok("engine.execute", json!({"command": "file.newOfflineFile", "params": params}))["item"].as_u64().expect("a sound")
        })
        .collect();
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    d.ok("engine.execute", json!({"command": "project.view.set", "params": {"view": "list"}}));
    d.frames(4);
    let pps = 200.0;
    let time = &mut d.harness.state_mut().ui.timeline.time;
    (time.points_per_second, time.start) = (pps, filmcraft_time::Tick::ZERO);
    d.ok("engine.execute", json!({"command": "project.select", "params": {"items": items}}));
    d.frames(3);
    let from = d.rect(&format!("project.item.{}", items[0])).center();
    let (boxes, placed) = d.drag_selection_to_a1(from, "drop-preview-of-two-sounds-between-frames");

    let px = |ticks: i64| (ticks as f64 * pps / filmcraft_time::TICKS_PER_SECOND as f64) as f32;
    for (shown, clip) in boxes.iter().zip(&placed) {
        assert!((shown.width() - px(clip.1)).abs() < 1.5, "as long as the placed clip: {} shown, {} placed", shown.width(), px(clip.1));
    }
    let (shown, real) = (boxes[1].min.x - boxes[0].min.x, px(placed[1].0 - placed[0].0));
    assert!((shown - real).abs() < 1.5, "as far apart as the placed clips: {shown} px shown, {real} px placed");
}
