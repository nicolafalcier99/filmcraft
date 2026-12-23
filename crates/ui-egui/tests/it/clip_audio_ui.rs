//! Audio of video clips (#223): a selected video clip shows the Volume, Channel Volume and Panner
//! of the audio linked to it as well, as in Premiere, and the Volume line on audio clips in the
//! timeline can be dragged and keyframed.
//!
//! With `FILMCRAFT_UI_SHOTS=<dir>` the tests also render the UI with wgpu and write PNGs there.

use crate::support::{Drive, Launch, builder, demo_session, driver, reveal_in_effect_controls, reveal_in_panel, save_shot, with_shots};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use filmcraft_project::{ClipId, TrackItem, TrackKind};
use filmcraft_ui_egui::i18n;
use serde_json::json;

driver!(Driver);

/// The demo's first clip: its video on V1 and the audio linked to it on A1.
struct Pair {
    video: u64,
    audio: u64,
}

impl Driver {
    fn demo(panels: &[&str]) -> (Self, Pair) {
        let mut d = Driver::open(demo_session(), with_shots(builder().with_size(egui::vec2(1600.0, 1100.0))));
        let seq = d.exec("sequence.inspect", json!({}));
        let v = &seq["video"][0]["items"][0];
        let a = seq["audio"][0]["items"].as_array().unwrap().iter().find(|a| a["link"] == v["link"]).expect("linked audio").clone();
        let pair = Pair { video: v["clip"].as_u64().unwrap(), audio: a["clip"].as_u64().unwrap() };
        for panel in panels {
            d.ok("ui.panel.show", json!({"panel": panel}));
        }
        d.frames(3);
        (d, pair)
    }
    fn find(&mut self, id: &str) -> Option<[f64; 4]> {
        self.frames(2);
        self.element_rect(id)
    }
    fn rect(&mut self, id: &str) -> [f64; 4] {
        self.find(id).unwrap_or_else(|| panic!("no element {id}"))
    }
    fn click(&mut self, id: &str) {
        self.rect(id);
        self.ok("ui.click", json!({"id": id}));
        self.frames(3);
    }
    fn item(&self, clip: u64) -> TrackItem {
        self.harness.state().session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.clone()
    }
    /// The clip's Volume level: its value and its keyframes (media time, dB).
    fn level(&self, clip: u64) -> (f64, Vec<(i64, f64)>) {
        let it = self.item(clip);
        let p = it.effect("volume").unwrap().param("level").unwrap().clone();
        (p.value.as_f64().unwrap(), p.keyframes.iter().map(|k| (k.time.0, k.value.as_f64().unwrap())).collect())
    }
    fn drag(&mut self, from: (f64, f64), by: (f64, f64)) {
        self.ok("ui.drag", json!({"from": {"x": from.0, "y": from.1}, "to": {"x": from.0 + by.0, "y": from.1 + by.1}, "steps": 6}));
        self.frames(3);
    }
    fn shot(&mut self, name: &str) {
        save_shot(self, 10, &format!("{name}.png"));
    }
}

fn centre(r: [f64; 4]) -> (f64, f64) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

#[test]
fn effect_controls_show_the_audio_of_a_video_clip() {
    let (mut d, pair) = Driver::demo(&["EffectControls"]);
    d.exec("timeline.select", json!({"clips": [pair.video]}));
    // folded, so that both headers are in view
    d.click("effectControls.effect.motion.twirl");
    let motion = d.rect("effectControls.effect.motion");
    let volume = d.rect("effectControls.effect.volume");
    assert!(volume[1] > motion[1], "Audio comes after Video: {volume:?} {motion:?}");
    // The port lays out only the rows in view (production registered every row): scroll to them.
    for fx in ["channel_volume", "panner"] {
        let id = format!("effectControls.effect.{fx}");
        reveal_in_effect_controls(&mut d, &id, Driver::rect);
        d.rect(&id);
    }

    // the audio rows edit the audio clip
    for fx in ["opacity", "time_remap"] {
        let id = format!("effectControls.effect.{fx}.twirl");
        reveal_in_effect_controls(&mut d, &id, Driver::rect);
        d.click(&id);
    }
    reveal_in_effect_controls(&mut d, "effectControls.volume.level.stopwatch", Driver::rect);
    d.click("effectControls.volume.level.stopwatch");
    assert!(d.item(pair.audio).effect("volume").unwrap().param("level").unwrap().is_animated());
    assert!(d.item(pair.video).effect("volume").is_none());

    // only the video selected: no audio
    d.exec("sequence.linkedSelection", json!({"on": false}));
    d.exec("timeline.select", json!({"clips": [pair.video]}));
    assert!(d.find("effectControls.effect.volume").is_none());
    d.rect("effectControls.effect.motion");
}

/// #696: Parametric EQ on a linked A/V pair shows in Effect Controls (and Custom Setup) while the
/// video clip is selected — Effect Controls used to keep only the picture clip.
#[test]
fn effect_controls_show_audio_fx_on_a_linked_pair() {
    let (mut d, pair) = Driver::demo(&["EffectControls"]);
    d.exec("timeline.select", json!({"clips": [pair.video]}));
    d.exec("effects.apply", json!({"clips": [pair.video], "effect": "parametric_eq"}));
    assert_eq!(d.item(pair.audio).effects.last().map(|e| e.effect.as_str()), Some("parametric_eq"));
    // The port lays out only the rows in view (production registered every row): scroll to each.
    for fx in ["motion", "opacity", "time_remap", "volume", "channel_volume", "panner"] {
        let id = format!("effectControls.effect.{fx}");
        reveal_in_effect_controls(&mut d, &id, Driver::rect);
        d.click(&id);
    }
    reveal_in_effect_controls(&mut d, "effectControls.effect.parametric_eq.edit", Driver::rect);
    d.rect("effectControls.effect.parametric_eq");
    d.rect("effectControls.effect.parametric_eq.edit");
}

#[test]
fn properties_show_the_audio_of_a_video_clip() {
    let (mut d, pair) = Driver::demo(&["Properties"]);
    d.exec("timeline.select", json!({"clips": [pair.video]}));
    let scale = d.rect("properties.motion.scale.addKeyframe");
    let level = d.rect("properties.volume.level.addKeyframe");
    assert!(level[1] > scale[1]);
    d.click("properties.volume.level.addKeyframe");
    assert_eq!(d.item(pair.audio).effect("volume").unwrap().param("level").unwrap().keyframes.len(), 1);

    d.exec("sequence.linkedSelection", json!({"on": false}));
    d.exec("timeline.select", json!({"clips": [pair.audio]}));
    d.rect("properties.volume.level.addKeyframe");
    assert!(d.find("properties.motion.scale.addKeyframe").is_none());
}

/// The Properties panel gives the audio Volume number field its contextual name.
#[test]
fn properties_volume_accessible_name_uses_the_audio_context() {
    let (mut d, pair) = Driver::demo(&["Properties"]);
    d.exec("timeline.select", json!({"clips": [pair.audio]}));

    let ctx = d.harness.ctx.clone();
    // AccessKit exposes the label even on headless runners without Chinese fonts.
    ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    let previous = i18n::lang();
    d.harness.state_mut().ui.language = "zh-tw".to_owned();
    i18n::set_lang(&ctx, i18n::code_lang("zh-tw").expect("Traditional Chinese is offered"));
    d.frames(3);

    let volume = d.harness.query_by_role_and_label(Role::SpinButton, "音量").is_some();
    i18n::set_lang(&ctx, previous);
    assert!(volume, "the Volume number field has the contextual name");
}

#[test]
fn dragging_the_volume_line_changes_the_level() {
    let (mut d, pair) = Driver::demo(&[]);
    let start = d.item(pair.audio).start;
    let (before, _) = d.level(pair.audio);
    d.shot("volume-line");
    let line = d.rect(&format!("timeline.clip.{}.volume", pair.audio));
    d.drag(centre(line), (0.0, -12.0));
    let (after, keys) = d.level(pair.audio);
    assert!(after > before + 1.0, "{before} dB → {after} dB");
    assert!(keys.is_empty());
    assert_eq!(d.item(pair.audio).start, start, "the clip did not move");
    let moved = d.rect(&format!("timeline.clip.{}.volume", pair.audio));
    assert!(moved[1] < line[1] - 8.0, "the line went up with the pointer: {line:?} → {moved:?}");
    d.shot("volume-line-dragged");
    d.exec("edit.undo", json!({}));
    assert_eq!(d.level(pair.audio).0, before, "the drag was one undo step");
}

/// `ui.timeline.hit` on an audio clip's volume line answers the clip with the `volume` kind, as a press there edits the
/// level; off the line, on the clip's body, it answers the clip with no kind.
#[test]
fn the_timeline_probe_names_the_volume_line() {
    let (mut d, pair) = Driver::demo(&[]);
    let (x, y) = centre(d.rect(&format!("timeline.clip.{}.volume", pair.audio)));
    let hit = d.ok("ui.timeline.hit", json!({"x": x, "y": y}));
    assert_eq!((hit["hit"].as_str(), hit["clip"].as_u64(), hit["kind"].as_str()), (Some("clip"), Some(pair.audio), Some("volume")), "{hit}");
    let clip = d.rect(&format!("timeline.clip.{}", pair.audio));
    // The edge of the clip farther from the line, a few points inside it.
    let (top, bottom) = (clip[1] + 3.0, clip[1] + clip[3] - 3.0);
    let away = if y - top > bottom - y { top } else { bottom };
    let off = d.ok("ui.timeline.hit", json!({"x": x, "y": away}));
    assert_eq!(off["hit"], "clip", "{off}");
    assert_eq!(off["clip"].as_u64(), Some(pair.audio), "the same clip: {off}");
    assert!(off["edge"].is_null() && off["kind"].is_null(), "off the line the clip's body, not an edge or the line: {off}");
}

#[test]
fn volume_keyframes_on_the_timeline() {
    let (mut d, pair) = Driver::demo(&[]);
    let id = format!("timeline.clip.{}.volume", pair.audio);
    let clip = d.rect(&format!("timeline.clip.{}", pair.audio));
    let (_, y) = centre(d.rect(&id));
    // the Pen tool adds keyframes on the line
    d.ok("ui.set", json!({"tool": "Pen"}));
    for f in [0.3, 0.7] {
        d.ok("ui.click", json!({"x": clip[0] + clip[2] * f, "y": y}));
        d.frames(3);
    }
    let (_, keys) = d.level(pair.audio);
    assert_eq!(keys.len(), 2, "{keys:?}");
    d.ok("ui.set", json!({"tool": "Selection"}));

    // the line between them takes both down
    d.drag((clip[0] + clip[2] * 0.5, y), (0.0, 10.0));
    let (_, low) = d.level(pair.audio);
    assert_eq!(low.iter().map(|k| k.0).collect::<Vec<_>>(), keys.iter().map(|k| k.0).collect::<Vec<_>>());
    assert!(low[0].1 < keys[0].1 - 1.0 && (low[0].1 - low[1].1).abs() < 1e-9, "{keys:?} → {low:?}");
    d.exec("edit.undo", json!({}));
    assert_eq!(d.level(pair.audio).1, keys);

    // a keyframe moves in time and level
    let k = d.rect(&format!("{id}.kf.1"));
    d.drag(centre(k), (40.0, -10.0));
    let (_, moved) = d.level(pair.audio);
    assert_eq!(moved[0], keys[0]);
    assert!(moved[1].0 > keys[1].0 && moved[1].1 > keys[1].1, "{keys:?} → {moved:?}");
    d.shot("volume-keyframes");
    d.exec("edit.undo", json!({}));
    assert_eq!(d.level(pair.audio).1, keys, "the keyframe drag was one undo step");

    // right-click ▸ Delete
    d.ok("ui.click", json!({"id": format!("{id}.kf.0"), "button": "right"}));
    d.frames(3);
    d.click(&format!("{id}.kf.0.delete"));
    assert_eq!(d.level(pair.audio).1, keys[1..]);
}

/// Seconds as the engine's ticks.
fn ticks(seconds: f64) -> i64 {
    filmcraft_time::Tick::from_seconds_f64(seconds).0
}

impl Driver {
    /// Three audio clips of 4 s, all selected: one on A1 and one on A2 from the sequence's start, the last on A1 from
    /// 10 s on, with the playhead at 2 s. The view shows them all.
    fn three_clips() -> (Self, [u64; 3]) {
        let mut d = Driver::open(demo_session(), with_shots(builder().with_size(egui::vec2(1600.0, 1100.0))));
        let seq = d.exec("sequence.inspect", json!({}));
        let item = seq["audio"][0]["items"][0]["item"].clone();
        d.exec("edit.selectAll", json!({}));
        d.exec("edit.clear", json!({}));
        for (track, at) in [("A1", 0.0), ("A2", 0.0), ("A1", 10.0)] {
            d.exec("timeline.place", json!({"item": item, "track": track, "time": ticks(at), "sourceIn": 0, "duration": ticks(4.0), "video": false}));
        }
        let seq = d.exec("sequence.inspect", json!({}));
        let clip = |track: usize, n: usize| seq["audio"][track]["items"][n]["clip"].as_u64().unwrap();
        let clips = [clip(0, 0), clip(1, 0), clip(0, 1)];
        d.exec("timeline.select", json!({"clips": clips}));
        d.exec("playhead.set", json!({"seconds": 2.0}));
        d.ok("ui.set", json!({"tool": "Selection", "timeline": {"pps": 60.0, "scroll": 0.0}}));
        d.frames(3);
        (d, clips)
    }
    /// Gives `clip` volume keyframes at these seconds of its media, each at its level (dB).
    fn keys(&mut self, clip: u64, keys: &[(f64, f64)]) {
        let start = self.item(clip).start.0;
        for (at, level) in keys {
            self.exec("effects.addKeyframe", json!({"clip": clip, "effect": "volume", "param": "level", "time": start + ticks(*at), "value": level}));
        }
        self.frames(2);
    }
    /// Drags the volume line of `clip` `up` points with Shift held, at `share` of its width.
    fn shift_drag(&mut self, clip: u64, share: f64, up: f64) {
        let (body, line) = (self.rect(&format!("timeline.clip.{clip}")), self.rect(&format!("timeline.clip.{clip}.volume")));
        let (x, y) = (body[0] + body[2] * share, centre(line).1);
        self.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x, "y": y - up}, "steps": 6, "modifiers": {"shift": true}}));
        self.frames(3);
    }
    fn selected(&self) -> Vec<u64> {
        let mut clips: Vec<u64> = self.harness.state().session.state.selection.iter().map(|c| c.0).collect();
        clips.sort_unstable();
        clips
    }
}

/// A Shift drag of one selected clip's volume line moves the volume of every selected audio clip by the same decibels,
/// as one undo step, and leaves the selection as it was. Without Shift only the dragged clip moves.
#[test]
fn a_shift_drag_moves_the_volume_of_every_selected_clip() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("effects.setParam", json!({"clip": clips[1], "effect": "volume", "param": "level", "value": -9.0}));
    let levels = |d: &Driver| clips.map(|c| d.level(c).0);
    let before = levels(&d);
    d.shift_drag(clips[0], 0.75, -10.0);
    let after = levels(&d);
    let by = after[0] - before[0];
    assert!(by < -1.0, "{before:?} to {after:?}");
    for (a, b) in after.iter().zip(before) {
        assert!((a - b - by).abs() < 1e-6, "all by the same: {before:?} to {after:?}");
    }
    let mut all = clips.to_vec();
    all.sort_unstable();
    assert_eq!(d.selected(), all);
    d.exec("edit.undo", json!({}));
    assert_eq!(levels(&d), before, "one undo step");

    // a drag as short as a click keeps the selection too
    d.shift_drag(clips[0], 0.75, -3.0);
    assert!(levels(&d)[1] < before[1]);
    assert_eq!(d.selected(), all);
    d.exec("edit.undo", json!({}));

    let line = d.rect(&format!("timeline.clip.{}.volume", clips[0]));
    d.drag((line[0] + line[2] * 0.75, centre(line).1), (0.0, 10.0));
    let alone = levels(&d);
    assert!(alone[0] < before[0] - 1.0 && alone[1..] == before[1..], "{before:?} to {alone:?}");
}

/// Shift pressed in the middle of a drag of one selected clip's volume line: the other selected clips follow at once, by
/// the decibels the dragged one has moved, though the pointer stands still; let go again, they go back to the levels they
/// had and the dragged clip goes on alone. The whole drag is one undo step.
#[test]
fn shift_pressed_in_the_middle_of_a_volume_drag_moves_the_other_clips_live() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("effects.setParam", json!({"clip": clips[1], "effect": "volume", "param": "level", "value": -9.0}));
    let levels = |d: &Driver| clips.map(|c| d.level(c).0);
    let before = levels(&d);
    let undo = d.harness.state().session.history.undo.len();
    let (body, line) = (d.rect(&format!("timeline.clip.{}", clips[0])), d.rect(&format!("timeline.clip.{}.volume", clips[0])));
    let (x, y) = (body[0] + body[2] * 0.75, centre(line).1);
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x, "y": y + 10.0}, "steps": 6, "hold": true}));
    d.frames(3);
    let alone = levels(&d);
    assert!(alone[0] < before[0] - 1.0, "the dragged clip went down: {before:?} to {alone:?}");
    assert!(alone[1..] == before[1..], "the others did not: {before:?} to {alone:?}");

    d.harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    d.frames(3);
    let together = levels(&d);
    let by = together[0] - before[0];
    assert!((together[0] - alone[0]).abs() < 1e-6, "the dragged clip did not move with the key: {alone:?} to {together:?}");
    for (a, b) in together.iter().zip(before) {
        assert!((a - b - by).abs() < 1e-6, "all by the same, with the pointer standing still: {before:?} to {together:?}");
    }

    d.harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    d.frames(3);
    assert_eq!(levels(&d), alone, "Shift let go: the others are back where they were");

    d.ok("ui.release", json!({}));
    d.frames(3);
    assert_eq!(levels(&d), alone, "the release keeps what the drag showed");
    assert_eq!(d.harness.state().session.history.undo.len(), undo + 1, "one undo step for the whole drag");
    d.exec("edit.undo", json!({}));
    assert_eq!(levels(&d), before);
}

/// A clip turned further down than the line shows (by the volume keys, or silence from an imported timeline) is not
/// pulled up to the line's lowest level by a Shift drag of the others, whichever way they go.
#[test]
fn a_shift_drag_leaves_a_level_under_the_lines_range_where_it_is() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("effects.setParam", json!({"clip": clips[1], "effect": "volume", "param": "level", "value": -200.0}));
    let levels = |d: &Driver| clips.map(|c| d.level(c).0);
    let before = levels(&d);
    assert_eq!(before[1], -200.0, "premise: the level is under the line's range");
    d.shift_drag(clips[0], 0.75, -10.0);
    let after = levels(&d);
    assert!(after[0] < before[0] - 1.0, "premise: the others went down: {before:?} to {after:?}");
    assert_eq!(after[1], before[1], "the clip under the range is as quiet as it was: {before:?} to {after:?}");
}

/// A level past the lowest Volume can hold (an imported timeline can carry -300 dB) does not stop a Shift drag: the
/// others move, and that clip comes back inside what Volume holds.
#[test]
fn a_shift_drag_moves_the_others_past_a_level_volume_cannot_hold() {
    let (mut d, clips) = Driver::three_clips();
    let hard_min = match filmcraft_project::find_effect("volume").and_then(|v| v.param("level")).map(|p| &p.kind) {
        Some(filmcraft_project::ParamKind::Float { min, .. }) => *min,
        _ => panic!("Volume has a level"),
    };
    let session = &mut d.harness.state_mut().session;
    let seq = session.state.active_sequence.expect("a sequence");
    let project = std::sync::Arc::make_mut(&mut session.project);
    let (_, it) = project.sequence_mut(seq).and_then(|s| s.find_item_mut(ClipId(clips[1]))).expect("the clip");
    it.effect_mut("volume").and_then(|e| e.param_mut("level")).expect("a Volume level").value = filmcraft_project::ParamValue::Float(hard_min - 12.5);
    d.frames(3);
    let levels = |d: &Driver| clips.map(|c| d.level(c).0);
    let before = levels(&d);
    assert!(before[1] < hard_min, "premise: the level is past what Volume holds");
    d.shift_drag(clips[0], 0.75, -10.0);
    let after = levels(&d);
    assert!(after[0] < before[0] - 1.0, "the others went down: {before:?} to {after:?}");
    assert!(after[1] >= hard_min, "the clip is back inside what Volume holds: {before:?} to {after:?}");
}

/// Clips with volume keyframes move at the playhead, wherever the line was grabbed: the keyframe on the playhead, or
/// the two around it. A clip the playhead is not on moves as a whole.
#[test]
fn a_shift_drag_moves_the_keyframes_at_the_playhead() {
    let (mut d, clips) = Driver::three_clips();
    d.keys(clips[0], &[(0.5, 0.0), (1.0, -3.0), (3.0, -6.0), (3.5, 0.0)]);
    let playhead = d.harness.state().session.playhead().seconds();
    d.keys(clips[1], &[(1.0, 0.0), (playhead, -4.0), (3.0, 0.0)]);
    d.keys(clips[2], &[(1.0, -2.0), (3.0, -8.0)]);
    d.frames(2);
    let keys = |d: &Driver| clips.map(|c| d.level(c).1);
    let before = keys(&d);
    // the stretch before the first keyframe, away from the playhead
    d.shift_drag(clips[0], 0.05, -10.0);
    let after = keys(&d);
    let moved: Vec<Vec<f64>> = after.iter().zip(&before).map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.1 - b.1).collect()).collect();
    let by = moved[0][1];
    assert!(by < -1.0, "{moved:?}");
    let want = [vec![0.0, by, by, 0.0], vec![0.0, by, 0.0], vec![by, by]];
    for (got, want) in moved.iter().zip(&want) {
        assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6), "{moved:?} for {want:?}");
    }
    let times = |keys: &[Vec<(i64, f64)>; 3]| keys.clone().map(|k| k.iter().map(|k| k.0).collect::<Vec<_>>());
    assert_eq!(times(&after), times(&before), "no keyframe moves in time");

    d.exec("edit.undo", json!({}));
    assert_eq!(keys(&d), before, "one undo step");

    // a keyframe grabbed with Shift moves alone, even with several clips selected: Shift keeps it to time or level
    let key = centre(d.rect(&format!("timeline.clip.{}.volume.kf.1", clips[1])));
    d.ok("ui.drag", json!({"from": {"x": key.0, "y": key.1}, "to": {"x": key.0 + 10.0, "y": key.1 + 40.0}, "steps": 6, "modifiers": {"shift": true}}));
    d.frames(3);
    let after = keys(&d);
    assert!(after[1][1].1 < before[1][1].1 - 1.0, "{before:?} to {after:?}");
    assert_eq!((&after[0], &after[2]), (&before[0], &before[2]), "the other clips stay");
    assert_eq!(times(&after), times(&before), "the drag went further up and down than along");
    d.exec("edit.undo", json!({}));

    let key = centre(d.rect(&format!("timeline.clip.{}.volume.kf.1", clips[1])));
    d.ok("ui.drag", json!({"from": {"x": key.0, "y": key.1}, "to": {"x": key.0 + 40.0, "y": key.1 + 10.0}, "steps": 6, "modifiers": {"shift": true}}));
    d.frames(3);
    let after = keys(&d);
    assert!(after[1][1].0 > before[1][1].0, "{before:?} to {after:?}");
    assert_eq!(after[1][1].1, before[1][1].1, "a drag further along than up and down keeps the level");
    assert_eq!((&after[0], &after[2]), (&before[0], &before[2]), "the other clips stay");
}

/// With Shift held a volume keyframe of a clip dragged on its own moves in time only or in level only, whichever way the
/// pointer went further, so it lands precisely; without Shift a diagonal drag moves it both ways. The same with several
/// audio clips selected (`a_shift_drag_moves_the_keyframes_at_the_playhead`): only a drag of the line moves them all.
#[test]
fn a_shift_drag_moves_a_volume_keyframe_in_time_or_in_level_only() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("timeline.select", json!({"clips": [clips[0]]}));
    d.keys(clips[0], &[(1.0, -3.0), (3.0, -6.0)]);
    let key = |d: &Driver| d.level(clips[0]).1[0];
    for (shift, by, in_time, in_level) in [(false, (40.0, 10.0), true, true), (true, (40.0, 10.0), true, false), (true, (10.0, 40.0), false, true)] {
        let before = key(&d);
        let at = centre(d.rect(&format!("timeline.clip.{}.volume.kf.0", clips[0])));
        d.ok("ui.drag", json!({"from": {"x": at.0, "y": at.1}, "to": {"x": at.0 + by.0, "y": at.1 + by.1}, "steps": 6, "modifiers": {"shift": shift}}));
        d.frames(3);
        let after = key(&d);
        assert_eq!(after.0 != before.0, in_time, "Shift {shift}, by {by:?}: moved in time: {before:?} to {after:?}");
        assert_eq!(after.1 != before.1, in_level, "Shift {shift}, by {by:?}: moved in level: {before:?} to {after:?}");
        d.exec("edit.undo", json!({}));
        assert_eq!(key(&d), before, "one undo step");
    }
}

/// A volume keyframe with a level Volume does not take from anyone (an imported timeline can carry 20 dB) moves in time
/// with Shift and keeps its level, also when the drag went to another level first and came back.
#[test]
fn a_volume_keyframe_past_the_range_moves_in_time() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("timeline.select", json!({"clips": [clips[0]]}));
    d.keys(clips[0], &[(1.0, -3.0), (3.0, -6.0)]);
    let session = &mut d.harness.state_mut().session;
    let seq = session.state.active_sequence.expect("a sequence");
    let (_, it) = std::sync::Arc::make_mut(&mut session.project).sequence_mut(seq).and_then(|s| s.find_item_mut(ClipId(clips[0]))).expect("the clip");
    it.effect_mut("volume").and_then(|e| e.param_mut("level")).expect("a level").keyframes[0].value = filmcraft_project::ParamValue::Float(20.0);
    d.frames(3);
    let key = |d: &Driver| d.level(clips[0]).1[0];
    let before = key(&d);
    let at = centre(d.rect(&format!("timeline.clip.{}.volume.kf.0", clips[0])));
    d.ok("ui.drag", json!({"from": {"x": at.0, "y": at.1}, "to": {"x": at.0 + 40.0, "y": at.1 + 10.0}, "steps": 6, "modifiers": {"shift": true}}));
    d.frames(3);
    assert!(key(&d).0 > before.0 && key(&d).1 == 20.0, "{before:?} to {:?}", key(&d));
    d.exec("edit.undo", json!({}));
    assert_eq!(key(&d), before, "one undo step");

    d.ok("ui.drag", json!({"from": {"x": at.0, "y": at.1}, "to": {"x": at.0 + 40.0, "y": at.1 + 10.0}, "steps": 6, "hold": true}));
    d.frames(3);
    assert!(key(&d).1 < 15.0, "premise: the level went with the pointer: {:?}", key(&d));
    d.harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    d.frames(3);
    assert!(key(&d).0 > before.0 && key(&d).1 == 20.0, "Shift gives the level back: {before:?} to {:?}", key(&d));
    d.ok("ui.release", json!({}));
    d.frames(3);
    d.exec("edit.undo", json!({}));
    assert_eq!(key(&d), before, "one undo step");
}

/// Option and a click on the volume line add a keyframe there; the same click without Option adds none.
#[test]
fn an_option_click_on_the_volume_line_adds_a_keyframe() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("timeline.select", json!({"clips": [clips[0]]}));
    let line = d.rect(&format!("timeline.clip.{}.volume", clips[0]));
    let (x, y) = (line[0] + line[2] * 0.5, line[1] + line[3] * 0.5);
    d.ok("ui.click", json!({"x": x, "y": y}));
    d.frames(60);
    assert!(d.level(clips[0]).1.is_empty(), "a click adds no keyframe");
    d.ok("ui.click", json!({"x": x, "y": y, "modifiers": {"alt": true}}));
    d.frames(3);
    let added = d.level(clips[0]).1;
    assert_eq!(added.len(), 1, "Option adds one keyframe: {added:?}");
    d.exec("edit.undo", json!({}));
    assert!(d.level(clips[0]).1.is_empty(), "one undo step");
}

/// Holding Option over the volume line shows the pointer the Pen tool shows for adding a keyframe, in place of the up
/// and down arrows that drag the level; letting go brings the arrows back.
#[test]
fn option_over_the_volume_line_shows_the_adding_pointer() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("timeline.select", json!({"clips": [clips[0]]}));
    let line = d.rect(&format!("timeline.clip.{}.volume", clips[0]));
    let at = egui::pos2((line[0] + line[2] * 0.5) as f32, (line[1] + line[3] * 0.5) as f32);
    let cursor = |d: &Driver| d.harness.output().platform_output.cursor_icon;
    let hover = |d: &mut Driver, alt: bool| {
        d.harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers { alt, ..egui::Modifiers::NONE }));
        d.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        d.frames(3);
    };
    hover(&mut d, false);
    assert_eq!(cursor(&d), egui::CursorIcon::ResizeVertical, "the line drags its level up and down");
    hover(&mut d, true);
    let adding =
        craft::behavior::PaintedCursor::tool(craft::ui::primitives::ToolIcon::Pen.icon(), egui::vec2(0.0, 24.0), Some(craft::behavior::CursorBadge::Add));
    assert_eq!(
        craft::ui::runtime::cursor::current(&d.harness.ctx),
        Some(craft::behavior::Cursor::Painted(adding)),
        "Option adds a key: the Pen tool's pointer"
    );
    hover(&mut d, false);
    assert_eq!(cursor(&d), egui::CursorIcon::ResizeVertical, "without Option the arrows are back");
}

/// Option on the edge of an audio clip trims it, also at the height of its volume line: no keyframe is added there, and
/// the clip goes over the one after it.
#[test]
fn an_option_drag_of_an_audio_edge_trims_over_the_next_clip_and_adds_no_keyframe() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("timeline.select", json!({"clips": []}));
    let (body, line) = (d.rect(&format!("timeline.clip.{}", clips[0])), d.rect(&format!("timeline.clip.{}.volume", clips[0])));
    let next = d.item(clips[2]).start;
    let (edge, y) = (body[0] + body[2], centre(line).1);
    d.ok("ui.drag", json!({"from": {"x": edge - 2.0, "y": y}, "to": {"x": edge + 7.0 * 60.0, "y": y}, "steps": 20, "modifiers": {"alt": true}}));
    d.frames(3);
    assert!(d.level(clips[0]).1.is_empty(), "no keyframe");
    let (first, second) = (d.item(clips[0]), d.item(clips[2]));
    assert!(first.end() > next, "the edge went past where the next clip began: {:?}", first.end());
    assert_eq!(second.start, first.end(), "which now begins where the trimmed clip ends");
}

/// Dragging an edge of one of several selected clips changes that edge of all of them by the same amount. A selected clip
/// never grows over another selected one; it stops there and the others go on. A clip that runs out of media before
/// that stops them all.
#[test]
fn an_edge_drag_changes_every_selected_clip() {
    let (mut d, clips) = Driver::three_clips();
    let ends = |d: &Driver| clips.map(|c| d.item(c).end().0);
    let before = ends(&d);
    let drag = |d: &mut Driver, by: f64| {
        let (body, line) = (d.rect(&format!("timeline.clip.{}", clips[1])), d.rect(&format!("timeline.clip.{}.volume", clips[1])));
        let (edge, y) = (body[0] + body[2], centre(line).1);
        d.ok("ui.drag", json!({"from": {"x": edge - 2.0, "y": y}, "to": {"x": edge - 2.0 + by, "y": y}, "steps": 12}));
        d.frames(3);
    };
    drag(&mut d, -60.0);
    let shorter = ends(&d);
    let delta = shorter[1] - before[1];
    assert!(delta < 0, "the dragged clip got shorter");
    assert_eq!(shorter, before.map(|e| e + delta), "and every selected clip with it");
    d.exec("edit.undo", json!({}));
    assert_eq!(ends(&d), before, "one undo step");

    d.exec("timeline.select", json!({"clips": clips}));
    drag(&mut d, 7.0 * 60.0);
    let longer = ends(&d);
    let delta = longer[1] - before[1];
    assert!(delta > ticks(6.0), "longer by the drag: {delta}");
    assert_eq!(longer[2] - before[2], delta, "the third clip too");
    assert_eq!(longer[0], d.item(clips[2]).start.0, "the first stops at the selected clip after it");
    d.exec("edit.undo", json!({}));

    // the second clip starts further into its media, so it runs out first: every clip stops with it
    let item = d.exec("sequence.inspect", json!({}))["audio"][1]["items"][0]["item"].clone();
    d.exec("timeline.select", json!({"clips": [clips[1]]}));
    d.exec("edit.clear", json!({}));
    d.exec("timeline.place", json!({"item": item, "track": "A2", "time": 0, "sourceIn": ticks(2.0), "duration": ticks(4.0), "video": false}));
    let second = d.exec("sequence.inspect", json!({}))["audio"][1]["items"][0]["clip"].as_u64().unwrap();
    let was = (d.item(second).end().0, d.item(clips[2]).end().0);
    let r = d.exec("timeline.trim", json!({"clip": second, "edge": "out", "delta": ticks(10_000.0), "overwrite": true, "clips": [clips[0], second, clips[2]]}));
    let delta = r["delta"].as_i64().unwrap();
    assert!(delta > 0, "the clips got longer");
    assert_eq!((d.item(second).end().0 - was.0, d.item(clips[2]).end().0 - was.1), (delta, delta), "all stop where one runs out");
    let session = &d.harness.state().session;
    let trimmed = d.item(second);
    let media = filmcraft_engine::media_duration(&session.project, &session.media, trimmed.item).unwrap();
    assert_eq!(trimmed.source_out(), media, "at the end of the media of the second clip");
}

/// The waveform of an imported file is kept in the media cache, so the next start shows it without reading the sound.
#[test]
fn a_waveform_is_kept_in_the_media_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tone.wav");
    let sound: Vec<f32> = (0..96_000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    std::fs::write(&path, filmcraft_engine::previews::write_wav_f32(&sound, 48_000)).unwrap();
    let mut session = demo_session();
    session.prefs_path = Some(dir.path().join("data").join("preferences.json"));
    let mut d = Driver::open(session, builder().with_size(egui::vec2(1600.0, 1100.0)));
    let item = d.exec("file.import", json!({"paths": [path]}))["items"][0].clone();
    d.exec("timeline.place", json!({"item": item, "track": "A1", "time": 0}));
    let folder = dir.path().join("data/Media Cache").join(filmcraft_engine::peak_cache::FOLDER);
    let kept = || std::fs::read_dir(&folder).map(|files| files.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "peaks")).count()).unwrap_or(0);
    for _ in 0..500 {
        d.frames(1);
        if kept() > 0 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no waveform in {}", folder.display());
}

/// A file recorded again under its name gets its waveform made again once the changed file is read: the Timeline does
/// not go on showing the shape of the old recording.
#[test]
fn a_file_changed_on_disk_gets_its_waveform_made_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.wav");
    let tone = |samples: usize, level: f32| -> Vec<u8> {
        let sound: Vec<f32> = (0..samples).map(|i| (i as f32 * 0.05).sin() * level).collect();
        filmcraft_engine::previews::write_wav_f32(&sound, 48_000)
    };
    std::fs::write(&path, tone(96_000, 0.1)).unwrap();
    let mut d = Driver::open(demo_session(), builder().with_size(egui::vec2(1600.0, 1100.0)));
    let item = d.exec("file.import", json!({"paths": [path]}))["items"][0].as_u64().unwrap();
    d.exec("timeline.place", json!({"item": item, "track": "A1", "time": 0}));
    let loudest = |d: &Driver| -> Option<f32> {
        let peaks = d.harness.state().tl.peaks.get((filmcraft_engine::project::ItemId(item), 0))?;
        Some(peaks.iter().fold(0f32, |m, (a, b)| m.max(a.abs()).max(b.abs())))
    };
    d.wait_until("the waveform of the first recording", |d| loudest(d).is_some());
    let quiet = loudest(&d).unwrap();
    assert!(quiet < 0.2, "the premise: the first recording is quiet: {quiet}");
    // the watcher's first look remembers the file as it is; then it is recorded again, louder and longer
    d.exec("media.refreshChanged", json!({}));
    std::fs::write(&path, tone(144_000, 0.8)).unwrap();
    assert_eq!(d.exec("media.refreshChanged", json!({}))["refreshed"], json!([item]), "the premise: the changed file was read again");
    d.wait_until("the waveform of the new recording", |d| loudest(d).is_some_and(|now| now > 3.0 * quiet));
}

/// The clips keep their distance in decibels: they all stop where the loudest reaches the top of the range, and one
/// that is already at the bottom does not hold the others up there.
#[test]
fn a_shift_drag_stops_all_clips_where_one_reaches_the_end_of_the_range() {
    let (mut d, clips) = Driver::three_clips();
    let set = |d: &mut Driver, clip: u64, db: f64| {
        d.exec("effects.setParam", json!({"clip": clip, "effect": "volume", "param": "level", "value": db}));
    };
    set(&mut d, clips[1], 14.0);
    d.shift_drag(clips[0], 0.75, 14.0);
    assert_eq!(clips.map(|c| d.level(c).0), [1.0, 15.0, 1.0]);
    d.exec("edit.undo", json!({}));

    set(&mut d, clips[1], -96.0);
    d.shift_drag(clips[0], 0.75, -10.0);
    let [dragged, silent, other] = clips.map(|c| d.level(c).0);
    assert!(dragged < -1.0 && dragged == other && silent == -96.0, "{dragged} {silent} {other}");
}

/// A keyframe trimmed off the clip still shapes its line, so beside the playhead it moves too: the level there changes
/// by as much as the other clips'.
#[test]
fn a_shift_drag_moves_a_trimmed_off_keyframe_beside_the_playhead() {
    let (mut d, clips) = Driver::three_clips();
    d.keys(clips[0], &[(0.5, 0.0), (1.0, 0.0), (3.0, -6.0)]);
    d.exec("timeline.trim", json!({"clip": clips[0], "edge": "out", "delta": -ticks(1.5)}));
    d.frames(2);
    let keys = |d: &Driver| d.level(clips[0]).1.iter().map(|k| k.1).collect::<Vec<_>>();
    let (before, still) = (keys(&d), d.level(clips[1]).0);
    assert_eq!(before.len(), 3, "premise: the keyframe is kept");
    d.shift_drag(clips[1], 0.75, -10.0);
    let by = d.level(clips[1]).0 - still;
    let moved: Vec<f64> = keys(&d).iter().zip(&before).map(|(a, b)| a - b).collect();
    assert!(by < -1.0 && moved.iter().zip([0.0, by, by]).all(|(a, b)| (a - b).abs() < 1e-6), "{moved:?}, the other clip by {by}");
}

/// The Level field is typed into as a plain number, in Properties and in Effect Controls: the edit starts without
/// " dB", so a sum typed after the number is worked out (-6 and "+2" give -4), and the unit is back once the value is
/// entered. The value a screen reader reads keeps the unit through the edit.
#[test]
fn the_level_field_is_typed_as_a_plain_number_that_takes_a_sum() {
    for (panel, field) in [("Properties", "properties.volume.level.value"), ("EffectControls", "effectControls.volume.level")] {
        let (mut d, pair) = Driver::demo(&[panel]);
        d.exec("timeline.select", json!({"clips": [pair.audio]}));
        d.exec("effects.setParam", json!({"clip": pair.audio, "effect": "volume", "param": "level", "value": -6.0}));
        d.frames(3);
        if panel == "EffectControls" {
            reveal_in_effect_controls(&mut d, field, Driver::rect);
        }
        let shown = |d: &mut Driver| d.find_element(field).map(|e| e["value"].to_string()).unwrap_or_else(|| panic!("no element {field}"));
        assert!(shown(&mut d).contains("dB"), "{panel}: at rest the field shows its unit: {}", shown(&mut d));
        d.ok("ui.click", json!({"id": field}));
        d.frames(2);
        assert!(d.harness.ctx.text_edit_focused(), "{panel}: the click starts an edit");
        let editing = shown(&mut d);
        assert!(editing.contains("-6"), "{panel}: the edit starts from the number: {editing}");
        assert_eq!(editing.matches("dB").count(), 1, "{panel}: the value read while editing names its unit once: {editing}");
        d.ok("ui.key", json!({"key": "End"}));
        d.ok("ui.type", json!({"text": "+2"}));
        d.ok("ui.key", json!({"key": "Enter"}));
        d.frames(3);
        assert!((d.level(pair.audio).0 - -4.0).abs() < 1e-6, "{panel}: -6 + 2 is entered as -4, not {}", d.level(pair.audio).0);
        assert!(shown(&mut d).contains("dB"), "{panel}: the unit is back: {}", shown(&mut d));
    }
}

/// An angle in Effect Controls is typed as a plain number, as the other number fields are: the edit starts without the
/// degree sign, so a sum typed after the number is worked out (30 and "+2" give 32). The value a screen reader reads keeps
/// the unit through the edit.
#[test]
fn an_angle_in_effect_controls_is_typed_as_a_plain_number_that_takes_a_sum() {
    const FIELD: &str = "effectControls.motion.rotation";
    let (mut d, pair) = Driver::demo(&["EffectControls"]);
    d.exec("timeline.select", json!({"clips": [pair.video]}));
    d.exec("effects.setParam", json!({"clip": pair.video, "effect": "motion", "param": "rotation", "value": 30.0}));
    d.frames(3);
    reveal_in_effect_controls(&mut d, FIELD, Driver::rect);
    let shown = |d: &mut Driver| d.find_element(FIELD).map(|e| e["value"].to_string()).unwrap_or_else(|| panic!("no element {FIELD}"));
    let rotation = |d: &Driver| d.item(pair.video).effect("motion").unwrap().param("rotation").unwrap().value.as_f64().unwrap();
    assert!(shown(&mut d).contains('°'), "at rest the field shows its unit: {}", shown(&mut d));
    d.ok("ui.click", json!({"id": FIELD}));
    d.frames(2);
    assert!(d.harness.ctx.text_edit_focused(), "the click starts an edit");
    let editing = shown(&mut d);
    assert!(editing.contains("30") && editing.matches('°').count() == 1, "the value read while editing names its unit once: {editing}");
    d.ok("ui.key", json!({"key": "End"}));
    d.ok("ui.type", json!({"text": "+2"}));
    d.ok("ui.key", json!({"key": "Enter"}));
    d.frames(3);
    assert!((rotation(&d) - 32.0).abs() < 1e-6, "30 + 2 is entered as 32, not {}", rotation(&d));
    assert!(shown(&mut d).contains('°'), "the unit is back: {}", shown(&mut d));
}

/// Copy with an effect selected in Effect Controls copies that effect, not the clip: Paste on another clip, or on its
/// effect in Effect Controls, sets the effect there and places no clip.
#[test]
fn copy_in_effect_controls_copies_the_selected_effect_for_another_clip() {
    const VOLUME: &str = "effectControls.effect.volume";
    let (mut d, [a, b, c]) = Driver::three_clips();
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    let clips = |d: &Driver| {
        let seq = d.harness.state().session.active_sequence().unwrap();
        [TrackKind::Video, TrackKind::Audio].into_iter().flat_map(|kind| seq.tracks(kind)).map(|t| t.items.len()).sum::<usize>()
    };
    let count = clips(&d);
    d.exec("timeline.select", json!({"clips": [a]}));
    d.exec("effects.setParam", json!({"clip": a, "effect": "volume", "param": "level", "value": -7.0}));
    d.frames(3);
    reveal_in_effect_controls(&mut d, VOLUME, Driver::rect);
    d.click(VOLUME);
    d.frames(2);
    d.ok("ui.key", json!({"key": "Cmd+C"}));
    d.frames(2);
    // on another clip, selected in the timeline
    d.exec("timeline.select", json!({"clips": [b]}));
    d.frames(3);
    d.ok("ui.key", json!({"key": "Cmd+V"}));
    d.frames(3);
    assert_eq!(clips(&d), count, "Paste places no clip");
    assert!((d.level(b).0 - -7.0).abs() < 1e-6, "the copied Volume is on the second clip: {}", d.level(b).0);
    // on the effect of a third clip, pressed in Effect Controls
    d.exec("timeline.select", json!({"clips": [c]}));
    d.frames(3);
    reveal_in_effect_controls(&mut d, VOLUME, Driver::rect);
    d.click(VOLUME);
    d.frames(2);
    d.ok("ui.key", json!({"key": "Cmd+V"}));
    d.frames(3);
    assert_eq!(clips(&d), count, "Paste over the effect places no clip either");
    assert!((d.level(c).0 - -7.0).abs() < 1e-6, "the copied Volume is on the third clip: {}", d.level(c).0);
    assert!((d.level(a).0 - -7.0).abs() < 1e-6, "and the first clip keeps its own");
}

/// A mouse press on the Level value empties it for typing (Nick, 2026-12-15): a number typed next replaces the level,
/// also a negative one, and text starting with + * / is a sum on the level that was there.
#[test]
fn a_mouse_click_on_the_level_lets_typing_replace_it_or_work_on_it() {
    for (panel, field) in [("Properties", "properties.volume.level.value"), ("EffectControls", "effectControls.volume.level")] {
        let (mut d, pair) = Driver::demo(&[panel]);
        d.exec("timeline.select", json!({"clips": [pair.audio]}));
        d.frames(3);
        if panel == "EffectControls" {
            reveal_in_effect_controls(&mut d, field, Driver::rect);
        } else {
            reveal_in_panel(&mut d, field);
        }
        for (typed, want) in [("-24", -24.0), ("3", 3.0), ("+3", 9.0), ("/3", 2.0), ("*2", 12.0)] {
            d.exec("effects.setParam", json!({"clip": pair.audio, "effect": "volume", "param": "level", "value": 6.0}));
            d.frames(3);
            d.rect(field);
            // As a hand does it: down, held for a few frames, up.
            let at = d.rect(field);
            let pos = egui::pos2((at[0] + at[2] / 2.0) as f32, (at[1] + at[3] / 2.0) as f32);
            for pressed in [true, false] {
                crate::support::step(&mut d.harness, |raw| {
                    raw.events.push(egui::Event::PointerMoved(pos));
                    raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
                });
                d.frames(6);
            }
            assert!(d.harness.ctx.text_edit_focused(), "{panel}: the click starts an edit");
            d.ok("ui.type", json!({"text": typed}));
            d.ok("ui.key", json!({"key": "Enter"}));
            d.frames(3);
            assert!((d.level(pair.audio).0 - want).abs() < 1e-6, "{panel}: 6 then \"{typed}\" is {want}, not {}", d.level(pair.audio).0);
        }
    }
}

/// A selected clip on a locked track keeps its level: the Shift drag moves the other selected clips without it.
#[test]
fn a_shift_drag_leaves_a_selected_clip_on_a_locked_track_alone() {
    let (mut d, clips) = Driver::three_clips();
    d.exec("effects.setParam", json!({"clip": clips[1], "effect": "volume", "param": "level", "value": -9.0}));
    d.exec("timeline.setTrack", json!({"track": "A2", "locked": true}));
    d.frames(2);
    assert!(d.selected().contains(&clips[1]), "premise: the clip on the locked track is still selected");
    let levels = |d: &Driver| clips.map(|c| d.level(c).0);
    let before = levels(&d);
    d.shift_drag(clips[0], 0.75, -10.0);
    let after = levels(&d);
    let by = after[0] - before[0];
    assert!(by < -1.0 && (after[2] - before[2] - by).abs() < 1e-6, "the unlocked clips move together: {before:?} to {after:?}");
    assert_eq!(after[1], before[1], "the locked track's clip stays");
}

/// A volume drag whose lane goes away under the pointer ends with no event. Shift pressed afterwards takes nothing back:
/// the edits made since, and their undo steps, are still there.
#[test]
fn shift_after_a_volume_drag_that_lost_its_lane_keeps_the_later_edits() {
    let (mut d, clips) = Driver::three_clips();
    let active = |d: &Driver| d.harness.state().session.state.active_sequence.expect("a sequence").0;
    let first = active(&d);
    d.exec("file.newSequence", json!({"name": "Other"}));
    let other = active(&d);
    d.exec("sequence.open", json!({"item": first}));
    d.exec("timeline.select", json!({"clips": clips}));
    d.ok("ui.set", json!({"tool": "Selection", "timeline": {"pps": 60.0, "scroll": 0.0}}));
    d.frames(3);

    let (body, line) = (d.rect(&format!("timeline.clip.{}", clips[0])), d.rect(&format!("timeline.clip.{}.volume", clips[0])));
    let (x, y) = (body[0] + body[2] * 0.75, centre(line).1);
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x, "y": y + 10.0}, "steps": 6, "hold": true}));
    d.frames(3);
    d.exec("sequence.open", json!({"item": other}));
    d.frames(3);
    d.ok("ui.release", json!({}));
    d.frames(3);
    d.exec("sequence.open", json!({"item": first}));
    d.exec("effects.setParam", json!({"clip": clips[1], "effect": "volume", "param": "level", "value": -9.0}));
    d.frames(3);
    let levels = |d: &Driver| clips.map(|c| d.level(c).0);
    let (before, undo) = (levels(&d), d.harness.state().session.history.undo.len());

    d.harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    d.frames(3);
    assert_eq!(levels(&d), before, "the edit made after the drag is still there");
    assert_eq!(d.harness.state().session.history.undo.len(), undo, "and so is the history");
}

impl Driver {
    fn volume_key(&mut self, clip: u64, n: usize) -> (f64, f64) {
        centre(self.rect(&format!("timeline.clip.{clip}.volume.kf.{n}")))
    }
    fn click_volume_key(&mut self, clip: u64, n: usize, shift: bool) {
        let at = self.volume_key(clip, n);
        self.ok("ui.click", json!({"x": at.0, "y": at.1, "modifiers": {"shift": shift}}));
        self.frames(3);
    }
    fn drag_volume_key(&mut self, clip: u64, n: usize, by: (f64, f64), extra: serde_json::Value) {
        let at = self.volume_key(clip, n);
        let mut params = json!({"from": {"x": at.0, "y": at.1}, "to": {"x": at.0 + by.0, "y": at.1 + by.1}, "steps": 6});
        for (name, value) in extra.as_object().into_iter().flatten() {
            params[name] = value.clone();
        }
        self.ok("ui.drag", params);
        self.frames(3);
    }
    fn volume_keys<const N: usize>(&self, clips: [u64; N]) -> Vec<(i64, f64)> {
        clips.iter().flat_map(|c| self.level(*c).1).collect()
    }
}

/// Volume keyframes picked with a click and Shift+clicks, on two clips of two tracks, move together: by the same time and
/// the same decibels, in one undo step, and stay selected; with Shift held only in time or only in level. The keyframe
/// that was not picked stays.
#[test]
fn selected_volume_keyframes_move_together_across_clips() {
    let (mut d, [a, b, _]) = Driver::three_clips();
    d.keys(a, &[(1.0, -3.0), (2.0, -6.0), (3.5, -9.0)]);
    d.keys(b, &[(1.5, -12.0)]);
    d.click_volume_key(a, 0, false);
    d.click_volume_key(a, 1, true);
    d.click_volume_key(b, 0, true);
    let before = d.volume_keys([a, b]);
    let undo = d.harness.state().session.history.undo.len();
    for (shift, by, in_time, in_level) in [(false, (30.0, 8.0), true, true), (true, (40.0, 8.0), true, false), (true, (8.0, 40.0), false, true)] {
        d.drag_volume_key(a, 1, by, json!({"modifiers": {"shift": shift}}));
        let after = d.volume_keys([a, b]);
        let step = (after[1].0 - before[1].0, after[1].1 - before[1].1);
        assert_eq!((step.0 > 0, step.1 < -0.1), (in_time, in_level), "Shift {shift}, by {by:?}: {before:?} to {after:?}");
        for n in [0, 1, 3] {
            assert_eq!(after[n].0 - before[n].0, step.0, "all by the same time: {before:?} to {after:?}");
            assert!((after[n].1 - before[n].1 - step.1).abs() < 1e-6, "all by the same level: {before:?} to {after:?}");
        }
        assert_eq!(after[2], before[2], "the keyframe that is not selected stays");
        assert_eq!(d.harness.state().session.history.undo.len(), undo + 1, "one undo step");
        // the selection follows the undo, so the next round drags the same three
        d.exec("edit.undo", json!({}));
        d.frames(3);
        assert_eq!(d.volume_keys([a, b]), before);
    }
}

/// Selected keyframes stop before one that is not selected, and Escape puts all of them back, still selected.
#[test]
fn selected_volume_keyframes_stop_at_their_neighbour_and_escape_puts_them_back() {
    let (mut d, [a, ..]) = Driver::three_clips();
    d.keys(a, &[(1.0, -3.0), (2.0, -6.0), (3.0, -9.0)]);
    d.click_volume_key(a, 0, false);
    d.click_volume_key(a, 1, true);
    let before = d.volume_keys([a]);
    d.drag_volume_key(a, 0, (100.0, 0.0), json!({"hold": true}));
    let held = d.volume_keys([a]);
    assert_eq!(held.len(), 3, "no keyframe landed on another: {held:?}");
    assert!(held[1].0 > before[1].0 && held[1].0 < held[2].0, "{before:?} to {held:?}");
    assert_eq!((held[2], held[1].0 - held[0].0), (before[2], before[1].0 - before[0].0));
    d.ok("ui.key", json!({"key": "Escape"}));
    d.frames(3);
    assert_eq!(d.volume_keys([a]), before, "Escape");
    d.ok("ui.release", json!({}));
    d.frames(3);
    d.drag_volume_key(a, 1, (0.0, 10.0), json!({}));
    let after = d.volume_keys([a]);
    assert!(after[0].1 < before[0].1 && after[1].1 < before[1].1, "both are still selected: {before:?} to {after:?}");
}

/// A drag of a keyframe that is not selected moves it alone. Delete takes the selected keyframes and never the clip, also
/// while the key is held; once a clip is picked, Delete is the clip's again.
#[test]
fn delete_takes_the_selected_volume_keyframes_not_the_clip() {
    let (mut d, [a, b, _]) = Driver::three_clips();
    d.keys(a, &[(1.0, -3.0), (2.0, -6.0), (3.0, -9.0)]);
    d.keys(b, &[(1.5, -12.0)]);
    d.click_volume_key(a, 0, false);
    d.click_volume_key(b, 0, true);
    let before = d.volume_keys([a, b]);
    d.drag_volume_key(a, 2, (0.0, 10.0), json!({}));
    let after = d.volume_keys([a, b]);
    assert!(after[2].1 < before[2].1 && after[..2] == before[..2] && after[3] == before[3], "{before:?} to {after:?}");
    d.exec("edit.undo", json!({}));
    d.click_volume_key(a, 0, false);
    d.click_volume_key(b, 0, true);

    let press = |d: &mut Driver, repeat: bool| {
        let event = |pressed| egui::Event::Key { key: egui::Key::Delete, physical_key: None, pressed, repeat, modifiers: egui::Modifiers::NONE };
        if !repeat {
            d.harness.input_mut().events.push(event(false));
        }
        d.harness.input_mut().events.push(event(true));
        d.frames(2);
    };
    press(&mut d, false);
    assert_eq!(d.volume_keys([a, b]), before[1..3], "the two selected keyframes are gone");
    press(&mut d, true);
    assert_eq!(d.volume_keys([a, b]), before[1..3], "holding the key takes no clip");
    d.exec("edit.undo", json!({}));
    d.frames(3);
    assert_eq!(d.volume_keys([a, b]), before, "one undo step");

    d.click_volume_key(a, 1, false);
    let body = d.rect(&format!("timeline.clip.{b}"));
    d.ok("ui.click", json!({"x": body[0] + body[2] * 0.9, "y": body[1] + 5.0}));
    d.frames(3);
    assert_eq!(d.selected(), [b]);
    press(&mut d, false);
    let session = &d.harness.state().session;
    let seq = session.active_sequence().unwrap();
    assert!(seq.find_item(ClipId(b)).is_none(), "the clip picked last");
    assert_eq!(d.volume_keys([a]).len(), 3, "not the keyframe picked before it");
}

/// A box drawn with the Pen tool from a clip's body selects the volume keyframes under it, across tracks.
#[test]
fn a_pen_box_selects_volume_keyframes_across_tracks() {
    let (mut d, [a, b, _]) = Driver::three_clips();
    d.keys(a, &[(1.0, -3.0), (2.0, -6.0), (3.0, -9.0)]);
    d.keys(b, &[(1.5, -12.0)]);
    d.ok("ui.set", json!({"tool": "Pen"}));
    d.frames(3);
    let (first, last) = (d.rect(&format!("timeline.clip.{a}")), d.rect(&format!("timeline.clip.{b}")));
    let (from, to) = ((first[0] + 40.0, first[1] + 3.0), (first[0] + 150.0, last[1] + last[3] - 3.0));
    let before = d.volume_keys([a, b]);
    d.drag(from, (to.0 - from.0, to.1 - from.1));
    d.frames(3);
    assert_eq!(d.volume_keys([a, b]), before, "the box changes nothing");
    d.shot("volume-keys-selected");
    d.ok("ui.set", json!({"tool": "Selection"}));
    d.frames(3);
    d.drag_volume_key(b, 0, (0.0, 8.0), json!({}));
    let after = d.volume_keys([a, b]);
    let moved: Vec<bool> = after.iter().zip(&before).map(|(a, b)| a.1 < b.1).collect();
    assert_eq!(moved, [true, true, false, true], "{before:?} to {after:?}");
}

/// Copy takes the selected keyframes of a Volume line and not their clip; Paste puts them on the clip selected next. The
/// menu of one of several selected keyframes runs their curve backwards.
#[test]
fn volume_keyframes_are_copied_pasted_and_reversed() {
    let (mut d, [a, b, _]) = Driver::three_clips();
    d.keys(a, &[(1.0, -3.0), (2.0, -6.0), (3.0, -9.0)]);
    d.click_volume_key(a, 0, false);
    d.click_volume_key(a, 1, true);
    d.menu("edit.copy");
    let start = d.harness.state().session.active_sequence().unwrap().find_item(ClipId(b)).unwrap().1.start;
    d.exec("timeline.select", json!({"clips": [b]}));
    d.exec("playhead.set", json!({"time": start.0}));
    d.frames(2);
    d.menu("edit.paste");
    d.frames(3);
    let levels = |keys: &[(i64, f64)]| keys.iter().map(|k| k.1).collect::<Vec<_>>();
    assert_eq!(levels(&d.volume_keys([b])), [-3.0, -6.0]);
    let undo = d.harness.state().session.history.undo.len();
    let key = format!("timeline.clip.{b}.volume.kf.0");
    d.ok("ui.click", json!({"id": key, "button": "right"}));
    d.frames(3);
    d.shot("volume-key-menu");
    d.ok("ui.click", json!({"id": format!("{key}.reverse")}));
    d.frames(3);
    assert_eq!(levels(&d.volume_keys([b])), [-6.0, -3.0]);
    assert_eq!(d.harness.state().session.history.undo.len(), undo + 1);
}
