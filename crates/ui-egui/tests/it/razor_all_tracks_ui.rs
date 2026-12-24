//! The Razor with its every-track key (Shift by default) held: one line across every track of the
//! Timeline, and a click cuts them all there. The real `FilmcraftApp` with the demo project.

use crate::support::{Drive, Launch, driver};
use egui::{Modifiers, Pos2, Rect, pos2};
use filmcraft_project::Sequence;
use filmcraft_time::Tick;
use serde_json::json;

driver!(Driver);

impl Driver {
    fn push(&mut self, event: egui::Event) {
        self.harness.input_mut().events.push(event);
    }

    /// Holds `mods` without moving the pointer.
    fn hold(&mut self, mods: Modifiers) {
        self.push(egui::Event::ModifiersChanged(mods));
        self.frames(3);
    }

    fn hover_at(&mut self, at: Pos2) {
        self.push(egui::Event::PointerMoved(at));
        self.frames(3);
    }

    fn click_at(&mut self, at: Pos2, mods: Modifiers) {
        self.hold(mods);
        self.hover_at(at);
        for pressed in [true, false] {
            self.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: mods });
            self.frames(1);
        }
        self.frames(2);
        self.hold(Modifiers::NONE);
    }

    fn rect(&mut self, id: &str) -> Rect {
        let [x, y, w, h] = self.expect_rect(id).map(|v| v as f32);
        Rect::from_min_size(pos2(x, y), egui::vec2(w, h))
    }

    fn seq(&self) -> Sequence {
        self.harness.state().session.active_sequence().expect("sequence").clone()
    }

    /// Items or captions of each track, by name.
    fn counts(&self) -> Vec<(String, usize)> {
        let seq = self.seq();
        let captions = seq.caption_tracks.iter().map(|t| ("C".to_string(), t.captions.len()));
        captions.chain(seq.video_tracks.iter().chain(&seq.audio_tracks).map(|t| (t.name.clone(), t.items.len()))).collect()
    }

    /// The counts a cut of every unlocked track at `t` leaves.
    fn cut_counts(&self, t: Tick) -> Vec<(String, usize)> {
        let seq = self.seq();
        let captions = seq.caption_tracks.iter().map(|c| {
            let cut = !c.locked && c.captions.iter().any(|c| c.start < t && t < c.end());
            ("C".to_string(), c.captions.len() + usize::from(cut))
        });
        let tracks = seq.video_tracks.iter().chain(&seq.audio_tracks).map(|tr| {
            let cut = !tr.locked && tr.items.iter().any(|i| i.start < t && t < i.end());
            (tr.name.clone(), tr.items.len() + usize::from(cut))
        });
        captions.chain(tracks).collect()
    }

    /// A time in the middle of the first V1 clip, on a frame, and its x in the Timeline.
    fn middle_of_first_clip(&mut self) -> (Tick, f32) {
        let seq = self.seq();
        let clip = seq.video_tracks[0].items.first().expect("a clip on V1").clone();
        let rect = self.rect(&format!("timeline.clip.{}", clip.id.0));
        let t = seq.settings.frame_rate.snap_nearest(Tick(clip.start.0 + (clip.end().0 - clip.start.0) / 2));
        let x = rect.left() + rect.width() * ((t.0 - clip.start.0) as f32 / (clip.end().0 - clip.start.0) as f32);
        (t, x)
    }

    /// A point in the lane of a shown video track that has nothing at `t`.
    fn empty_lane(&mut self, t: Tick, x: f32) -> Pos2 {
        let seq = self.seq();
        let n = seq.video_tracks.iter().position(|tr| !tr.items.iter().any(|i| i.start <= t && t < i.end())).expect("an empty video track");
        let row = self.rect(&format!("timeline.track.V{}", n + 1));
        pos2(x, row.center().y)
    }

    /// Whether a painted upright line at `x` reaches from `top` to `bottom`.
    fn line_spans(&self, x: f32, top: f32, bottom: f32) -> bool {
        fn walk(shape: &egui::Shape, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
                other => out.push(other.visual_bounding_rect()),
            }
        }
        let mut rects = Vec::new();
        self.harness.output().shapes.iter().for_each(|c| walk(&c.shape, &mut rects));
        rects.iter().any(|r| r.width() <= 6.0 && (r.center().x - x).abs() <= 3.0 && r.top() <= top + 1.0 && r.bottom() >= bottom - 1.0)
    }

    /// The top of the highest shown track and the bottom of the lowest.
    fn tracks_span(&mut self) -> (f32, f32) {
        let ids: Vec<String> = self.ids("timeline.track.").into_iter().filter(|id| !id["timeline.track.".len()..].contains('.')).collect();
        let rects: Vec<Rect> = ids.iter().map(|id| self.rect(id)).collect();
        (rects.iter().map(Rect::top).fold(f32::MAX, f32::min), rects.iter().map(Rect::bottom).fold(f32::MIN, f32::max))
    }

    fn cursor_image(&self) -> Option<egui::CustomCursorImage> {
        self.harness.output().platform_output.cursor_image.clone()
    }

    fn lock(&mut self, track: &str, on: bool) {
        self.exec("timeline.setTrack", json!({"track": track, "locked": on}));
        self.frames(3);
    }
}

fn razor() -> (Driver, Tick, f32) {
    let mut d = Driver::demo_snap_off();
    let (t, _) = d.middle_of_first_clip();
    d.exec("captions.add", json!({"seconds": t.seconds() - 1.0, "durationSeconds": 2.0, "text": "across the cut"}));
    d.ok("ui.set", json!({"tool": "razor"}));
    d.frames(4);
    let (t, x) = d.middle_of_first_clip();
    (d, t, x)
}

/// With Shift held, a click in empty lane space cuts every unlocked track there, captions too, in
/// one undo step. Without Shift that place does nothing.
#[test]
fn shift_click_on_empty_lane_space_cuts_every_track_in_one_step() {
    let (mut d, t, x) = razor();
    let at = d.empty_lane(t, x);
    let before = d.counts();
    d.click_at(at, Modifiers::NONE);
    assert_eq!(d.counts(), before, "without Shift an empty place does nothing");
    let want = d.cut_counts(t);
    assert!(want.iter().zip(&before).filter(|(a, b)| a != b).count() >= 3, "a caption, a video and an audio track lie at {t:?}: {want:?}");
    d.click_at(at, Modifiers::SHIFT);
    assert_eq!(d.counts(), want, "every unlocked track is cut at the pointer");
    d.exec("edit.undo", json!({}));
    assert_eq!(d.counts(), before, "one undo takes the whole cut back");
}

/// A locked track's clip: Shift cuts the other tracks through it and leaves it whole; without
/// Shift the click does nothing and the pointer is the blade alone, as over empty space.
#[test]
fn shift_click_on_a_locked_clip_cuts_the_other_tracks() {
    let (mut d, t, x) = razor();
    d.lock("V1", true);
    let at = pos2(x, d.rect("timeline.track.V1").center().y);
    let before = d.counts();
    let empty = d.empty_lane(t, x);
    d.hover_at(empty);
    let blade = d.cursor_image().expect("the razor over empty space");
    d.hover_at(at);
    assert_eq!(d.cursor_image().map(|i| i.rgba), Some(blade.rgba), "no line on the razor over a locked clip");
    d.click_at(at, Modifiers::NONE);
    assert_eq!(d.counts(), before);
    let want = d.cut_counts(t);
    d.click_at(at, Modifiers::SHIFT);
    assert_eq!(d.counts(), want);
}

/// Where no track has anything to cut, a Shift click leaves no undo step and no message.
#[test]
fn shift_click_with_nothing_to_cut_is_no_step() {
    let (mut d, _, _) = razor();
    let seq = d.seq();
    let end = seq.duration();
    let lane = d.rect("timeline.track.V1");
    let tracks = d.rect("timeline.tracks");
    let at = pos2(tracks.right() - 40.0, lane.center().y);
    // zoomed to fit, the sequence ends short of the lane's right side
    assert!(d.seq().video_tracks[0].items.iter().all(|i| i.end() <= end));
    let before = d.counts();
    d.exec("captions.add", json!({"seconds": 0.0, "durationSeconds": 0.5, "text": "last step"}));
    d.frames(3);
    d.app().ui.status.clear();
    d.click_at(at, Modifiers::SHIFT);
    assert_eq!(d.app().ui.status, "", "no message");
    d.exec("edit.undo", json!({}));
    assert_eq!(d.counts(), before, "undo takes back the step before the click, so the click made none");
}

/// The line and the pointer follow the key without the mouse moving: held, one line runs across
/// every track; released, it goes back to the clip under the pointer. The pointer is the blade alone
/// all the while: only the Timeline draws the line.
#[test]
fn the_line_crosses_every_track_only_while_shift_is_held() {
    let (mut d, _, x) = razor();
    let row = d.rect("timeline.track.V1");
    d.hover_at(pos2(x, row.center().y));
    let (top, bottom) = d.tracks_span();
    assert!(d.line_spans(x, row.top(), row.bottom()), "the line on the clip under the pointer");
    assert!(!d.line_spans(x, top, bottom), "and on that track only");
    let razor = d.cursor_image().expect("the razor pointer over a clip");
    d.hold(Modifiers::SHIFT);
    assert!(d.line_spans(x, top, bottom), "Shift: one line across every track");
    assert_eq!(d.cursor_image().map(|i| i.rgba), Some(razor.rgba.clone()), "the same pointer");
    d.hold(Modifiers::NONE);
    assert!(!d.line_spans(x, top, bottom), "released: the one clip again");
    assert!(d.line_spans(x, row.top(), row.bottom()));
    // over empty lane space the line needs the key
    let (t, _) = d.middle_of_first_clip();
    let empty = d.empty_lane(t, x);
    d.hover_at(empty);
    let blade = d.cursor_image().expect("the razor over empty space");
    assert_eq!(blade.rgba, razor.rgba, "the blade has no line of its own, over a clip either");
    d.hold(Modifiers::SHIFT);
    assert_eq!(d.cursor_image().map(|i| i.rgba), Some(razor.rgba), "the same with the key, where a press cuts");
    assert!(d.line_spans(x, top, bottom));
    // past the last clip there is nothing to cut on any track
    let end = pos2(d.rect("timeline.tracks").right() - 40.0, empty.y);
    d.hover_at(end);
    assert_eq!(d.cursor_image().map(|i| i.rgba), Some(blade.rgba), "the blade alone, also with the key");
    assert!(!d.line_spans(end.x, top, bottom));
}
