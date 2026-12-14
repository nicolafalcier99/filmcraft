//! Headless UI tests of the Timeline's sequence tabs: every sequence keeps its own zoom, scroll
//! and track heights; a right-click on a tab opens its menu; tabs are reordered by dragging; a
//! project reopens with its tabs. Premiere's behaviour was observed in Premiere Pro 26.5.2.

use crate::support::{Drive, Launch, builder, demo_session, driver, save_snapshot, with_snapshots};
use filmcraft_engine::project::ItemId;
use serde_json::json;

driver! {
    Driver;
    const CLICK_SETTLE: usize = 3;
}

impl Driver {
    fn new() -> Self {
        <Self as Launch>::open(demo_session(), with_snapshots(builder()))
    }
}

impl Driver {
    fn snapshot(&mut self, name: &str) {
        save_snapshot(self, 3, &format!("{name}.png"));
    }

    fn rect(&mut self, id: &str) -> Option<[f64; 4]> {
        self.element_rect(id)
    }

    fn has(&mut self, id: &str) -> bool {
        self.rect(id).is_some()
    }

    fn new_sequence(&mut self, name: &str) -> u64 {
        let id = self.exec("file.newSequence", json!({"name": name}))["sequence"].as_u64().unwrap();
        self.frames(3);
        id
    }

    fn open(&mut self) -> Vec<u64> {
        self.app().session.state.open_sequences.iter().map(|i| i.0).collect()
    }

    fn active(&mut self) -> u64 {
        self.app().session.state.active_sequence.unwrap().0
    }

    /// (zoom, scroll, video track height) the Timeline panel is showing.
    fn view(&mut self) -> (f64, filmcraft_time::Tick, f32) {
        let v = &self.app().ui.timeline;
        (v.time.points_per_second, v.time.start, v.video_track_h)
    }

    fn show(&mut self, seq: u64) {
        self.exec("sequence.open", json!({"item": seq}));
        self.frames(3);
    }
}

#[test]
fn each_sequence_tab_keeps_its_own_zoom_scroll_and_track_heights() {
    let mut d = Driver::new();
    let main = d.active();
    d.ok("ui.set", json!({"timeline": {"pps": 333.0, "scroll": 4.5, "videoTrackHeight": 96.0}}));
    d.frames(3);
    let left_main = d.view();
    // a sequence shown for the first time is fitted, at the track height last used
    let other = d.new_sequence("Other");
    let fitted = d.view();
    assert!(fitted.0 != left_main.0 && fitted.2 == left_main.2, "{fitted:?} against {left_main:?}");
    d.ok("ui.set", json!({"timeline": {"pps": 20.0, "scroll": 1.0, "videoTrackHeight": 30.0}}));
    d.frames(3);
    let left_other = d.view();
    assert!(left_other != left_main);
    // back and forth by clicking the tabs: each comes back as it was left
    d.click(&format!("timeline.tab.{main}"));
    assert_eq!(d.view(), left_main);
    d.click(&format!("timeline.tab.{other}"));
    assert_eq!(d.view(), left_other);
    // the session holds both (it is what a saved project keeps)
    let views = d.app().session.state.timeline_views.clone();
    assert_eq!((views[&ItemId(main)].pps, views[&ItemId(other)].pps), (left_main.0, left_other.0));
    // closing the shown tab shows the other one with its view
    d.click(&format!("timeline.tab.{other}.close"));
    assert_eq!((d.active(), d.view()), (main, left_main));
    // a view changed in the session (a command, the control channel) is taken over by the panel
    d.app().session.state.timeline_views.get_mut(&ItemId(main)).unwrap().pps = 55.0;
    d.frames(2);
    assert_eq!(d.view().0, 55.0);
}

#[test]
fn a_right_click_on_a_tab_shows_it_and_opens_its_menu() {
    let mut d = Driver::new();
    let main = d.active();
    let (b, c) = (d.new_sequence("B"), d.new_sequence("C"));
    assert_eq!((d.open(), d.active()), (vec![main, b, c], c));
    // Premiere: a right-click on a tab that is not shown shows it and opens the panel menu
    d.ok("ui.click", json!({"id": format!("timeline.tab.{b}"), "button": "right"}));
    d.frames(3);
    assert_eq!(d.active(), b);
    assert!(d.has("panel.menu.Timeline.close") && d.has("panel.menu.Timeline.closeOthers") && d.has("panel.menu.Timeline.revealSequence"));
    d.snapshot("timeline-tab-menu");
    d.click("panel.menu.Timeline.closeOthers");
    assert_eq!((d.open(), d.active()), (vec![b], b));
    assert!(!d.has("panel.menu.Timeline.closeOthers"), "the menu closes");
    // Close Panel from the menu closes the tab it was opened on
    d.show(main);
    d.ok("ui.click", json!({"id": format!("timeline.tab.{b}"), "button": "right"}));
    d.frames(3);
    d.click("panel.menu.Timeline.close");
    assert_eq!((d.open(), d.active()), (vec![main], main));
}

#[test]
fn a_tab_dragged_past_its_neighbours_changes_places_with_them() {
    let mut d = Driver::new();
    let main = d.active();
    let (b, c) = (d.new_sequence("B"), d.new_sequence("C"));
    // the last tab to the left end
    d.ok("ui.drag", json!({"from": {"id": format!("timeline.tab.{c}")}, "to": {"id": format!("timeline.tab.{main}"), "fx": 0.1}, "steps": 12}));
    d.frames(4);
    assert_eq!(d.open(), [c, main, b]);
    assert_eq!(d.active(), c, "the dragged tab is the one shown");
    // and one place to the right again
    d.ok("ui.drag", json!({"from": {"id": format!("timeline.tab.{c}")}, "to": {"id": format!("timeline.tab.{main}"), "fx": 0.9}, "steps": 12}));
    d.frames(4);
    assert_eq!(d.open(), [main, c, b]);
    assert_eq!(d.active(), c, "the dragged tab is the one shown");
    // the first tab past the last one goes to the end
    d.ok("ui.drag", json!({"from": {"id": format!("timeline.tab.{main}")}, "to": {"id": format!("timeline.tab.{b}"), "fx": 0.9}, "steps": 12}));
    d.frames(4);
    assert_eq!(d.open(), [c, b, main]);
    assert_eq!(d.active(), main, "the dragged tab is the one shown");
    // a click moves nothing
    d.click(&format!("timeline.tab.{b}"));
    assert_eq!((d.open(), d.active()), (vec![c, b, main], b));
}

#[test]
fn a_reopened_project_shows_its_tabs_as_they_were_left() {
    let dir = std::env::temp_dir().join(format!("filmcraft-tabs-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tabs.fcproj").to_string_lossy().to_string();

    let mut d = Driver::new();
    let main = d.active();
    d.ok("ui.set", json!({"timeline": {"pps": 250.0, "scroll": 2.0, "videoTrackHeight": 80.0}}));
    d.frames(3);
    let left_main = d.view();
    let other = d.new_sequence("Other");
    d.ok("ui.set", json!({"timeline": {"pps": 15.0, "scroll": 0.5}}));
    d.frames(3);
    let left_other = d.view();
    d.exec("sequence.moveTab", json!({"item": other, "index": 0}));
    d.exec("file.saveAs", json!({"path": path}));

    // another window of the app opens the file
    let mut e = Driver::new();
    e.ok("ui.set", json!({"timeline": {"pps": 77.0, "scroll": 9.0}}));
    e.frames(3);
    e.exec("file.open", json!({"path": path}));
    e.frames(3);
    assert_eq!((e.open(), e.active()), (vec![other, main], other));
    assert_eq!(e.view(), left_other);
    e.click(&format!("timeline.tab.{main}"));
    assert_eq!(e.view(), left_main);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Option and the wheel over the track headers change the height of the video tracks there, or of the audio tracks, and
/// leave the zoom alone; over the clips they zoom.
#[test]
fn option_and_the_wheel_over_the_headers_change_the_track_heights() {
    let mut d = Driver::new();
    let heights = |d: &mut Driver| {
        let tv = &d.app().ui.timeline;
        (tv.video_track_h, tv.audio_track_h, tv.time.points_per_second)
    };
    let header = |d: &mut Driver, track: &str| {
        let v = d.ok("ui.elements", json!({"prefix": format!("timeline.track.{track}.locked")}));
        let r: Vec<f64> = v[0]["rect"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    };
    let turn = |d: &mut Driver, (x, y): (f64, f64), dy: f64| {
        d.ok("ui.scroll", json!({"x": x, "y": y, "dy": dy, "modifiers": {"alt": true}}));
        d.frames(20);
        heights(d)
    };
    let before = heights(&mut d);
    let (v1, a1) = (header(&mut d, "V1"), header(&mut d, "A1"));
    let video = turn(&mut d, v1, 60.0);
    assert!(video.0 > before.0 + 5.0 && (video.1, video.2) == (before.1, before.2), "video tracks grow: {before:?} {video:?}");
    let a1 = if header(&mut d, "A1") == a1 { a1 } else { header(&mut d, "A1") };
    let audio = turn(&mut d, a1, -60.0);
    assert!(audio.1 < before.1 - 5.0 && (audio.0, audio.2) == (video.0, video.2), "audio tracks shrink: {video:?} {audio:?}");
    let small = turn(&mut d, a1, -5000.0);
    assert!(small.1 >= 20.0, "not past the least height: {small:?}");
    let zoomed = turn(&mut d, (v1.0 + 500.0, v1.1), 60.0);
    assert!(zoomed.2 > small.2 && (zoomed.0, zoomed.1) == (small.0, small.1), "over the clips it zooms: {small:?} {zoomed:?}");
}

/// With more tracks than the Timeline shows, Option and the wheel over one track's header leave that track under the
/// pointer, so it is not lost from sight as every track of its kind grows.
#[test]
fn the_track_under_the_pointer_stays_there_while_the_wheel_changes_the_heights() {
    let mut d = Driver::new();
    d.exec("sequence.addTracks", json!({"video": 8, "audio": 8}));
    d.frames(5);
    let header = |d: &mut Driver, track: &str| d.rect(&format!("timeline.track.{track}.locked"));
    for track in ["V3", "A3"] {
        let tv = &mut d.app().ui.timeline;
        (tv.video_track_h, tv.audio_track_h) = (30.0, 30.0);
        d.frames(10);
        let [x, y, w, h] = header(&mut d, track).expect("the track shows");
        let at = (x + w / 2.0, y + h / 2.0);
        for step in 1..=8 {
            d.ok("ui.scroll", json!({"x": at.0, "y": at.1, "dy": 25.0, "modifiers": {"alt": true}}));
            d.frames(12);
            let tv = &d.app().ui.timeline;
            let tall = f64::from(if track.starts_with('V') { tv.video_track_h } else { tv.audio_track_h });
            let [_, y, _, h] = header(&mut d, track).unwrap_or_else(|| panic!("{track} left the view at turn {step}, {tall} high"));
            assert!((y + h / 2.0 - at.1).abs() <= tall / 2.0, "{track} is at {y} after turn {step}, {tall} high, the pointer at {}", at.1);
        }
    }
}

/// A track's height is dragged at the edge of its header only: the same drag on the line between two tracks in the
/// clips' area, over a clip or beside the clips, changes no height (a drag there is for the clips).
#[test]
fn a_track_height_is_dragged_from_the_header_and_not_from_the_clips() {
    let mut d = Driver::new();
    d.frames(5);
    let [hx, hy, hw, hh] = d.rect("timeline.track.A1.locked").expect("A1's header shows");
    let [lx, _, lw, _] = d.rect("timeline.lanes").or_else(|| d.rect("panel.Timeline")).expect("the timeline shows");
    let heights = |d: &mut Driver| (d.app().ui.timeline.video_track_h, d.app().ui.timeline.audio_track_h);
    let before = heights(&mut d);
    let drag = |d: &mut Driver, x: f64, y: f64| {
        d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x, "y": y + 30.0}, "steps": 6}));
        d.frames(4);
    };
    // The line under A1 is where a drag at the header changes the height: found there first.
    let line = (0..=40).map(|down| hy + hh / 2.0 + f64::from(down)).find(|y| {
        drag(&mut d, hx + hw / 2.0, *y);
        let moved = heights(&mut d) != before;
        (d.app().ui.timeline.video_track_h, d.app().ui.timeline.audio_track_h) = before;
        d.frames(2);
        moved
    });
    let line = line.expect("a drag at the lower edge of A1's header changes the track height");
    for share in [0.3, 0.5, 0.7, 0.95] {
        let x = lx + lw * share;
        if x <= hx + hw {
            continue;
        }
        drag(&mut d, x, line);
        assert_eq!(heights(&mut d), before, "a drag on the line between the tracks at {share} of the timeline changes no track height");
    }
}
