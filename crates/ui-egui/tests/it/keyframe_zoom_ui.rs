//! Zoomed out past the limit of Settings ▸ Timeline ▸ Hide Keyframes When Zoomed Out, the Timeline draws no keyframes
//! and no hidden-keyframes boxes; the Volume line stays and is dragged as a whole.

use crate::support::{Drive, Launch, builder, demo_session, driver, shots_dir};
use filmcraft_project::ClipId;
use serde_json::json;

driver!(Driver);

impl Driver {
    /// The demo with its first audio clip as it comes, on rows 80 points high.
    fn plain() -> (Self, u64) {
        let b = builder().with_size(egui::vec2(1600.0, 1100.0));
        let b = if shots_dir().is_some() { b.wgpu().with_pixels_per_point(2.0) } else { b };
        let mut d = Driver::open(demo_session(), b);
        d.frames(3);
        let seq = d.exec("sequence.inspect", json!({}));
        let clip = seq["audio"][0]["items"][0]["clip"].as_u64().expect("an audio clip on A1");
        d.ok("ui.set", json!({"timeline": {"audioTrackHeight": 80}}));
        (d, clip)
    }

    /// A Volume key of `level` dB at `share` of `clip`.
    fn add_key(&mut self, clip: u64, share: f64, level: f64) {
        let it = self.harness.state().session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.clone();
        let time = it.start.0 + (it.duration.0 as f64 * share) as i64;
        self.exec("effects.addKeyframe", json!({"clip": clip, "effect": "volume", "param": "level", "time": time, "value": level}));
    }

    /// The demo's first audio clip, with two Volume keys on it and one trimmed off its end.
    fn demo() -> (Self, u64) {
        let (mut d, clip) = Self::plain();
        let (start, duration, rate) = {
            let seq = d.harness.state().session.active_sequence().unwrap();
            let it = seq.find_item(ClipId(clip)).unwrap().1;
            (it.start.0, it.duration.0, seq.settings.frame_rate)
        };
        for (share, level) in [(0.2, -6.0), (0.5, -12.0), (0.9, -9.0)] {
            let time = start + (duration as f64 * share) as i64;
            d.exec("effects.addKeyframe", json!({"clip": clip, "effect": "volume", "param": "level", "time": time, "value": level}));
        }
        let frames = duration / rate.frame_duration().0;
        d.exec("timeline.trim", json!({"clip": clip, "edge": "out", "mode": "regular", "deltaFrames": -(frames / 4)}));
        (d, clip)
    }

    fn levels(&self, clip: u64) -> Vec<f64> {
        self.keys(clip).iter().map(|k| k.1).collect()
    }

    /// The `[x, y, w, h]` of the element `id` as points.
    fn rect(&mut self, id: &str) -> egui::Rect {
        self.frames(2);
        let [x, y, w, h] = self.expect_rect(id).map(|v| v as f32);
        egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    }

    fn send(&mut self, event: egui::Event) {
        self.harness.input_mut().events.push(event);
        self.frames(1);
    }

    fn button(&mut self, pos: egui::Pos2, pressed: bool) {
        self.send(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
    }

    /// Presses at `from` and moves to `to` in a few steps, the button still down.
    fn hold(&mut self, from: egui::Pos2, to: egui::Pos2) {
        self.send(egui::Event::PointerMoved(from));
        self.button(from, true);
        for step in 1..=4 {
            self.send(egui::Event::PointerMoved(from + (to - from) * (step as f32 / 4.0)));
        }
    }

    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        self.hold(from, to);
        self.button(to, false);
        self.frames(3);
    }

    fn undo_steps(&self) -> usize {
        self.harness.state().session.history.undo.len()
    }

    /// Keys of `lane` of track A1 at whole seconds from 4 on, the lane shown.
    fn lane(&mut self, lane: &str, values: &[f64]) {
        let rate = self.harness.state().session.active_sequence().unwrap().settings.frame_rate;
        for (n, value) in values.iter().enumerate() {
            let time = rate.snap(filmcraft_time::Tick::from_seconds_f64(4.0 + n as f64)).0;
            self.exec("mixer.setKeyframe", json!({"strip": "A1", "lane": lane, "time": time, "value": value}));
        }
        let track = self.harness.state().session.active_sequence().unwrap().audio_tracks[0].id.0;
        self.harness.state_mut().ui.timeline.track_lanes.insert(track, lane.to_owned());
    }

    fn lane_values(&self, lane: &str) -> Vec<f64> {
        let seq = self.harness.state().session.active_sequence().unwrap();
        seq.audio_tracks[0].lane_keyframes(lane).iter().map(|k| k.value.as_f64().unwrap()).collect()
    }

    fn zoom(&mut self, pps: f64) {
        self.ok("ui.set", json!({"timeline": {"pps": pps, "scroll": 0.0}}));
        self.frames(3);
    }

    /// Whether the line shows its keys, and whether the clip has its hidden-keys box: one goes with the other.
    fn keys_shown(&mut self, clip: u64) -> bool {
        use egui_kittest::kittest::{NodeT as _, Queryable as _};
        self.frames(2);
        assert!(self.element_rect(&format!("timeline.clip.{clip}.volume")).is_some(), "the line itself stays");
        let shown = self.element_rect(&format!("timeline.clip.{clip}.volume.kf.0")).is_some();
        let says = egui_kittest::kittest::by().predicate(|node| node.description().is_some_and(|text| text.contains("Keyframes hidden")));
        let boxed = self.harness.query_all(says).any(|node| node.accesskit_node().description().is_some());
        let all = self.ids(&format!("timeline.clip.{clip}"));
        let at = self.element_rect(&format!("timeline.clip.{clip}"));
        assert_eq!(
            shown,
            boxed,
            "the box goes with the keys: {all:?} {at:?} {:?} {:?}",
            self.keys(clip),
            self.harness.state().session.active_sequence().unwrap().find_item(ClipId(clip)).map(|(_, it)| (it.source_in, it.duration, it.speed))
        );
        shown
    }

    /// The media time and level of each Volume key of `clip`.
    fn keys(&self, clip: u64) -> Vec<(i64, f64)> {
        let seq = self.harness.state().session.active_sequence().unwrap();
        let it = seq.find_item(ClipId(clip)).unwrap().1;
        let level = it.effects.iter().find(|e| e.effect == "volume").and_then(|e| e.param("level")).unwrap();
        level.keyframes.iter().map(|k| (k.time.0, k.value.as_f64().unwrap())).collect()
    }

    /// An Opacity key on the first video clip, past the end it is then trimmed to.
    fn video_key_trimmed_off(&mut self) {
        let seq = self.exec("sequence.inspect", json!({}));
        let clip = seq["video"][0]["items"][0]["clip"].as_u64().expect("a video clip on V1");
        let (start, duration, rate) = {
            let seq = self.harness.state().session.active_sequence().unwrap();
            let it = seq.find_item(ClipId(clip)).unwrap().1;
            (it.start.0, it.duration.0, seq.settings.frame_rate)
        };
        let time = start + duration * 9 / 10;
        self.exec("effects.addKeyframe", json!({"clip": clip, "effect": "opacity", "param": "opacity", "time": time, "value": 50.0}));
        let frames = duration / rate.frame_duration().0;
        self.exec("timeline.trim", json!({"clip": clip, "edge": "out", "mode": "regular", "deltaFrames": -(frames / 4)}));
    }

    /// How many clips say they hide keyframes: the ones with a box.
    fn boxes(&mut self) -> usize {
        use egui_kittest::kittest::Queryable as _;
        self.frames(2);
        let says = egui_kittest::kittest::by().predicate(|node| node.description().is_some_and(|text| text.contains("Keyframes hidden")));
        self.harness.query_all(says).count()
    }

    fn shot(&mut self, clip: u64, name: &str) {
        let Some(dir) = shots_dir() else { return };
        std::fs::create_dir_all(&dir).unwrap();
        for _ in 0..30 {
            self.frames(1);
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let [x, y, w, h] = self.expect_rect(&format!("timeline.clip.{clip}")).map(|v| v as f32 * 2.0);
        let image = self.harness.render().expect("wgpu render");
        let (left, top) = ((x - 40.0).max(0.0) as u32, (y - 150.0).max(0.0) as u32);
        let (width, height) = ((w + 200.0) as u32, (h + 170.0) as u32);
        let part = image::imageops::crop_imm(&image, left, top, width.min(image.width() - left), height.min(image.height() - top));
        part.to_image().save(dir.join(format!("{name}.png"))).unwrap();
    }
}

#[test]
fn keyframes_and_their_box_leave_below_the_limit_but_not_for_the_pen() {
    let (mut d, clip) = Driver::demo();
    d.video_key_trimmed_off();
    for theme in ["light", "darkest"] {
        d.ok("ui.set", json!({"theme": theme}));
        d.zoom(14.1);
        assert!(d.keys_shown(clip), "just above the limit");
        assert_eq!(d.boxes(), 2, "the video clip's box and the audio clip's");
        d.shot(clip, &format!("zoom-above-{theme}"));
        d.zoom(13.9);
        assert!(!d.keys_shown(clip), "just below the limit");
        assert_eq!(d.boxes(), 0);
        d.shot(clip, &format!("zoom-below-{theme}"));
    }
    d.ok("ui.set", json!({"tool": "pen"}));
    assert!(d.keys_shown(clip), "the Pen works keys at every zoom");
    d.ok("ui.set", json!({"tool": "selection"}));
    assert!(!d.keys_shown(clip));
    d.exec("prefs.set", json!({"key": "timeline.hideZoomedKeyframes", "value": false}));
    d.zoom(2.0);
    assert!(d.keys_shown(clip), "switched off");
    d.exec("prefs.set", json!({"key": "timeline.hideZoomedKeyframes", "value": true}));
    d.exec("prefs.set", json!({"key": "timeline.keyframeZoomLimit", "value": 1.5}));
    assert!(d.keys_shown(clip), "a lower limit");
}

#[test]
fn a_line_without_its_keys_is_dragged_as_a_whole() {
    let (mut d, clip) = Driver::demo();
    d.zoom(10.0);
    let before = d.keys(clip);
    let undo = d.harness.state().session.history.undo.len();
    let [x, y, w, h] = d.expect_rect(&format!("timeline.clip.{clip}.volume")).map(|v| v as f32);
    let at = egui::pos2(x + w * 0.3, y + h / 2.0);
    let drag = |d: &mut Driver, event: egui::Event| {
        d.harness.input_mut().events.push(event);
        d.frames(1);
    };
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    drag(&mut d, egui::Event::PointerMoved(at));
    drag(&mut d, button(at, true));
    drag(&mut d, egui::Event::PointerMoved(at + egui::vec2(0.0, -4.0)));
    drag(&mut d, egui::Event::PointerMoved(at + egui::vec2(0.0, -8.0)));
    drag(&mut d, button(at + egui::vec2(0.0, -8.0), false));
    d.frames(3);
    let after = d.keys(clip);
    assert_eq!(after.len(), before.len(), "no keyframe is added");
    let moved: Vec<f64> = after.iter().zip(&before).map(|(a, b)| a.1 - b.1).collect();
    assert!(moved[0] > 0.1 && moved.iter().all(|m| (m - moved[0]).abs() < 1e-6), "every key moved alike: {moved:?}");
    assert_eq!(after.iter().map(|k| k.0).collect::<Vec<_>>(), before.iter().map(|k| k.0).collect::<Vec<_>>(), "none in time");
    assert_eq!(d.harness.state().session.history.undo.len(), undo + 1, "one undo step");
}

#[test]
fn track_automation_keys_leave_below_the_limit() {
    let (mut d, _) = Driver::demo();
    let rate = d.harness.state().session.active_sequence().unwrap().settings.frame_rate;
    for seconds in [1.0, 3.0] {
        let time = rate.snap(filmcraft_time::Tick::from_seconds_f64(seconds)).0;
        d.exec("mixer.setKeyframe", json!({"strip": "A1", "lane": "volume", "time": time, "value": -6.0 - seconds}));
    }
    let track = d.harness.state().session.active_sequence().unwrap().audio_tracks[0].id.0;
    d.harness.state_mut().ui.timeline.track_lanes.insert(track, "volume".to_owned());
    let id = "timeline.track.A1.lane";
    d.zoom(20.0);
    assert!(d.element_rect(&format!("{id}.kf.0")).is_some(), "premise: the track's keys show");
    d.zoom(13.0);
    assert!(d.element_rect(id).is_some() && d.element_rect(&format!("{id}.kf.0")).is_none(), "the line stays, its keys leave");
}

/// The Timeline's wrench menu stores the zoom in view as the limit, so the keys leave at it.
#[test]
fn the_wrench_menu_hides_keyframes_from_the_zoom_in_view() {
    let (mut d, clip) = Driver::demo();
    d.exec("prefs.set", json!({"key": "timeline.hideZoomedKeyframes", "value": false}));
    d.zoom(40.0);
    assert!(d.keys_shown(clip));
    d.click("timeline.toggle.settings");
    d.click("timeline.settings.hideKeyframesFromZoom");
    let timeline = &d.harness.state().session.prefs.timeline;
    assert!(timeline.hide_zoomed_keyframes && (timeline.keyframe_zoom_limit - 40.0).abs() < 0.02, "{}", timeline.keyframe_zoom_limit);
    assert!(!d.keys_shown(clip), "hidden at the zoom it was chosen at");
    d.zoom(41.0);
    assert!(d.keys_shown(clip), "and shown closer in");
}

#[test]
fn a_keyframe_being_dragged_stays_when_the_pen_is_put_down() {
    let (mut d, clip) = Driver::demo();
    d.zoom(10.0);
    d.ok("ui.set", json!({"tool": "pen"}));
    let [x, y, w, h] = d.expect_rect(&format!("timeline.clip.{clip}.volume.kf.0")).map(|v| v as f32);
    let at = egui::pos2(x + w / 2.0, y + h / 2.0);
    d.ok("ui.drag", json!({"from": {"x": at.x, "y": at.y}, "to": {"x": at.x, "y": at.y - 6.0}, "steps": 4, "hold": true}));
    d.frames(2);
    d.ok("ui.set", json!({"tool": "selection"}));
    assert!(d.keys_shown(clip), "drawn while it is dragged");
    d.ok("ui.release", json!({}));
    d.frames(3);
    assert!(!d.keys_shown(clip), "and gone when it is let go");
}

/// Delete takes what is in view: a keyframe selected closer in is left alone once it is not drawn.
#[test]
fn delete_leaves_a_selected_keyframe_that_is_not_drawn() {
    let (mut d, clip) = Driver::demo();
    d.zoom(40.0);
    let [x, y, w, h] = d.expect_rect(&format!("timeline.clip.{clip}.volume.kf.0")).map(|v| v as f32);
    let at = egui::pos2(x + w / 2.0, y + h / 2.0);
    d.ok("ui.click", json!({"x": at.x, "y": at.y, "modifiers": {"shift": true}}));
    d.frames(3);
    d.zoom(10.0);
    let before = d.keys(clip);
    d.harness.key_press(egui::Key::Delete);
    d.frames(4);
    assert_eq!(d.keys(clip), before, "the keyframe that is not drawn stays");
    // premise: the same selection, drawn again, is what Delete takes
    d.zoom(40.0);
    d.harness.key_press(egui::Key::Delete);
    d.frames(4);
    assert_eq!(d.keys(clip).len(), before.len() - 1);
}

/// A key at silence, or at +15 dB, does not hold the others: they go on until the first of them reaches an end, and a
/// key below what the line shows is not raised into it.
#[test]
fn keys_at_the_ends_do_not_hold_a_whole_line() {
    let (mut d, clip) = Driver::plain();
    for (share, level) in [(0.1, -96.0), (0.3, 0.0), (0.6, 0.0), (0.9, -96.0)] {
        d.add_key(clip, share, level);
    }
    d.zoom(14.0);
    let line = d.rect(&format!("timeline.clip.{clip}.volume"));
    let top = egui::pos2(line.left() + line.width() * 0.45, line.top() + 1.0);
    d.drag(top, top + egui::vec2(0.0, 10.0));
    let after = d.levels(clip);
    assert!(after[1] < -1.0 && after[1] == after[2], "the louder keys come down: {after:?}");
    assert_eq!((after[0], after[3]), (-96.0, -96.0), "silence stays");

    let (mut d, clip) = Driver::plain();
    for (share, level) in [(0.6, -6.0), (0.75, -12.0), (0.9, -9.0)] {
        d.add_key(clip, share, level);
    }
    d.zoom(14.0);
    let id = format!("timeline.clip.{clip}.volume");
    let line = d.rect(&id);
    let at = egui::pos2(line.left() + line.width() * 0.35, line.top() + 1.0);
    d.drag(at, at - egui::vec2(0.0, 300.0));
    let up = d.levels(clip);
    assert!(up.iter().zip([15.0, 9.0, 12.0]).all(|(a, b)| (a - b).abs() < 1e-6), "stopped with the first key at the top: {up:?}");
    let line = d.rect(&id);
    let at = egui::pos2(line.left() + line.width() * 0.35, line.top() + 1.0);
    d.drag(at, at + egui::vec2(0.0, 300.0));
    let down = d.levels(clip);
    assert!(down.iter().zip([-90.0, -96.0, -93.0]).all(|(a, b)| (a - b).abs() < 1e-6), "stopped with the first key at silence: {down:?}");

    let (mut d, clip) = Driver::plain();
    for (share, level) in [(0.2, 0.0), (0.5, 0.0), (0.8, -200.0)] {
        d.add_key(clip, share, level);
    }
    d.zoom(14.0);
    let line = d.rect(&format!("timeline.clip.{clip}.volume"));
    let top = egui::pos2(line.left() + line.width() * 0.35, line.top() + 1.0);
    d.drag(top, top + egui::vec2(0.0, 10.0));
    let after = d.levels(clip);
    assert!(after[0] < -1.0 && after[2] == -200.0, "{after:?}");
}

/// The tip of a whole-line drag reads the level the line stops at, not the pointer's.
#[test]
fn the_tip_of_a_whole_line_drag_stops_with_the_line() {
    let (mut d, clip) = Driver::plain();
    for (share, level) in [(0.6, -6.0), (0.9, 10.0)] {
        d.add_key(clip, share, level);
    }
    d.zoom(14.0);
    let line = d.rect(&format!("timeline.clip.{clip}.volume"));
    let low = egui::pos2(line.left() + line.width() * 0.35, line.bottom() - 1.0);
    d.hold(low, egui::pos2(low.x, line.top()));
    d.send(egui::Event::PointerMoved(egui::pos2(low.x, line.top() - 1.0)));
    let tip = d.harness.state().tl.preview.tip().expect("a tip");
    let shown: f64 = tip.trim_end_matches(" dB").parse().expect("a level");
    let levels = d.levels(clip);
    assert_eq!(levels[1], 15.0, "premise: stopped at the top");
    assert!((shown - levels[0]).abs() < 0.6, "the grabbed level as it stands: {tip} against {levels:?}");
}

/// Zooming in past the limit while a whole line is held does not change what the drag is: its shape is kept.
#[test]
fn a_whole_line_drag_stays_one_when_the_zoom_passes_the_limit() {
    let (mut d, clip) = Driver::plain();
    for (share, level) in [(0.6, -6.0), (0.75, -12.0), (0.9, -9.0)] {
        d.add_key(clip, share, level);
    }
    d.zoom(14.0);
    let line = d.rect(&format!("timeline.clip.{clip}.volume"));
    let at = egui::pos2(line.left() + line.width() * 0.35, line.top() + 1.0);
    d.hold(at, at - egui::vec2(0.0, 6.0));
    d.ok("ui.set", json!({"timeline": {"pps": 30.0}}));
    d.frames(3);
    assert!(d.element_rect(&format!("timeline.clip.{clip}.volume.kf.0")).is_some(), "premise: closer in than the limit");
    d.send(egui::Event::PointerMoved(at + egui::vec2(0.0, 300.0)));
    d.button(at + egui::vec2(0.0, 300.0), false);
    d.frames(3);
    let down = d.levels(clip);
    assert!(down.iter().zip([-90.0, -96.0, -93.0]).all(|(a, b)| (a - b).abs() < 1e-6), "{down:?}");
}

/// A line with hundreds of keys costs one edit for each move of the pointer, and is one undo step.
#[test]
fn a_long_line_is_one_edit_for_each_update() {
    let (mut d, clip) = Driver::plain();
    for n in 0..300 {
        d.add_key(clip, 0.001 + f64::from(n) * 0.0033, -12.0);
    }
    d.zoom(10.0);
    let line = d.rect(&format!("timeline.clip.{clip}.volume"));
    let at = egui::pos2(line.left() + line.width() * 0.5, line.center().y);
    d.hold(at, at - egui::vec2(0.0, 8.0));
    for step in 1..=3 {
        let revision = d.harness.state().session.revision;
        d.send(egui::Event::PointerMoved(at - egui::vec2(0.0, 8.0 + step as f32 * 2.0)));
        assert_eq!(d.harness.state().session.revision, revision + 1, "one edit for one move");
    }
    d.button(at - egui::vec2(0.0, 14.0), false);
    d.frames(3);
    let after = d.levels(clip);
    assert!(after[0] > -11.0 && after.iter().all(|v| *v == after[0]), "all moved: {after:?}");
    d.exec("edit.undo", json!({}));
    assert!(d.levels(clip).iter().all(|v| *v == -12.0), "one undo step");
}

/// A track line dragged past the top keeps its shape.
#[test]
fn a_whole_track_line_stops_with_its_first_key_at_an_end() {
    let (mut d, _) = Driver::plain();
    d.lane("volume", &[0.0, 10.0]);
    d.zoom(10.0);
    let undo = d.undo_steps();
    let line = d.rect("timeline.track.A1.lane");
    let low = egui::pos2(line.left() + 25.0, line.bottom() - 1.0);
    d.drag(low, egui::pos2(low.x, line.top() - 300.0));
    assert_eq!(d.lane_values("volume"), vec![5.0, 15.0]);
    assert_eq!(d.undo_steps(), undo + 1, "one undo step");
}

/// A Mute line with both values has nothing between them to move by, so a drag of the whole line leaves its pattern;
/// one with a single value is switched by the same drag.
#[test]
fn a_whole_mute_line_with_both_values_stays() {
    for (values, expected, steps) in [([0.0, 1.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], 0), ([0.0; 4], [1.0; 4], 1)] {
        let (mut d, _) = Driver::plain();
        d.lane("mute", &values);
        d.zoom(10.0);
        let undo = d.undo_steps();
        let line = d.rect("timeline.track.A1.lane");
        // before the first key, where the line runs at its value: off, along the bottom
        let low = egui::pos2(line.left() + 25.0, line.bottom() - 6.0);
        d.drag(low, egui::pos2(low.x, low.y - 300.0));
        assert_eq!(d.lane_values("mute"), expected, "from {values:?}");
        assert_eq!(d.undo_steps(), undo + steps, "from {values:?}");
    }
}

/// A lane with more keys than one command takes is still dragged as a whole, in one undo step.
#[test]
fn a_track_line_with_more_than_1024_keys_is_dragged() {
    let (mut d, _) = Driver::plain();
    let rate = d.harness.state().session.active_sequence().unwrap().settings.frame_rate;
    let keys: Vec<_> = (0..1100).map(|n| json!([(30 + n) * rate.frame_duration().0, -12.0])).collect();
    for block in keys.chunks(1000) {
        d.exec("mixer.setKeyframe", json!({"strip": "A1", "lane": "volume", "keys": block}));
    }
    d.lane("volume", &[]);
    d.zoom(10.0);
    let undo = d.undo_steps();
    let line = d.rect("timeline.track.A1.lane");
    let at = egui::pos2(line.left() + 40.0, line.center().y);
    d.drag(at, at - egui::vec2(0.0, 8.0));
    let after = d.lane_values("volume");
    assert_eq!(after.len(), 1100);
    assert!(after[0] > -11.0 && after.iter().all(|v| *v == after[0]), "all moved: {} {}", after[0], d.harness.state().ui.status);
    assert_eq!(d.undo_steps(), undo + 1, "one undo step");
}

/// Shift pressed and let go in a drag of one of two selected clips' lines: the dragged line stays whole.
#[test]
fn shift_in_a_whole_line_drag_moves_every_key() {
    let (mut d, clip) = Driver::plain();
    let seq = d.exec("sequence.inspect", json!({}));
    let other = seq["audio"][0]["items"][1]["clip"].as_u64().expect("a second clip on A1");
    for (share, level) in [(0.2, -12.0), (0.35, -6.0), (0.65, -6.0), (0.8, -15.0)] {
        d.add_key(clip, share, level);
    }
    let it = d.harness.state().session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.clone();
    d.exec("playhead.set", json!({"time": it.start.0 + it.duration.0 / 2}));
    d.exec("timeline.select", json!({"clips": [clip, other], "linked": false}));
    d.zoom(14.0);
    let before = d.levels(clip);
    let line = d.rect(&format!("timeline.clip.{clip}.volume"));
    let at = egui::pos2(line.left() + line.width() * 0.5, line.top() + 1.0);
    let to = at - egui::vec2(0.0, 8.0);
    d.hold(at, to);
    d.send(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    d.frames(2);
    d.send(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    d.frames(2);
    let moved: Vec<f64> = d.levels(clip).iter().zip(&before).map(|(a, b)| a - b).collect();
    assert!(moved[0] > 0.1 && moved.iter().all(|m| (m - moved[0]).abs() < 1e-6), "every key moved alike: {moved:?}");
    // going alone again, it stops where its first key reaches silence
    let low = egui::pos2(at.x, at.y + 300.0);
    d.send(egui::Event::PointerMoved(low));
    d.button(low, false);
    d.frames(3);
    let down = d.levels(clip);
    assert!(down.iter().zip([-93.0, -87.0, -87.0, -96.0]).all(|(a, b)| (a - b).abs() < 1e-6), "{down:?}");
}

/// Zoomed out, a clip with one plain level follows the pointer after Shift is let go, also from far below the lowest
/// level its line shows.
#[test]
fn a_quiet_clip_without_keys_follows_the_pointer_after_shift() {
    let (mut d, clip) = Driver::plain();
    let seq = d.exec("sequence.inspect", json!({}));
    let other = seq["audio"][0]["items"][1]["clip"].as_u64().expect("a second clip on A1");
    d.exec("effects.setParam", json!({"clip": clip, "effect": "volume", "param": "level", "value": -200.0}));
    d.exec("timeline.select", json!({"clips": [clip, other], "linked": false}));
    d.zoom(14.0);
    let level = |d: &Driver, clip: u64| {
        let seq = d.harness.state().session.active_sequence().unwrap();
        seq.find_item(ClipId(clip))
            .unwrap()
            .1
            .effects
            .iter()
            .find(|e| e.effect == "volume")
            .and_then(|e| e.param("level"))
            .and_then(|p| p.value.as_f64())
            .unwrap()
    };
    let beside = level(&d, other);
    let line = d.rect(&format!("timeline.clip.{clip}.volume"));
    // the line lies along the bottom of its clip
    let body = d.rect(&format!("timeline.clip.{clip}"));
    let at = egui::pos2(line.left() + line.width() * 0.5, line.top() + 1.0);
    let to = egui::pos2(at.x, body.center().y);
    d.hold(at, to);
    let pointed = level(&d, clip);
    assert!(pointed > -96.0, "premise: raised into the range the line shows: {pointed}");
    d.send(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    d.frames(2);
    d.send(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    d.frames(2);
    assert_eq!(level(&d, clip), pointed, "it stands where the pointer is");
    d.button(to, false);
    d.frames(3);
    assert_eq!((level(&d, clip), level(&d, other)), (pointed, beside));
}

/// Dragging one of two selected keyframes keeps them drawn when the Pen is put down.
#[test]
fn selected_keyframes_being_dragged_stay_when_the_pen_is_put_down() {
    let (mut d, clip) = Driver::demo();
    d.zoom(10.0);
    d.ok("ui.set", json!({"tool": "pen"}));
    for n in 0..2 {
        let at = d.rect(&format!("timeline.clip.{clip}.volume.kf.{n}")).center();
        d.ok("ui.click", json!({"x": at.x, "y": at.y, "modifiers": {"shift": true}}));
        d.frames(3);
    }
    let before = d.levels(clip);
    let at = d.rect(&format!("timeline.clip.{clip}.volume.kf.0")).center();
    d.hold(at, at - egui::vec2(0.0, 6.0));
    d.ok("ui.set", json!({"tool": "selection"}));
    assert!(d.keys_shown(clip), "drawn while they are dragged");
    d.send(egui::Event::PointerMoved(at - egui::vec2(0.0, 10.0)));
    d.button(at - egui::vec2(0.0, 10.0), false);
    d.frames(3);
    let after = d.levels(clip);
    assert!(after[0] > before[0] && after[1] > before[1], "both moved: {before:?} {after:?}");
    assert!(!d.keys_shown(clip), "and gone when they are let go");
}

/// A key drag whose lane goes away ends with no event: the keys are left out again all the same.
#[test]
fn a_key_drag_that_lost_its_lane_does_not_keep_keys_drawn() {
    let (mut d, clip) = Driver::demo();
    let first = d.harness.state().session.state.active_sequence.expect("a sequence").0;
    d.exec("file.newSequence", json!({"name": "Other"}));
    let other = d.harness.state().session.state.active_sequence.expect("a sequence").0;
    d.exec("sequence.open", json!({"item": first}));
    d.zoom(40.0);
    let at = d.rect(&format!("timeline.clip.{clip}.volume.kf.0")).center();
    d.hold(at, at - egui::vec2(0.0, 6.0));
    d.exec("sequence.open", json!({"item": other}));
    d.frames(3);
    d.button(at, false);
    d.frames(3);
    d.exec("sequence.open", json!({"item": first}));
    d.zoom(10.0);
    assert!(!d.keys_shown(clip));
}

/// Delete takes what is in view: a keyframe selected on a taller row is left alone on a small one.
#[test]
fn delete_leaves_a_selected_keyframe_on_a_small_track() {
    let (mut d, clip) = Driver::demo();
    d.zoom(40.0);
    let at = d.rect(&format!("timeline.clip.{clip}.volume.kf.0")).center();
    d.ok("ui.click", json!({"x": at.x, "y": at.y, "modifiers": {"shift": true}}));
    d.frames(3);
    d.ok("ui.set", json!({"timeline": {"audioTrackHeight": 30}}));
    d.frames(3);
    let before = d.keys(clip);
    d.harness.key_press(egui::Key::Delete);
    d.frames(4);
    assert_eq!(d.keys(clip), before, "the keyframe that is not drawn stays");
}

/// The limit reaches as far as the Timeline zooms.
#[test]
fn the_limit_can_be_set_at_the_closest_zooms() {
    let (mut d, _) = Driver::plain();
    d.zoom(15_000.0);
    d.click("timeline.toggle.settings");
    d.click("timeline.settings.hideKeyframesFromZoom");
    let app = d.harness.state();
    assert!(app.session.prefs.timeline.hides_keyframes_at(app.ui.timeline.time.points_per_second), "{}", app.session.prefs.timeline.keyframe_zoom_limit);
}
