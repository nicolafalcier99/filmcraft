//! The boxes in a clip's top corners that count the keyframes its trim hides past each end: the Volume line's on an
//! audio clip, those of every property on a picture clip.
//!
//! With `FILMCRAFT_UI_SHOTS=<dir>` the tests also render the clips with wgpu, dark and light, and write PNGs there.

use crate::support::{Drive, Launch, builder, demo_session, driver, shots_dir};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use filmcraft_project::ClipId;
use serde_json::json;

driver!(Driver);

/// The pointer held and moved, a frame at a time.
impl Driver {
    fn send(&mut self, event: egui::Event) {
        self.harness.input_mut().events.push(event);
        self.frames(1);
    }

    fn button(&mut self, at: egui::Pos2, pressed: bool) {
        self.send(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
    }

    fn move_to(&mut self, at: egui::Pos2) {
        self.send(egui::Event::PointerMoved(at));
    }
}

/// The demo's first linked pair, the start of both and their length in frames.
struct Clips {
    video: u64,
    audio: u64,
    start: i64,
    frames: i64,
}

impl Driver {
    fn demo() -> (Self, Clips) {
        let b = builder().with_size(egui::vec2(1600.0, 1100.0));
        let b = if shots_dir().is_some() { b.wgpu().with_pixels_per_point(2.0) } else { b };
        let mut d = Driver::open(demo_session(), b);
        let seq = d.exec("sequence.inspect", json!({}));
        let video = &seq["video"][0]["items"][0];
        let audio = seq["audio"][0]["items"].as_array().unwrap().iter().find(|a| a["link"] == video["link"]).expect("linked audio");
        let (video, audio) = (video["clip"].as_u64().unwrap(), audio["clip"].as_u64().unwrap());
        d.frames(3);
        let (it, rate) = {
            let seq = d.harness.state().session.active_sequence().unwrap();
            (seq.find_item(ClipId(audio)).unwrap().1.clone(), seq.settings.frame_rate)
        };
        let clips = Clips { video, audio, start: it.start.0, frames: it.duration.0 / rate.frame_duration().0 };
        d.ok("ui.set", json!({"timeline": {"audioTrackHeight": 65, "videoTrackHeight": 65}}));
        d.frames(3);
        (d, clips)
    }

    /// A keyframe of `effect`'s `param` on `clip` at `share` of the clips as they were.
    fn key(&mut self, clips: &Clips, (clip, effect, param): (u64, &str, &str), share: f64, value: serde_json::Value) {
        let rate = self.harness.state().session.active_sequence().unwrap().settings.frame_rate;
        let time = clips.start + (clips.frames as f64 * share) as i64 * rate.frame_duration().0;
        self.exec("effects.addKeyframe", json!({"clip": clip, "effect": effect, "param": param, "time": time, "value": value}));
    }

    fn volume_key(&mut self, clips: &Clips, share: f64) {
        self.key(clips, (clips.audio, "volume", "level"), share, json!(-12.0 + share * 8.0));
    }

    fn opacity_key(&mut self, clips: &Clips, share: f64) {
        self.key(clips, (clips.video, "opacity", "opacity"), share, json!(40.0 + share * 50.0));
    }

    /// Moves the `edge` of the linked pair by `share` of the clips as they were (positive: later).
    fn trim(&mut self, clips: &Clips, edge: &str, share: f64) {
        let frames = (clips.frames as f64 * share) as i64;
        self.exec("timeline.trim", json!({"clip": clips.audio, "edge": edge, "mode": "regular", "deltaFrames": frames}));
        self.frames(3);
    }

    /// What the clips that hide something say, sorted.
    fn hidden(&mut self) -> Vec<String> {
        self.frames(2);
        let says = egui_kittest::kittest::by().predicate(|node| node.description().is_some_and(|text| text.contains("Keyframes hidden")));
        let mut said: Vec<String> = self.harness.query_all(says).filter_map(|node| node.accesskit_node().description().map(|text| text.to_string())).collect();
        said.sort();
        said
    }

    /// What `clip` says about the keyframes it hides, empty when nothing.
    fn said_by(&mut self, clip: u64) -> String {
        self.frames(2);
        let [x, y, w, h] = self.expect_rect(&format!("timeline.clip.{clip}")).map(|v| v as f32);
        let body = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
        let says = egui_kittest::kittest::by().predicate(|node| node.description().is_some_and(|text| text.contains("Keyframes hidden")));
        let said: Vec<String> = self
            .harness
            .query_all(says)
            .filter(|node| body.expand(1.0).contains(node.rect().center()))
            .filter_map(|node| node.accesskit_node().description().map(|text| text.to_string()))
            .collect();
        said.join("; ")
    }

    /// The window round both clips, in the dark and the light theme.
    fn shots(&mut self, clips: &Clips, name: &str) {
        let Some(dir) = shots_dir() else { return };
        std::fs::create_dir_all(&dir).unwrap();
        for theme in ["dark", "light"] {
            self.ok("ui.set", json!({"theme": theme}));
            for _ in 0..40 {
                self.frames(1);
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let [x, top, w, _] = self.expect_rect(&format!("timeline.clip.{}", clips.video)).map(|v| v as f32 * 2.0);
            let [_, y, _, h] = self.expect_rect(&format!("timeline.clip.{}", clips.audio)).map(|v| v as f32 * 2.0);
            let image = self.harness.render().expect("wgpu render");
            let (left, top) = ((x - 40.0).max(0.0) as u32, (top - 20.0).max(0.0) as u32);
            let (width, height) = ((w + 200.0) as u32, (y + h + 20.0) as u32 - top);
            let part = image::imageops::crop_imm(&image, left, top, width.min(image.width() - left), height.min(image.height() - top));
            part.to_image().save(dir.join(format!("{name}-{theme}.png"))).unwrap();
        }
        self.ok("ui.set", json!({"theme": "dark"}));
    }

    /// Zooms so that the audio clip is `width` points wide, the sequence's start at the lane's.
    fn zoom(&mut self, clips: &Clips, width: f64) {
        self.frames(2);
        let now = self.expect_rect(&format!("timeline.clip.{}", clips.audio))[2];
        let pps = self.harness.state().ui.timeline.time.points_per_second * width / now;
        self.ok("ui.set", json!({"timeline": {"pps": pps, "scroll": 0.0}}));
        self.frames(3);
    }
}

fn said(before: u32, after: u32) -> String {
    let parts = [(before, "before the start"), (after, "after the end")];
    let parts: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, at)| format!("Keyframes hidden {at}: {n}")).collect();
    parts.join(", ")
}

fn sorted(mut said: Vec<String>) -> Vec<String> {
    said.sort();
    said
}

/// Trimming keyframes off either end of a clip says how many each end hides, on that clip alone: the Volume keys on
/// the audio clip, the Opacity and Position keys on the picture clip. Putting the ends back takes it away, and a cut
/// shares the keys between its two sides.
#[test]
fn trimmed_off_keyframes_are_counted_at_their_own_end() {
    let (mut d, clips) = Driver::demo();
    for share in [0.3, 0.45, 0.8, 0.9] {
        d.volume_key(&clips, share);
    }
    d.volume_key(&clips, 0.05);
    for share in [0.05, 0.3, 0.8, 0.9] {
        d.opacity_key(&clips, share);
    }
    d.key(&clips, (clips.video, "motion", "position"), 0.85, json!([900.0, 500.0]));
    assert_eq!(d.hidden(), Vec::<String>::new(), "every key is on its clip");

    d.trim(&clips, "out", -0.25);
    assert_eq!(d.hidden(), sorted(vec![said(0, 2), said(0, 3)]));
    assert_eq!((d.said_by(clips.audio), d.said_by(clips.video)), (said(0, 2), said(0, 3)));
    // an audio clip counts the keys of its Volume line and no other effect's
    d.key(&clips, (clips.audio, "panner", "balance"), 0.95, json!(10.0));
    assert_eq!(d.said_by(clips.audio), said(0, 2), "another effect's trimmed-off key adds nothing");
    d.zoom(&clips, 330.0);
    d.shots(&clips, "right");

    d.trim(&clips, "in", 0.1);
    assert_eq!(d.hidden(), sorted(vec![said(1, 2), said(1, 3)]));
    d.zoom(&clips, 330.0);
    d.shots(&clips, "both");

    for i in 0..10 {
        d.volume_key(&clips, 0.815 + f64::from(i) * 0.009);
    }
    assert_eq!(d.hidden(), sorted(vec![said(1, 12), said(1, 3)]));
    d.shots(&clips, "plus9-fx");
    d.zoom(&clips, 110.0);
    d.shots(&clips, "short");
    d.zoom(&clips, 20.0);
    d.shots(&clips, "narrow");

    d.zoom(&clips, 330.0);

    d.trim(&clips, "in", -0.1);
    d.trim(&clips, "out", 0.25);
    assert_eq!(d.hidden(), Vec::<String>::new(), "the ends are back");

    let rate = d.harness.state().session.active_sequence().unwrap().settings.frame_rate;
    let at = clips.start + clips.frames * 6 / 10 * rate.frame_duration().0;
    d.exec("playhead.set", json!({"time": at}));
    d.exec("sequence.addEdit", json!({}));
    d.zoom(&clips, 200.0);
    let right = |d: &mut Driver, left: u64, track: &str| {
        let seq = d.exec("sequence.inspect", json!({}));
        let items = seq[track][0]["items"].as_array().unwrap();
        let n = items.iter().position(|c| c["clip"] == left).expect("the left half");
        items[n + 1]["clip"].as_u64().expect("the right half")
    };
    let (audio, video) = (right(&mut d, clips.audio, "audio"), right(&mut d, clips.video, "video"));
    let halves = [clips.audio, audio, clips.video, video].map(|clip| d.said_by(clip));
    assert_eq!(halves, [said(0, 12), said(3, 0), said(0, 3), said(2, 0)], "the cut shares the keys out");
    d.shots(&clips, "cut");
}

/// While an edge or a Slip drag is held, the picture clip counts what the release would hide.
#[test]
fn a_held_drag_counts_what_its_release_would_hide() {
    let (mut d, clips) = Driver::demo();
    // head and tail media to slip into
    d.trim(&clips, "in", 0.2);
    d.trim(&clips, "out", -0.2);
    d.opacity_key(&clips, 0.3);
    d.ok("ui.set", json!({"snapping": false}));
    d.zoom(&clips, 330.0);
    assert_eq!(d.hidden(), Vec::<String>::new());
    let [x, y, w, h] = d.expect_rect(&format!("timeline.clip.{}", clips.video)).map(|v| v as f32);

    // the Out edge, held well before the key
    let edge = egui::pos2(x + w - 2.0, y + h - 4.0);
    d.move_to(edge);
    d.button(edge, true);
    d.move_to(edge - egui::vec2(20.0, 0.0));
    d.move_to(edge - egui::vec2(w * 0.9, 0.0));
    assert_eq!(d.hidden(), vec![said(0, 1)], "during the trim");
    d.move_to(edge);
    d.button(edge, false);
    assert_eq!(d.hidden(), Vec::<String>::new());

    // a Slip to later media moves the key off the start
    d.ok("ui.set", json!({"tool": "slip"}));
    let middle = egui::pos2(x + w / 2.0, y + h - 4.0);
    d.move_to(middle);
    d.button(middle, true);
    d.move_to(middle - egui::vec2(8.0, 0.0));
    d.move_to(middle - egui::vec2(w * 0.5, 0.0));
    assert!(d.harness.state().tl.preview.slip().is_some(), "the slip drag runs");
    assert!(d.hidden().contains(&said(1, 0)), "during the slip: {:?}", d.hidden());
}
