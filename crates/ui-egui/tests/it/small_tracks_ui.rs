//! Small tracks: a track lower than 37 points shows its clips' colour and name and no more, and asks for none of the
//! pictures and waveforms it leaves out.

use crate::support::{Drive, Launch, builder, demo_session, driver};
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
