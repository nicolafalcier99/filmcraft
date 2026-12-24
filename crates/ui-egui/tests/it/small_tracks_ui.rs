//! Small tracks: a track lower than 37 points shows its clips' colour, name and fx badge, and a transition as a bar,
//! and asks for none of the pictures and waveforms it leaves out.

use crate::support::{Drive, Launch, builder, demo_session, driver, shots_dir};
use filmcraft_engine::project::ItemId;
use serde_json::json;

driver!(Driver);

impl Driver {
    fn demo() -> Self {
        let mut d = Driver::open(demo_session(), builder().with_size(egui::vec2(1600.0, 1100.0)));
        d.frames(3);
        d
    }

    fn heights(&mut self, height: u32) {
        self.ok("ui.set", json!({"timeline": {"audioTrackHeight": height, "videoTrackHeight": height}}));
        self.frames(3);
    }

    /// The first audio clip and the keys of its Volume line.
    fn audio_clip(&mut self) -> (u64, usize) {
        let seq = self.exec("sequence.inspect", json!({}));
        let clip = seq["audio"][0]["items"][0]["clip"].as_u64().expect("an audio clip");
        let id = filmcraft_project::ClipId(clip);
        let it = self.harness.state().session.active_sequence().unwrap().find_item(id).unwrap().1.clone();
        let level = it.effects.iter().find(|e| e.effect == "volume").and_then(|e| e.param("level")).expect("volume");
        (clip, level.keyframes.len())
    }
}

/// A sound file placed on a small track is not read for its waveform; one point higher it is.
#[test]
fn a_small_track_asks_for_no_waveform() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.wav");
    let sound: Vec<f32> = (0..96_000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    std::fs::write(&path, filmcraft_engine::previews::write_wav_f32(&sound, 48_000)).unwrap();
    let mut d = Driver::demo();
    d.heights(36);
    let item = d.exec("file.import", json!({"paths": [path]}))["items"][0].as_u64().unwrap();
    d.exec("timeline.place", json!({"item": item, "track": "A1", "time": 0}));
    let read = |d: &Driver| d.harness.state().tl.peaks.get((ItemId(item), 0)).is_some();
    for _ in 0..40 {
        d.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!read(&d), "a small track shows no waveform");
    d.heights(37);
    d.wait_until("the waveform of the clip on the taller track", |d| read(d));
}

/// Zooming a timeline of small tracks makes no thumbnails.
#[test]
fn a_small_track_asks_for_no_thumbnail() {
    let mut d = Driver::demo();
    let settle = |d: &mut Driver| {
        for _ in 0..40 {
            d.frames(1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    d.ok("ui.set", json!({"timeline": {"thumbnails": "continuous"}}));
    d.heights(36);
    settle(&mut d);
    let before = d.harness.state().thumbnail_textures();
    d.ok("ui.set", json!({"timeline": {"pps": 400.0, "scroll": 0.0}}));
    settle(&mut d);
    assert_eq!(d.harness.state().thumbnail_textures(), before, "a small track shows no thumbnail");
    d.heights(80);
    d.wait_until("thumbnails on the taller track", |d| d.harness.state().thumbnail_textures() > before);
}

/// The Pen adds no keyframe on a line nobody sees: a press where it runs on a taller track leaves the clip as it was.
#[test]
fn a_small_tracks_hidden_line_takes_no_pen_press() {
    let mut d = Driver::demo();
    d.heights(37);
    let (clip, keys) = d.audio_clip();
    let id = format!("timeline.clip.{clip}");
    let [x, y, w, h] = d.expect_rect(&format!("{id}.volume"));
    let line = (x + w / 2.0, y + h / 2.0);
    let lane_top = d.expect_rect(&id)[1];
    d.ok("ui.set", json!({"tool": "pen"}));
    d.heights(36);
    let top = d.expect_rect(&id)[1];
    let at = (line.0, line.1 - lane_top + top);
    d.ok("ui.click", json!({"x": at.0, "y": at.1}));
    d.frames(3);
    assert_eq!(d.audio_clip().1, keys, "no keyframe on a small track");
    d.heights(37);
    d.ok("ui.click", json!({"x": line.0, "y": line.1}));
    d.frames(3);
    assert_eq!(d.audio_clip().1, keys + 1, "the premise: the same press on the taller track adds one");
}

/// The corner triangles and the duplicate-frame stripes painted in `body`.
fn marks(d: &Driver, body: egui::Rect) -> (usize, usize) {
    fn each(shape: &egui::Shape, body: egui::Rect, seen: &mut (usize, usize)) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| each(s, body, seen)),
            egui::Shape::Path(path) if path.closed && path.points.len() == 3 => {
                let corner = [body.left_top(), body.right_top()];
                seen.0 += usize::from(path.points.iter().any(|p| corner.iter().any(|c| c.distance(*p) < 1.5)));
            }
            egui::Shape::Rect(r) if r.fill.a() > 0 => {
                let stripe = (r.rect.bottom() - body.bottom()).abs() < 0.6 && r.rect.height() < 4.0 && r.rect.width() > 8.0;
                seen.1 += usize::from(stripe && body.expand(1.0).contains_rect(r.rect));
            }
            _ => {}
        }
    }
    let mut seen = (0, 0);
    d.harness.output().shapes.iter().for_each(|s| each(&s.shape, body, &mut seen));
    seen
}

/// A clip that reaches its media's ends and repeats another's frames: its corner triangles and duplicate stripe are
/// left out on a small track and there one point higher.
#[test]
fn a_small_track_paints_no_triangle_and_no_duplicate_stripe() {
    let mut d = Driver::demo();
    // one piece of media placed whole, twice: it starts on the media's first frame and repeats every frame
    let (item, end, frame) = {
        let seq = d.harness.state().session.active_sequence().unwrap();
        (seq.video_tracks[0].items[0].item.0, seq.duration().0, seq.settings.frame_rate.frame_duration().0)
    };
    d.exec("timeline.place", json!({"item": item, "track": "V1", "time": end, "sourceIn": 0, "duration": 100 * frame}));
    d.exec("timeline.place", json!({"item": item, "track": "V1", "time": end + 100 * frame, "sourceIn": 0, "duration": 100 * frame}));
    let seq = d.harness.state().session.active_sequence().unwrap();
    let clip = seq.video_tracks[0].items.iter().find(|it| it.start.0 == end).expect("the placed clip").id.0;
    d.exec("sequence.showDuplicateFrameMarkers", json!({"on": true}));
    d.ok("ui.set", json!({"timeline": {"pps": 4.0, "scroll": 0.0, "thumbnails": "head"}}));
    let body = |d: &mut Driver| {
        d.frames(3);
        let [x, y, w, h] = d.expect_rect(&format!("timeline.clip.{clip}")).map(|v| v as f32);
        egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    };
    d.heights(37);
    let tall = body(&mut d);
    d.wait_until("the duplicate stripe", |d| marks(d, tall).1 > 0);
    assert!(marks(&d, tall).0 > 0, "premise: a corner triangle at 37 points");
    d.heights(36);
    let small = body(&mut d);
    assert_eq!(marks(&d, small), (0, 0));
}

/// The shade of a nest's empty part, which runs past its contents, is left out on a small track with the other marks.
#[test]
fn a_small_track_paints_no_empty_part_of_a_nest() {
    let mut d = Driver::demo();
    let seq = d.exec("sequence.inspect", json!({}));
    let outer = d.harness.state().session.state.active_sequence.expect("sequence").0;
    let first = seq["video"][0]["items"][0]["clip"].as_u64().expect("a video clip");
    d.exec("timeline.select", json!({"clips": [first]}));
    let inner = d.exec("clip.nest", json!({"name": "Inner"}))["sequence"].as_u64().expect("the nest's sequence");
    d.exec("sequence.open", json!({"item": inner}));
    let (clip, rate) = {
        let seq = d.harness.state().session.active_sequence().unwrap();
        let it = seq.video_tracks.iter().flat_map(|t| &t.items).next().expect("the nested clip");
        (it.id.0, it.duration.0 / seq.settings.frame_rate.frame_duration().0)
    };
    d.exec("timeline.trim", json!({"clip": clip, "edge": "out", "mode": "regular", "deltaFrames": -(rate / 2)}));
    d.exec("sequence.open", json!({"item": outer}));
    let nest = {
        let project = &d.harness.state().session.project;
        let seq = d.harness.state().session.active_sequence().unwrap();
        seq.video_tracks.iter().flat_map(|t| &t.items).find(|it| project.nest_overhang(it).is_some()).expect("a nest past its contents").id.0
    };
    d.ok("ui.set", json!({"timeline": {"pps": 40.0, "scroll": 0.0}}));
    let mut shaded = |height: u32| {
        d.heights(height);
        let [x, y, w, h] = d.expect_rect(&format!("timeline.clip.{nest}")).map(|v| v as f32);
        let body = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h)).expand(1.0);
        shades(&d, body)
    };
    assert!(shaded(37) > 0, "premise: the empty part is shaded at 37 points");
    assert_eq!(shaded(36), 0);
}

/// Zoomed out to the limit of Settings ▸ Timeline ▸ Hide Keyframes When Zoomed Out, a small track leaves its transitions'
/// bars out too, and a press where one stood is the clip's. A taller track keeps its transitions, and so does a small one
/// with that switch off.
#[test]
fn a_small_tracks_transition_bars_leave_when_zoomed_out() {
    let mut d = Driver::demo();
    let seq = d.exec("sequence.inspect", json!({}));
    let clip = |track: &str| seq[track][0]["items"][1]["clip"].as_u64().expect("a clip");
    let (video, audio) = (clip("video"), clip("audio"));
    d.exec("sequence.applyVideoTransition", json!({"effect": "Cross Dissolve", "clip": video, "edge": "in"}));
    d.exec("sequence.applyAudioTransition", json!({"effect": "Constant Power", "clip": audio, "edge": "in"}));
    let ids: Vec<u64> = {
        let seq = d.harness.state().session.active_sequence().unwrap();
        [&seq.video_tracks[0], &seq.audio_tracks[0]].map(|t| t.transitions.last().expect("the transition").id.0).to_vec()
    };
    let view = |d: &mut Driver, height: u32, pps: f64| -> Vec<Option<egui::Rect>> {
        d.ok("ui.set", json!({"timeline": {"pps": pps, "scroll": 0.0}}));
        d.heights(height);
        let rect = |id: &u64| d.element_rect(&format!("timeline.transition.{id}"));
        let rects: Vec<_> = ids.iter().map(rect).collect();
        rects.into_iter().map(|r| r.map(|[x, y, w, h]| egui::Rect::from_min_size(egui::pos2(x as f32, y as f32), egui::vec2(w as f32, h as f32)))).collect()
    };
    let shown = |rects: &[Option<egui::Rect>]| rects.iter().map(Option::is_some).collect::<Vec<_>>();
    let closer = view(&mut d, 36, 14.5);
    assert_eq!(shown(&closer), [true, true], "closer than the limit the bars stand");
    let bar = closer[0].expect("the video bar").center();
    assert_eq!(shown(&view(&mut d, 36, 14.0)), [false, false], "at the limit they are gone");
    d.harness.state_mut().session.state.transition_selection.clear();
    d.exec("timeline.select", json!({"clips": []}));
    crate::support::pointer_drag(&mut d, bar, bar, 1);
    let state = &d.harness.state().session.state;
    assert!(state.transition_selection.is_empty(), "nothing unseen is picked");
    assert!(!state.selection.is_empty(), "the press is the clip's");
    assert_eq!(shown(&view(&mut d, 37, 14.0)), [true, true], "a taller track keeps them");
    d.exec("prefs.set", json!({"key": "timeline.hideZoomedKeyframes", "value": false}));
    assert_eq!(shown(&view(&mut d, 36, 14.0)), [true, true], "the switch keeps them");
}

/// The empty-part shades painted in `body`.
fn shades(d: &Driver, body: egui::Rect) -> usize {
    fn each(shape: &egui::Shape, body: egui::Rect, seen: &mut usize) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| each(s, body, seen)),
            egui::Shape::Rect(r) if r.fill == egui::Color32::from_black_alpha(110) => *seen += usize::from(body.contains_rect(r.rect)),
            _ => {}
        }
    }
    let mut seen = 0;
    d.harness.output().shapes.iter().for_each(|s| each(&s.shape, body, &mut seen));
    seen
}

/// Pictures of small tracks and the first taller one, with a cross dissolve, a fade in and a fade out: written only with
/// `FILMCRAFT_UI_SHOTS=<dir>`, dark and light.
#[test]
fn small_track_pictures() {
    let Some(dir) = shots_dir() else { return };
    std::fs::create_dir_all(&dir).unwrap();
    let mut d = Driver::open(demo_session(), builder().with_size(egui::vec2(1600.0, 1100.0)).wgpu().with_pixels_per_point(2.0));
    d.frames(3);
    let seq = d.exec("sequence.inspect", json!({}));
    let clip = |track: &str, n: usize| seq[track][0]["items"][n]["clip"].as_u64().expect("a clip");
    for (at, edge) in [(1, "in"), (2, "out")] {
        d.exec("sequence.applyVideoTransition", json!({"effect": "Cross Dissolve", "clip": clip("video", at), "edge": edge}));
        d.exec("sequence.applyAudioTransition", json!({"effect": "Constant Power", "clip": clip("audio", at), "edge": edge}));
    }
    d.ok("ui.set", json!({"timeline": {"pps": 40.0, "scroll": 0.0}}));
    for height in [24, 36, 37] {
        d.heights(height);
        for theme in ["dark", "light"] {
            d.ok("ui.set", json!({"theme": theme}));
            for _ in 0..40 {
                d.frames(1);
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let [_, top, ..] = d.expect_rect(&format!("timeline.clip.{}", clip("video", 0))).map(|v| v as f32 * 2.0);
            let [x, y, _, h] = d.expect_rect(&format!("timeline.clip.{}", clip("audio", 0))).map(|v| v as f32 * 2.0);
            let image = d.harness.render().expect("wgpu render");
            let (left, top) = ((x - 40.0).max(0.0) as u32, (top - 20.0).max(0.0) as u32);
            let (width, height_px) = (1600, (y + h + 20.0) as u32 - top);
            let part = image::imageops::crop_imm(&image, left, top, width.min(image.width() - left), height_px.min(image.height() - top));
            part.to_image().save(dir.join(format!("small{height}-{theme}.png"))).unwrap();
        }
    }
}
