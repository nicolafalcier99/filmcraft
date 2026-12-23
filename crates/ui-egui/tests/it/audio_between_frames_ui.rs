//! Headless UI tests of Edit Audio Between Frames, the Timeline's switch for editing audio in audio time units: while
//! it is on, a drag that takes audio clips alone lands on the samples of the sequence, between its frames; a drag that
//! takes a video clip too stays on frames. The real `FilmcraftApp` under `egui_kittest` with the demo project, the
//! pointer moving a few pixels per frame as a mouse does.
//!
//! With `FILMCRAFT_UI_SHOTS=<dir>` the tests also render the UI with wgpu and write PNGs there.

use crate::support::{Drive, Launch, builder, demo_session, driver, pointer_drag, reveal_in_effect_controls, save_shot, with_shots};
use egui::pos2;
use filmcraft_project::{ClipId, TrackItem};
use filmcraft_time::{FrameRate, Tick};
use serde_json::{Value, json};

const BUTTON: &str = "timeline.toggle.audioBetweenFrames";
const COMMAND: &str = "view.editAudioBetweenFrames";
/// The demo's music on A2: an audio clip with no picture linked to it.
const MUSIC: &str = "Ambient_Score.wav";

driver!(Driver);

impl Driver {
    /// The demo project with snapping off, so drags land where the pointer goes.
    fn demo() -> Self {
        let mut session = demo_session();
        session.execute("sequence.snap", json!({"on": false})).expect("snapping off");
        let mut d = Self::open(session, with_shots(builder().with_size(egui::vec2(1600.0, 1100.0)).with_step_dt(1.0 / 60.0)));
        d.ok("ui.elements", json!({"prefix": "timeline.clip."}));
        d
    }

    /// The music clip, and the first clip of V1 with the audio linked to it on A1.
    fn clips(&self) -> (u64, u64, u64) {
        let seq = self.harness.state().session.active_sequence().expect("sequence");
        let music = seq.audio_tracks.iter().flat_map(|t| &t.items).find(|i| i.name == MUSIC).expect("the music").id.0;
        let video = &seq.video_tracks[0].items[0];
        let audio = seq.audio_tracks[0].items.iter().find(|i| i.link.is_some() && i.link == video.link).expect("linked audio").id.0;
        (music, video.id.0, audio)
    }

    /// A clip's start and end.
    fn span(&self, clip: u64) -> (Tick, Tick) {
        let seq = self.harness.state().session.active_sequence().expect("sequence");
        let (_, it) = seq.find_item(ClipId(clip)).expect("clip");
        (it.start, it.end())
    }

    /// Whether `t` is on a frame of the sequence, and whether it is on one of its audio samples.
    fn on_grids(&self, t: Tick) -> (bool, bool) {
        let settings = &self.harness.state().session.active_sequence().expect("sequence").settings;
        let samples = FrameRate::new(i64::from(settings.sample_rate), 1);
        (settings.frame_rate.snap_nearest(t) == t, samples.snap_nearest(t) == t)
    }

    /// Screen x of a clip's Out edge and a y in the band of its track where edges are grabbed.
    fn out_edge(&mut self, clip: u64) -> (f32, f32) {
        let o = self.ok("ui.timeline.locate", json!({"clip": clip, "edge": "out"}));
        let id = format!("timeline.clip.{clip}");
        let els = self.ok("ui.elements", json!({"prefix": id}));
        let el = els.as_array().expect("elements").iter().find(|e| e["id"] == id.as_str()).unwrap_or_else(|| panic!("no {id}: {els}")).clone();
        (o["x"].as_f64().expect("x") as f32 + 2.0, el["rect"][1].as_f64().expect("rect") as f32 + 8.0)
    }

    /// Drags the Out edge of `clip` to the left by `by` points and lets go.
    fn trim_out(&mut self, clip: u64, by: f32) {
        let (x, y) = self.out_edge(clip);
        pointer_drag(self, pos2(x - 3.0, y), pos2(x - 3.0 - by, y), 12);
        self.frames(2);
    }

    /// Whether the View menu shows the switch checked.
    fn checked(&mut self) -> Value {
        let menus = self.ok("ui.menu.list", json!({}));
        menus.as_array().unwrap().iter().find(|m| m["id"] == COMMAND).expect("View ▸ Edit Audio Between Frames")["checked"].clone()
    }

    /// A clip as the sequence holds it now.
    fn item(&self, clip: u64) -> TrackItem {
        self.harness.state().session.active_sequence().expect("sequence").find_item(ClipId(clip)).expect("clip").1.clone()
    }

    /// The frame `n` frames after the music's start, on the sequence's frame grid.
    fn music_frame(&self, n: i64) -> Tick {
        let (music, ..) = self.clips();
        let rate = self.harness.state().session.sequence_rate();
        rate.tick_of(rate.frame_at(self.span(music).0) + n)
    }

    /// The timeline times of the music's volume keys, in time order.
    fn music_keys(&self) -> Vec<Tick> {
        let (music, ..) = self.clips();
        let it = self.item(music);
        let level = it.effect("volume").and_then(|e| e.param("level")).expect("the music's Volume level");
        // the music plays at its own speed, forward: a key's media time is its clip time
        level.keyframes.iter().map(|k| it.start + (k.time - it.source_in)).collect()
    }

    /// The music with volume keys 10 and 30 frames after its start, zoomed in to 600 points a second (some 25 points a
    /// frame) with its first key in view.
    fn music_with_keys(&mut self) -> u64 {
        let (music, ..) = self.clips();
        for n in [10, 30] {
            let at = self.music_frame(n);
            self.exec("effects.addKeyframe", json!({"clip": music, "effect": "volume", "param": "level", "time": at.0}));
        }
        let scroll = (self.music_frame(10) - Tick::from_seconds_f64(0.5)).max(Tick::ZERO).seconds();
        self.ok("ui.set", json!({"timeline": {"pps": PPS, "scroll": scroll}}));
        self.frames(3);
        music
    }

    /// Points on the timeline for `frames` of the sequence at the zoom of [`Driver::music_with_keys`].
    fn frame_points(&self, frames: f64) -> f32 {
        (self.harness.state().session.sequence_rate().frame_duration().seconds() * frames * PPS) as f32
    }

    /// The centre of the element `id`.
    fn centre_of(&mut self, id: &str) -> egui::Pos2 {
        self.frames(2);
        let r = self.element_rect(id).unwrap_or_else(|| panic!("no element {id}"));
        pos2((r[0] + r[2] / 2.0) as f32, (r[1] + r[3] / 2.0) as f32)
    }
}

/// Points a second of the timeline in the keyframe tests: a frame of the demo's 23.976 fps is some 25 points.
const PPS: f64 = 600.0;

/// The Timeline's button and View ▸ Edit Audio Between Frames are one switch, off at first; it is kept with the
/// window's setup, not in the project.
#[test]
fn the_timeline_button_and_the_view_menu_item_are_one_switch_kept_out_of_the_project() {
    let mut d = Driver::demo();
    d.frames(2);
    let project = serde_json::to_string(&d.harness.state().session.project).expect("project");
    assert_eq!(d.checked(), false, "off at first: every drag lands on frames");
    d.ok("ui.click", json!({"id": BUTTON}));
    d.frames(3);
    assert_eq!(d.checked(), true, "a click on the button turns it on, and the menu item shows it");
    d.menu(COMMAND);
    d.frames(2);
    assert_eq!(d.checked(), false, "the menu item turns it off again");
    assert_eq!(serde_json::to_string(&d.harness.state().session.project).expect("project"), project, "the switch changes nothing in the project");
}

/// With the switch off the music's Out edge lands on a frame, as every edit does. With it on, the same drag lands on
/// an audio sample between two frames.
#[test]
fn an_audio_clip_alone_trims_between_frames_only_while_the_switch_is_on() {
    let mut d = Driver::demo();
    let (music, ..) = d.clips();
    let (_, before) = d.span(music);
    d.trim_out(music, 40.3);
    let (_, off) = d.span(music);
    assert!(off < before, "the drag trimmed the music: {before:?} → {off:?}");
    assert!(d.on_grids(off).0, "with the switch off the edge is on a frame: {off:?}");
    d.exec(COMMAND, json!({"on": true}));
    d.frames(2);
    save_shot(&mut d, 10, "audio-between-frames-on.png");
    d.trim_out(music, 40.3);
    let (_, on) = d.span(music);
    assert!(on < off, "the second drag trimmed it again: {off:?} → {on:?}");
    assert_eq!(d.on_grids(on), (false, true), "with the switch on the edge is on a sample between two frames: {on:?}");
    // a move of the music alone goes between frames too
    let (x, y) = d.out_edge(music);
    pointer_drag(&mut d, pos2(x - 120.0, y + 6.0), pos2(x - 120.0 + 30.3, y + 6.0), 12);
    d.frames(2);
    let (start, _) = d.span(music);
    assert!(start > Tick::ZERO, "the drag moved the music");
    assert_eq!(d.on_grids(start), (false, true), "and its start is on a sample between two frames: {start:?}");
}

/// A drag that takes a video clip stays on frames with the switch on: the audio of a linked pair is trimmed with its
/// picture, and both edges land on a frame together.
#[test]
fn a_linked_pair_stays_on_frames_with_the_switch_on() {
    let mut d = Driver::demo();
    let (_, video, audio) = d.clips();
    d.exec(COMMAND, json!({"on": true}));
    d.frames(2);
    let before = d.span(audio).1;
    d.trim_out(audio, 20.3);
    let (picture, sound) = (d.span(video).1, d.span(audio).1);
    assert!(sound < before, "the drag trimmed the pair: {before:?} → {sound:?}");
    assert_eq!(picture, sound, "the picture and its sound end together");
    assert!(d.on_grids(sound).0, "on a frame: {sound:?}");
}

/// An audio edge left between two frames while the switch was on is still a snap target once it is off. A picture
/// dragged onto it lands on the nearest frame, as it does with the switch on, not on the edge between two frames.
#[test]
fn with_the_switch_off_a_picture_snapped_to_an_audio_edge_between_frames_lands_on_a_frame() {
    let mut d = Driver::demo();
    let (music, ..) = d.clips();
    let (picture, rate, samples) = {
        let seq = d.harness.state().session.active_sequence().expect("sequence");
        (seq.video_tracks[1].items[0].id.0, seq.settings.frame_rate, FrameRate::new(i64::from(seq.settings.sample_rate), 1))
    };
    let (start, _) = d.span(picture);
    let (_, end) = d.span(music);
    // the music ends a few hundred samples after a frame, left of the picture
    let target = rate.snap_nearest(start.mul_ratio(2, 5)) + samples.tick_of(300);
    assert!(target < start && target < end, "premise: the picture can be dragged left onto the music's new end");
    d.exec("timeline.trim", json!({"clip": music, "edge": "out", "mode": "regular", "delta": (target - end).0}));
    assert_eq!(d.on_grids(d.span(music).1), (false, true), "premise: the music ends between two frames");
    d.exec("sequence.snap", json!({"on": true}));
    d.frames(2);
    // `ui.timeline.locate` answers with points 2 px inside the edges, and the centre of a clip without one
    let x = |v: &Value| v["x"].as_f64().expect("x") as f32;
    let from = x(&d.ok("ui.timeline.locate", json!({"clip": picture, "edge": "in"}))) - 2.0;
    let to = x(&d.ok("ui.timeline.locate", json!({"clip": music, "edge": "out"}))) + 2.0;
    let centre = d.ok("ui.timeline.locate", json!({"clip": picture}));
    let (cx, cy) = (x(&centre), centre["y"].as_f64().expect("y") as f32);
    pointer_drag(&mut d, pos2(cx, cy), pos2(cx + to - from, cy), 12);
    d.frames(2);
    let (at, until) = d.span(picture);
    assert!(at < start && (at - target).abs() < rate.frame_duration(), "the picture snapped to the music's end: {at:?}, {target:?}");
    assert!(d.on_grids(at).0 && d.on_grids(until).0, "and it starts and ends on frames: {at:?}..{until:?}");
}

/// A volume key dragged on an audio clip's line lands on a frame while the switch is off and where the pointer leaves
/// it, on an audio sample between two frames, while it is on: keys follow Edit Audio Between Frames as the clip's edges
/// do (the demo runs at 24000/1001 fps).
#[test]
fn a_volume_key_dragged_on_the_timeline_follows_the_switch() {
    let mut d = Driver::demo();
    let music = d.music_with_keys();
    let key = format!("timeline.clip.{music}.volume.kf.0");
    for (switch, by) in [(false, 2.4), (true, 2.4)] {
        d.exec(COMMAND, json!({"on": switch}));
        d.frames(2);
        let before = d.music_keys()[0];
        let from = d.centre_of(&key);
        let to = from + egui::vec2(d.frame_points(by), 0.0);
        pointer_drag(&mut d, from, to, 12);
        d.frames(2);
        let after = d.music_keys()[0];
        let moved = (after - before).seconds() * d.harness.state().session.sequence_rate().as_f64();
        assert!((moved - by).abs() < 0.6, "switch {switch}: the key went where the pointer did, {by} frames: {moved} frames");
        if switch {
            assert_eq!(d.on_grids(after), (false, true), "with the switch on the key is on a sample between two frames: {after:?}");
        } else {
            assert!(d.on_grids(after).0, "with the switch off the key is on a frame: {after:?}");
        }
    }
}

/// The Pen adds a volume key where it clicks the line: on a frame with the switch off, on an audio sample between two
/// frames with it on.
#[test]
fn the_pen_adds_a_volume_key_between_frames_only_while_the_switch_is_on() {
    let mut d = Driver::demo();
    let music = d.music_with_keys();
    d.ok("ui.set", json!({"tool": "Pen"}));
    d.frames(2);
    let line = d.centre_of(&format!("timeline.clip.{music}.volume")).y;
    let key = d.centre_of(&format!("timeline.clip.{music}.volume.kf.0")).x;
    for (switch, frames) in [(false, 3.5), (true, 6.5)] {
        d.exec(COMMAND, json!({"on": switch}));
        d.frames(2);
        let before = d.music_keys();
        let x = key + d.frame_points(frames);
        d.ok("ui.click", json!({"x": x, "y": line}));
        d.frames(3);
        let added: Vec<Tick> = d.music_keys().into_iter().filter(|k| !before.contains(k)).collect();
        assert_eq!(added.len(), 1, "switch {switch}: one click adds one key: {before:?} → {added:?}");
        if switch {
            assert_eq!(d.on_grids(added[0]), (false, true), "with the switch on the Pen's key is between two frames: {added:?}");
        } else {
            assert!(d.on_grids(added[0]).0, "with the switch off the Pen's key is on a frame: {added:?}");
        }
    }
}

/// In Effect Controls a dragged key of an audio clip lands on an audio sample between two frames while the switch is
/// on, and a dragged key of a video clip still lands on a frame: a picture's keys stay on frames.
#[test]
fn effect_controls_drags_audio_keys_between_frames_and_video_keys_on_frames() {
    let mut d = Driver::demo();
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    d.exec(COMMAND, json!({"on": true}));
    let (music, video, _) = d.clips();
    // the music's Volume and the picture's Scale, each with one key 10 frames after the clip's start
    let at = d.music_frame(10);
    d.exec("effects.addKeyframe", json!({"clip": music, "effect": "volume", "param": "level", "time": at.0}));
    let picture = d.item(video).start;
    let rate = d.harness.state().session.sequence_rate();
    let picture_at = rate.tick_of(rate.frame_at(picture) + 10);
    d.exec("effects.addKeyframe", json!({"clip": video, "effect": "motion", "param": "scale", "time": picture_at.0}));
    for (clip, effect, param, audio) in [(music, "volume", "level", true), (video, "motion", "scale", false)] {
        d.exec("timeline.select", json!({"clips": [clip], "linked": false}));
        d.frames(3);
        let lane = format!("effectControls.{effect}.{param}.lane");
        let prefix = format!("effectControls.{effect}.{param}.keyframe.");
        let key =
            d.ok("ui.elements", json!({"prefix": prefix})).as_array().expect("elements").first().expect("the lane's key")["id"].as_str().unwrap().to_owned();
        reveal_in_effect_controls(&mut d, &key, |d, id| d.element_rect(id).unwrap_or_else(|| panic!("no element {id}")));
        // the lane shows the clip's whole length: a hundred frames and two fifths of it, in points
        let width = d.element_rect(&lane).expect("the lane")[2];
        let it = d.item(clip);
        let by = (width * 100.4 / (it.duration.seconds() * rate.as_f64())) as f32;
        let from = d.centre_of(&key);
        let time = |d: &Driver| {
            let it = d.item(clip);
            let k = it.effect(effect).and_then(|e| e.param(param)).expect("the parameter").keyframes[0].time;
            it.start + (k - it.source_in)
        };
        let before = time(&d);
        pointer_drag(&mut d, from, from + egui::vec2(by, 0.0), 12);
        d.frames(3);
        let after = time(&d);
        assert!(after > before, "{effect}: the drag moved the key: {before:?} → {after:?}");
        if audio {
            assert_eq!(d.on_grids(after), (false, true), "the audio key is on a sample between two frames: {after:?}");
        } else {
            assert!(d.on_grids(after).0, "the picture's key is on a frame: {after:?}");
        }
    }
}

/// A volume key dragged in Effect Controls far past either end of a music clip that starts and ends between frames: the
/// drag shows it where the drop leaves it, on the clip's last frame and on its first.
#[test]
fn an_audio_key_dragged_past_a_clip_cut_between_frames_stops_on_its_first_and_last_frames() {
    let mut d = Driver::demo();
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    d.exec(COMMAND, json!({"on": true}));
    let (music, ..) = d.clips();
    let samples = FrameRate::new(i64::from(d.harness.state().session.active_sequence().expect("sequence").settings.sample_rate), 1);
    for (edge, delta) in [("in", samples.tick_of(300)), ("out", -samples.tick_of(700))] {
        d.exec("timeline.trim", json!({"clip": music, "edge": edge, "mode": "regular", "delta": delta.0}));
    }
    let (start, end) = d.span(music);
    assert!(!d.on_grids(start).0 && !d.on_grids(end).0, "premise: the music starts and ends between frames: {start:?}..{end:?}");
    let rate = d.harness.state().session.sequence_rate();
    let frames: Vec<Tick> = (0..).map(|n| rate.tick_of(n)).skip_while(|t| *t < start).take_while(|t| *t < end).collect();
    d.exec("effects.addKeyframe", json!({"clip": music, "effect": "volume", "param": "level", "time": d.music_frame(100).0}));
    d.exec("timeline.select", json!({"clips": [music], "linked": false}));
    d.frames(3);
    let prefix = "effectControls.volume.level.keyframe.";
    for (by, edge) in [(2000.0, frames.last()), (-4000.0, frames.first())] {
        let key = d.ids(prefix).first().expect("the lane's key").clone();
        reveal_in_effect_controls(&mut d, &key, |d, id| d.element_rect(id).unwrap_or_else(|| panic!("no element {id}")));
        let from = d.centre_of(&key);
        let to = from + egui::vec2(by, 0.0);
        let before = d.music_keys()[0];
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        for event in [egui::Event::PointerMoved(from), button(from, true), egui::Event::PointerMoved(from.lerp(to, 0.5)), egui::Event::PointerMoved(to)] {
            d.harness.input_mut().events.push(event);
            d.frames(2);
        }
        // the lane's mark, and the key as the session holds it while the button is down
        let (marked, held) = (before + d.harness.state().ui.key_drag, d.music_keys());
        d.harness.input_mut().events.push(button(to, false));
        d.frames(3);
        let dropped = d.music_keys();
        assert_eq!((&held, marked), (&dropped, dropped[0]), "the drop leaves what the drag showed");
        assert_eq!(dropped.first(), edge, "a drag by {by} points");
    }
    // a key between frames, inside the last step: Shift with an arrow takes it the rest of the way
    let last = *frames.last().expect("frames");
    d.exec("effects.addKeyframe", json!({"clip": music, "effect": "volume", "param": "level", "time": (last - samples.tick_of(300)).0}));
    d.frames(3);
    assert_eq!(d.music_keys().last(), Some(&(last - samples.tick_of(300))), "premise: the key stands between frames");
    let keys = d.ids(prefix);
    let mark = keys.iter().map(|id| d.centre_of(id)).max_by(|a, b| a.x.total_cmp(&b.x)).expect("the lane's keys");
    d.ok("ui.click", json!({"x": mark.x, "y": mark.y}));
    d.frames(3);
    d.ok("ui.key", json!({"key": "ArrowRight", "shift": true}));
    d.frames(3);
    assert_eq!(d.music_keys().last(), Some(&last), "the nudge");
}

/// A double-click on the empty value graph of an audio clip adds a key on an audio sample between two frames while the
/// switch is on, and on a frame while it is off.
#[test]
fn a_double_click_on_the_value_graph_adds_a_key_that_follows_the_switch() {
    let mut d = Driver::demo();
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    let (music, _, _) = d.clips();
    let at = d.music_frame(10);
    d.exec("effects.addKeyframe", json!({"clip": music, "effect": "volume", "param": "level", "time": at.0}));
    d.exec("timeline.select", json!({"clips": [music], "linked": false}));
    d.frames(3);
    let graphs = "effectControls.volume.level.graphs";
    reveal_in_effect_controls(&mut d, graphs, |d, id| d.element_rect(id).unwrap_or_else(|| panic!("no element {id}")));
    d.ok("ui.click", json!({"id": graphs}));
    d.frames(3);
    let elements = d.ok("ui.elements", json!({"prefix": "effectControls.level.graph"}));
    let plot = elements
        .as_array()
        .expect("elements")
        .iter()
        .find(|e| e["id"] == "effectControls.level.graph")
        .unwrap_or_else(|| panic!("no graph: {elements}"))["rect"]
        .clone();
    let [x, y, w, h] = [0, 1, 2, 3].map(|i| plot[i].as_f64().expect("rect"));
    for (switch, across) in [(false, 0.3), (true, 0.6)] {
        d.exec(COMMAND, json!({"on": switch}));
        // long enough that the last double-click is over: its second click is not a third one
        d.frames(60);
        let before = d.music_keys();
        d.ok("ui.click", json!({"x": x + w * across, "y": y + h * 0.3, "count": 2}));
        d.frames(3);
        let added: Vec<Tick> = d.music_keys().into_iter().filter(|k| !before.contains(k)).collect();
        assert_eq!(added.len(), 1, "switch {switch}: a double-click adds one key: {before:?} → {added:?}");
        if switch {
            assert_eq!(d.on_grids(added[0]), (false, true), "with the switch on the key is between two frames: {added:?}");
        } else {
            assert!(d.on_grids(added[0]).0, "with the switch off the key is on a frame: {added:?}");
        }
    }
}

/// With the switch on, linked sound still trims by whole frames: a pull that ends between two frames shows the frame the
/// release puts the edges on.
#[test]
fn a_linked_trim_previews_the_frame_it_lands_on() {
    let mut d = Driver::demo();
    let (_, video, audio) = d.clips();
    d.exec(COMMAND, json!({"on": true}));
    d.ok("ui.set", json!({"timeline": {"pps": PPS, "scroll": (d.span(audio).1.seconds() - 1.0).max(0.0)}}));
    d.frames(3);
    let before = [d.span(video).1, d.span(audio).1];
    let (x, y) = d.out_edge(audio);
    let from = pos2(x - 3.0, y);
    let to = pos2(from.x - d.frame_points(2.7), y);
    let push = |d: &mut Driver, event: egui::Event| {
        d.harness.input_mut().events.push(event);
        d.frames(1);
    };
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    push(&mut d, egui::Event::PointerMoved(from));
    push(&mut d, button(from, true));
    for step in 1..=12 {
        push(&mut d, egui::Event::PointerMoved(from + (to - from) * (step as f32 / 12.0)));
    }
    // the preview names the grabbed clip's delta
    let shown = d.harness.state().tl.preview.delta(ClipId(audio));
    push(&mut d, button(to, false));
    d.frames(3);
    let after = [d.span(video).1, d.span(audio).1];
    assert!(after[1] < before[1], "premise: the drag trimmed the pair");
    assert_eq!(after[0], after[1], "the picture and its sound end together");
    assert_eq!(shown, Some(after[1] - before[1]), "what was shown is what the release did");
}

/// An audio transition follows the switch as the clips do: made, dragged and stepped on the audio samples, and its
/// duration shown in them.
#[test]
fn an_audio_transition_is_made_dragged_and_stepped_in_samples_while_the_switch_is_on() {
    let mut d = Driver::demo();
    let (music, ..) = d.clips();
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    d.exec(COMMAND, json!({"on": true}));
    d.frames(2);
    let applied = d.exec("sequence.applyAudioTransition", json!({"clip": music, "edge": "out"}));
    let id = applied["transition"].as_u64().expect("transition");
    let span = |d: &Driver| {
        let seq = d.harness.state().session.active_sequence().expect("sequence");
        let x = seq.audio_tracks.iter().flat_map(|t| &t.transitions).find(|x| x.id.0 == id).expect("the fade");
        (x.start, x.duration)
    };
    assert!(!d.on_grids(span(&d).1).0, "a second of sound, not whole frames: {:?}", span(&d));

    let (_, end) = d.span(music);
    d.ok("ui.set", json!({"timeline": {"pps": PPS, "scroll": (end - Tick::from_seconds_f64(2.0)).seconds()}}));
    d.frames(3);
    let r = d.element_rect(&format!("timeline.transition.{id}")).expect("the fade on the Timeline");
    let from = pos2(r[0] as f32 + 2.0, (r[1] + r[3] * 0.5) as f32);
    let to = from + egui::vec2(d.frame_points(2.4), 0.0);
    let before = span(&d);
    pointer_drag(&mut d, from, to, 12);
    d.frames(2);
    let after = span(&d);
    assert!(after.0 > before.0, "the drag shortened the fade: {before:?} → {after:?}");
    assert_eq!(after.0 + after.1, end, "its clip-edge end stayed");
    assert!(!d.on_grids(after.0 - before.0).0, "the drag went where the pointer did, not by whole frames: {before:?} → {after:?}");
    assert!(!d.on_grids(after.1).0 && d.on_grids(after.1).1, "by samples: {after:?}");

    d.exec("timeline.select", json!({"transitions": [id]}));
    d.frames(3);
    let shown = |d: &mut Driver| d.find_element("effectControls.transition.duration").expect("the Duration field")["value"].as_str().unwrap_or("").to_owned();
    let text = shown(&mut d);
    assert_eq!(text.rsplit(':').next().map(str::len), Some(5), "shown in audio samples: {text}");
    let sample = FrameRate::new(48_000, 1).tick_of(1);
    d.click("effectControls.transition.duration");
    d.ok("ui.key", json!({"key": "ArrowUp"}));
    d.frames(3);
    assert_eq!(span(&d).1, after.1 + sample, "an arrow key steps one sample");
    d.ok("ui.key", json!({"key": "Escape"}));
    d.frames(2);
    // a drag on the number goes faster than a sample a point, or it could not be used
    let held = span(&d).1;
    let field = d.centre_of("effectControls.transition.duration");
    pointer_drag(&mut d, field, field + egui::vec2(40.0, 0.0), 12);
    d.frames(3);
    assert!(span(&d).1 - held > FrameRate::new(48_000, 1).tick_of(100), "a drag of 40 points: {held:?} → {:?}", span(&d).1);
}

/// A length is typed in samples as it is typed in frames elsewhere: in full, short from the right, or as a change by
/// `+` or `-`. The Duration field of Effect Controls, of the right-click popup and of Set Transition Duration take it.
#[test]
fn a_short_typed_duration_is_read_in_samples() {
    let mut d = Driver::demo();
    let (music, ..) = d.clips();
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    d.exec(COMMAND, json!({"on": true}));
    d.frames(2);
    let applied = d.exec("sequence.applyAudioTransition", json!({"clip": music, "edge": "out"}));
    let id = applied["transition"].as_u64().expect("transition");
    let length = |d: &Driver| {
        let seq = d.harness.state().session.active_sequence().expect("sequence");
        seq.audio_tracks.iter().flat_map(|t| &t.transitions).find(|x| x.id.0 == id).expect("the fade").duration
    };
    let sample = |n: i64| FrameRate::new(48_000, 1).tick_of(n);
    let type_in = |d: &mut Driver, field: &str, text: &str| {
        d.click(field);
        d.ok("ui.type", json!({"text": text}));
        d.ok("ui.key", json!({"key": "Enter"}));
        d.frames(3);
    };
    d.exec("timeline.select", json!({"transitions": [id]}));
    d.frames(3);
    let field = "effectControls.transition.duration";
    for (text, samples) in [("12345", 12_345), ("+480", 12_825), ("-25", 12_800), ("1:00", 48_000), ("0.5", 5), ("0:1:00", 48_000), ("12", 12)] {
        type_in(&mut d, field, text);
        assert_eq!(length(&d), sample(samples), "typed {text}");
    }
    type_in(&mut d, field, "1:00");

    let (_, end) = d.span(music);
    d.ok("ui.set", json!({"timeline": {"pps": PPS, "scroll": (end - Tick::from_seconds_f64(2.0)).seconds()}}));
    d.frames(3);
    let r = d.element_rect(&format!("timeline.transition.{id}")).expect("the fade on the Timeline");
    let at = json!({"x": r[0] + r[2] * 0.5, "y": r[1] + r[3] * 0.5});

    d.ok("ui.click", json!({"x": at["x"], "y": at["y"], "button": "secondary"}));
    d.frames(3);
    type_in(&mut d, "timeline.transitionSettings.duration", "+100");
    assert_eq!(length(&d), sample(48_100), "typed in the popup");
    d.ok("ui.key", json!({"key": "Escape"}));
    d.frames(3);

    let r = d.element_rect(&format!("timeline.transition.{id}")).expect("the fade on the Timeline");
    d.ok("ui.click", json!({"x": r[0] + r[2] * 0.5, "y": r[1] + r[3] * 0.5, "count": 2}));
    d.frames(3);
    type_in(&mut d, "transitionDuration.value", "700");
    if d.find_element("transitionDuration.ok").is_some() {
        d.click("transitionDuration.ok");
        d.frames(3);
    }
    assert_eq!(length(&d), sample(700), "typed in Set Transition Duration");
}

/// Points on the timeline that a drag stops short of the time it should snap to: 240 samples at 48 kHz.
const SHORT: f64 = 3.0;

impl Driver {
    /// The demo with snapping on, at `fps` and `sample_rate`, Effect Controls open and the switch as given.
    fn snapping(fps: f64, sample_rate: u32, between: bool) -> Self {
        let mut d = Self::demo();
        d.exec("sequence.settings", json!({"fps": fps, "sampleRate": sample_rate}));
        d.exec("sequence.snap", json!({"on": true}));
        d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
        d.exec(COMMAND, json!({"on": between}));
        d
    }

    fn transition(&self, id: u64) -> filmcraft_project::Transition {
        let seq = self.harness.state().session.active_sequence().expect("sequence");
        seq.audio_tracks.iter().flat_map(|t| &t.transitions).find(|x| x.id.0 == id).expect("the audio transition").clone()
    }

    /// The first frame from `t` on that is not on an audio sample, when the rates have one (and `t`'s frame otherwise).
    fn frame_off_the_samples(&self, t: Tick) -> Tick {
        let rate = self.harness.state().session.sequence_rate();
        let first = rate.frame_at(t);
        let found = (first..first + 8).map(|n| rate.tick_of(n)).find(|t| !self.on_grids(*t).1);
        found.expect("a frame between two samples")
    }

    /// Drags the start (or the end) of the transition `id` so the pointer stops `SHORT` points away from `target`, on
    /// the side given by `short`: -1.0 before it, 1.0 after it.
    fn drag_edge(&mut self, id: u64, end: bool, target: Tick, short: f64) {
        let x = self.transition(id);
        let edge = if end { x.end() } else { x.start };
        // zoomed in, with the dragged edge and its target in view
        let scroll = (edge.min(target) - Tick::from_seconds_f64(0.5)).max(Tick::ZERO);
        self.ok("ui.set", json!({"timeline": {"pps": PPS, "scroll": scroll.seconds()}}));
        self.frames(3);
        let r = self.element_rect(&format!("timeline.transition.{id}")).expect("the transition on the Timeline");
        let grab = if end { r[0] + r[2] - 2.0 } else { r[0] + 2.0 };
        let from = pos2(grab as f32, (r[1] + r[3] * 0.5) as f32);
        let by = (target - edge).seconds() * PPS + short * SHORT;
        pointer_drag(self, from, from + egui::vec2(by as f32, 0.0), 12);
        self.frames(2);
    }
}

/// A dragged audio transition snaps to the playhead, a picture cut and a marker with Edit Audio Between Frames on as it
/// does with it off, also where a frame is not a whole number of samples (29.97 and 59.94 fps, 44.1 kHz).
#[test]
fn a_dragged_audio_transition_snaps_to_frame_times_between_two_samples() {
    let mut missed = Vec::new();
    for (fps, sample_rate) in [(30000.0 / 1001.0, 48_000), (60000.0 / 1001.0, 48_000), (30000.0 / 1001.0, 44_100)] {
        for between in [true, false] {
            let mut d = Driver::snapping(fps, sample_rate, false);
            let (music, ..) = d.clips();
            let rate = d.harness.state().session.sequence_rate();
            // as in a sequence cut at this rate from the start: the music ends on a frame, and the fade is made in frames
            let end = rate.tick_of(rate.frame_at(d.span(music).1));
            d.exec("timeline.trim", json!({"clip": music, "edge": "out", "mode": "regular", "delta": (end - d.span(music).1).0}));
            assert_eq!(d.span(music).1, end, "premise: the music ends on a frame");
            let before = |seconds: f64| end - Tick::from_seconds_f64(seconds);
            let cut = d.frame_off_the_samples(before(0.5));
            let marker = d.frame_off_the_samples(before(0.25));
            d.exec("timeline.razor", json!({"time": cut.0, "track": "V1"}));
            d.exec("markers.add", json!({"time": marker.0}));
            let id = d.exec("sequence.applyAudioTransition", json!({"clip": music, "edge": "out"}))["transition"].as_u64().expect("transition");
            d.exec(COMMAND, json!({"on": between}));
            let first = rate.frame_at(before(0.85));
            let playhead = (first..first + 5).map(|n| ("playhead", rate.tick_of(n)));
            for (what, target) in playhead.chain([("picture cut", cut), ("marker", marker)]) {
                if what == "playhead" {
                    d.harness.state_mut().session.set_playhead(target);
                }
                d.drag_edge(id, false, target, 1.0);
                let start = d.transition(id).start;
                if start != target {
                    let off = (start - target).seconds() * f64::from(sample_rate);
                    missed.push(format!("{fps:.2} fps, {sample_rate} Hz, switch {between}: {what} {target:?}, {off:.0} samples off"));
                }
            }
        }
    }
    assert!(missed.is_empty(), "{} drags did not snap:\n{}", missed.len(), missed.join("\n"));
}

/// An audio transition edge snapped onto a cut between two samples stays there: it reads Start at Cut or End at Cut,
/// Duration shows it and takes it, and a new duration leaves that edge on the cut.
#[test]
fn a_transition_edge_snapped_between_two_samples_stays_through_duration_changes() {
    use filmcraft_project::TransitionAlign;
    for (end_edge, short, align) in [(false, -1.0, TransitionAlign::StartAtCut), (true, 1.0, TransitionAlign::EndAtCut)] {
        let mut d = Driver::snapping(30000.0 / 1001.0, 48_000, true);
        let (music, ..) = d.clips();
        let cut = d.frame_off_the_samples(d.span(music).1 - Tick::from_seconds_f64(0.8));
        d.exec("timeline.razor", json!({"time": cut.0, "clip": music}));
        assert_eq!(d.span(music).1, cut, "premise: the music is cut between two samples");
        d.harness.state_mut().session.set_playhead(Tick::ZERO);
        let id = d.exec("sequence.applyAudioTransition", json!({"clip": music, "edge": "out"}))["transition"].as_u64().expect("transition");
        let edge = |d: &Driver| {
            let x = d.transition(id);
            if end_edge { x.end() } else { x.start }
        };
        d.drag_edge(id, end_edge, cut, short);
        assert_eq!(edge(&d), cut, "the engine keeps the snapped time");
        assert_eq!(d.transition(id).align, align);
        d.exec("timeline.select", json!({"transitions": [id]}));
        d.frames(3);
        let field = "effectControls.transition.duration";
        let held = d.transition(id);
        let text = d.find_element(field).expect("the Duration field")["value"].as_str().unwrap_or("").to_owned();
        let shown: i64 = text.split(':').next_back().and_then(|s| s.parse().ok()).expect("samples");
        let samples = held.duration.seconds() * 48_000.0;
        assert!(samples < 48_000.0 && (shown as f64 - samples).abs() < 1.0, "Duration shows the length: {text}, {samples} samples");
        d.click(field);
        d.ok("ui.key", json!({"key": "Enter"}));
        d.frames(3);
        assert_eq!((d.transition(id).start, d.transition(id).duration), (held.start, held.duration), "taking the shown number changes nothing");
        d.click(field);
        d.ok("ui.type", json!({"text": "+480"}));
        d.ok("ui.key", json!({"key": "Enter"}));
        d.frames(3);
        let more = d.transition(id).duration;
        assert!(((more - held.duration).seconds() * 48_000.0 - 480.0).abs() < 1.0, "480 samples longer: {held:?} → {more:?}");
        assert_eq!((edge(&d), d.transition(id).align), (cut, align), "the edge stays on the cut");
    }
}

/// The cut under the sound of a picture rolls the picture along, so it goes to the frame nearest the pointer, switch on
/// as off, on the Timeline and in Effect Controls.
#[test]
fn a_cut_under_an_audio_transition_with_a_linked_picture_rolls_to_the_nearest_frame() {
    let mut wrong = Vec::new();
    for between in [true, false] {
        let mut d = Driver::demo();
        let (_, video, audio) = d.clips();
        d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
        d.exec(COMMAND, json!({"on": between}));
        d.frames(2);
        let id = d.exec("sequence.applyAudioTransition", json!({"clip": audio, "edge": "out"}))["transition"].as_u64().expect("transition");
        d.exec("timeline.select", json!({"transitions": [id]}));
        let rate = d.harness.state().session.sequence_rate();
        let x = d.transition(id);
        assert_eq!(x.from.map(|c| c.0), Some(audio), "premise: a crossfade out of the sound");
        let next = x.to.expect("premise: a crossfade").0;
        let cut = d.span(audio).1;
        assert_eq!(d.span(video).1, cut, "premise: the picture is cut with its sound");
        d.ok("ui.set", json!({"timeline": {"pps": PPS, "scroll": (cut - Tick::from_seconds_f64(1.0)).max(Tick::ZERO).seconds()}}));
        d.frames(3);
        for surface in ["timeline", "effectControls"] {
            for (frames, lands) in [(1.8, 2), (2.8, 3), (-1.8, -2), (-2.8, -3)] {
                let (element, pps) = if surface == "timeline" {
                    (format!("timeline.transition.{id}.cut"), PPS)
                } else {
                    // the lane's view is three lengths of the transition wide
                    let width = d.element_rect("effectControls.transition.timeline.ruler").expect("the ruler")[2];
                    ("effectControls.transition.timeline.cut".to_owned(), width / (3.0 * d.transition(id).duration.seconds()))
                };
                let at = d.centre_of(&element);
                let by = (frames * rate.tick_of(1).seconds() * pps) as f32;
                pointer_drag(&mut d, at, at + egui::vec2(by, 0.0), 12);
                d.frames(3);
                assert_eq!(d.span(next).0, d.span(audio).1, "premise: the sound still meets at the cut");
                let moved = d.span(audio).1 - cut;
                assert_eq!(d.span(video).1 - cut, moved, "the picture rolled with its sound");
                if moved != rate.tick_of(lands) {
                    wrong.push(format!(
                        "switch {between}, {surface}: pointer {frames} frames, cut moved {:?} of {lands} frames",
                        moved.0 as f64 / rate.tick_of(1).0 as f64
                    ));
                }
                if moved != Tick::ZERO {
                    d.exec("edit.undo", json!({}));
                    d.frames(3);
                    assert_eq!(d.span(audio).1, cut, "premise: undone");
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} drags rolled to another frame:\n{}", wrong.len(), wrong.join("\n"));
}
