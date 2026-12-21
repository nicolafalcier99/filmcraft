//! The keys held on a Timeline clip do what Keyboard and Mouse Shortcuts sets (`mouse.*` preferences).

use crate::support::{Drive, Launch, driver};
use filmcraft_project::TrackItem;
use serde_json::json;

driver!(Driver);

impl Driver {
    /// The clips of the first picture and sound tracks, in time order.
    fn clips(&mut self) -> (Vec<TrackItem>, Vec<TrackItem>) {
        let q = self.harness.state().session.active_sequence().unwrap();
        (q.video_tracks[0].items.clone(), q.audio_tracks[0].items.clone())
    }

    /// Drags the start of `clip` 30 points to the right with Command held.
    fn command_drag_start(&mut self, clip: &TrackItem) {
        let r = self.expect_rect(&format!("timeline.clip.{}", clip.id.0));
        let (x, y) = (r[0] + 2.0, r[1] + r[3] * 0.5);
        self.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + 30.0, "y": y}, "steps": 10, "modifiers": {"command": true}}));
        self.frames(3);
    }

    /// Drags the end of `clip` 30 points to the left with Command held.
    fn command_drag_end(&mut self, clip: &TrackItem) {
        let r = self.expect_rect(&format!("timeline.clip.{}", clip.id.0));
        let (x, y) = (r[0] + r[2] - 2.0, r[1] + r[3] * 0.5);
        self.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x - 30.0, "y": y}, "steps": 10, "modifiers": {"command": true}}));
        self.frames(3);
    }
}

/// Command on a clip's start trims it in place: the start stays, the linked sound goes along and the clip before is left
/// alone. With the preference set back to a plain trim the same drag moves the start.
#[test]
fn command_on_a_clips_start_does_what_the_preference_says() {
    let mut d = Driver::demo();
    d.exec("file.newSequence", json!({"name": "Held keys", "video": 1, "audio": 1}));
    let session = &d.harness.state().session;
    let item = session.project.items.values().find(|i| i.has_video() && i.has_audio() && i.as_media().is_some()).unwrap().id;
    let rate = session.sequence_rate();
    for frame in [0, 72] {
        d.exec("timeline.place", json!({"item": item.0, "frame": frame, "sourceIn": rate.tick_of(48).0, "duration": rate.tick_of(48).0}));
    }
    d.ok("ui.set", json!({"timeline": {"pps": 40.0, "scroll": 0.0}}));
    d.frames(3);
    let (video, audio) = d.clips();

    d.command_drag_start(&video[1]);
    let (video_after, audio_after) = d.clips();
    for (was, now) in [(&video[1], &video_after[1]), (&audio[1], &audio_after[1])] {
        assert_eq!(now.start, was.start, "the start stays");
        assert!(now.duration < was.duration && now.source_in > was.source_in, "its beginning is gone: {now:?}");
    }
    assert_eq!(video_after[0], video[0]);

    d.exec("edit.undo", json!({}));
    d.exec("prefs.set", json!({"key": "mouse.end.cmd", "value": "same"}));
    d.frames(3);
    d.command_drag_start(&video[1]);
    assert!(d.clips().0[1].start > video[1].start, "a plain trim moves the start");
}

/// Command on a clip's end trims it in place too: the end stays, the start moves later, the linked sound goes along and
/// the clip before is left alone. With the preference set back to a plain trim the same drag moves the end.
#[test]
fn command_on_a_clips_end_keeps_the_end_where_it_is() {
    let mut d = Driver::demo();
    d.exec("file.newSequence", json!({"name": "Held keys", "video": 1, "audio": 1}));
    let session = &d.harness.state().session;
    let item = session.project.items.values().find(|i| i.has_video() && i.has_audio() && i.as_media().is_some()).unwrap().id;
    let rate = session.sequence_rate();
    for frame in [0, 72] {
        d.exec("timeline.place", json!({"item": item.0, "frame": frame, "sourceIn": rate.tick_of(48).0, "duration": rate.tick_of(48).0}));
    }
    d.ok("ui.set", json!({"timeline": {"pps": 40.0, "scroll": 0.0}}));
    d.frames(3);
    let (video, audio) = d.clips();

    d.command_drag_end(&video[1]);
    let (video_after, audio_after) = d.clips();
    for (was, now) in [(&video[1], &video_after[1]), (&audio[1], &audio_after[1])] {
        assert_eq!(now.end(), was.end(), "the end stays");
        assert!(now.start > was.start && now.duration < was.duration, "its tail is gone and the gap opens before it: {now:?}");
        assert_eq!(now.source_in, was.source_in, "the media at its start is the same");
    }
    assert_eq!(video_after[0], video[0]);

    d.exec("edit.undo", json!({}));
    d.exec("prefs.set", json!({"key": "mouse.end.cmd", "value": "same"}));
    d.frames(3);
    d.command_drag_end(&video[1]);
    let (video_plain, _) = d.clips();
    assert_eq!(video_plain[1].start, video[1].start, "a plain trim keeps the start");
    assert!(video_plain[1].end() < video[1].end(), "a plain trim moves the end");
}
