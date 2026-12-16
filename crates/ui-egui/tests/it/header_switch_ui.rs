//! The track header switches under a real pointer press, plain and with a modifier held.

use serde_json::{Value, json};

use crate::support::{Drive, Launch, builder, demo_session};

crate::support::driver!(Driver);

impl Driver {
    /// Presses the switch `id` where it is drawn: on the upper of the header's two lines.
    fn press_switch(&mut self, id: &str, modifiers: Value) {
        let [x, y, w, h] = self.expect_rect(id);
        self.ok("ui.click", json!({"x": x + w / 2.0, "y": y + h * 0.3, "modifiers": modifiers}));
        self.frames(4);
    }

    /// How many steps Undo can take back.
    fn undo_len(&mut self) -> usize {
        self.exec("history.list", json!({}))["undo"].as_array().unwrap().len()
    }

    /// The switch `key` of every track of the list `tracks`, as ones and noughts.
    fn states(&mut self, tracks: &str, key: &str) -> String {
        let shown = self.app().session.execute("sequence.inspect", json!({})).unwrap();
        let shown = shown.get("sequence").unwrap_or(&shown);
        let list = shown.get(tracks).or_else(|| shown.get(format!("{tracks}Tracks"))).unwrap().as_array().unwrap();
        list.iter().map(|track| if track[key] == true { '1' } else { '0' }).collect()
    }
}

#[test]
fn a_click_on_an_eye_or_mute_toggles_it_and_shift_and_alt_reach_the_other_tracks() {
    let mut d = Driver::open(demo_session(), builder());
    d.frames(5);
    let eyes = |d: &mut Driver| d.states("video", "enabled");
    let mutes = |d: &mut Driver| d.states("audio", "muted");
    let (on, off) = (eyes(&mut d), mutes(&mut d));
    assert!(on.chars().all(|c| c == '1') && off.chars().all(|c| c == '0'), "premise: {on} {off}");

    d.press_switch("timeline.track.V1.enabled", json!({}));
    assert!(eyes(&mut d).starts_with('0'), "{}", eyes(&mut d));
    d.press_switch("timeline.track.V1.enabled", json!({}));
    assert_eq!(eyes(&mut d), on);

    d.press_switch("timeline.track.V1.enabled", json!({"shift": true}));
    assert!(eyes(&mut d).chars().all(|c| c == '0'), "Shift: every video track, {}", eyes(&mut d));
    d.press_switch("timeline.track.V1.enabled", json!({"shift": true}));
    assert_eq!(eyes(&mut d), on);

    d.press_switch("timeline.track.V2.enabled", json!({"alt": true}));
    let only = eyes(&mut d);
    assert_eq!(only.matches('1').count(), 1, "Alt: only the clicked track, {only}");
    assert_eq!(only.chars().nth(1), Some('1'), "{only}");
    d.press_switch("timeline.track.V2.enabled", json!({"alt": true}));
    assert_eq!(eyes(&mut d), on);

    d.press_switch("timeline.track.A2.muted", json!({"alt": true}));
    let heard = mutes(&mut d);
    assert_eq!(heard.matches('0').count(), 1, "Alt: only the clicked track is heard, {heard}");
    assert_eq!(heard.chars().nth(1), Some('0'), "{heard}");
    d.press_switch("timeline.track.A2.muted", json!({"alt": true}));
    assert_eq!(mutes(&mut d), off);

    // a track muted on purpose is muted again after the second Alt click
    d.press_switch("timeline.track.A1.muted", json!({}));
    let one_muted = mutes(&mut d);
    assert!(one_muted.starts_with("10"), "{one_muted}");
    d.press_switch("timeline.track.A2.muted", json!({"alt": true}));
    assert_eq!(mutes(&mut d).matches('0').count(), 1);
    d.press_switch("timeline.track.A2.muted", json!({"alt": true}));
    assert_eq!(mutes(&mut d), one_muted);
}

/// Shift on a track's lock or on its source button (track targeting) reaches every track of its kind and no other.
#[test]
fn shift_on_a_lock_or_a_source_button_reaches_every_track_of_its_kind() {
    let mut d = Driver::open(demo_session(), builder());
    d.frames(5);
    let shift = || json!({"shift": true});
    let locks = |d: &mut Driver| (d.states("video", "locked"), d.states("audio", "locked"));
    // how many video and audio tracks are targeted
    let targets = |d: &mut Driver| {
        let targeted = d.app().session.targeting().targeted;
        let seq = d.app().session.active_sequence().unwrap();
        let of = |tracks: Vec<_>| tracks.iter().filter(|id| targeted.contains(id)).count();
        (of(seq.video_tracks.iter().map(|t| t.id).collect()), of(seq.audio_tracks.iter().map(|t| t.id).collect()))
    };
    let seq = d.app().session.active_sequence().unwrap();
    let (video, audio) = (seq.video_tracks.len(), seq.audio_tracks.len());
    assert!(video > 1 && audio > 1, "premise: {video} {audio}");

    for (track, kind) in [("V1", 0), ("A1", 1)] {
        let unlocked = locks(&mut d);
        d.press_switch(&format!("timeline.track.{track}.locked"), shift());
        let (v, a) = locks(&mut d);
        let (all, other) = if kind == 0 { (v, a == unlocked.1) } else { (a, v == unlocked.0) };
        assert!(all.chars().all(|c| c == '1') && other, "{track}: {all}");
        d.press_switch(&format!("timeline.track.{track}.locked"), shift());
        assert_eq!(locks(&mut d), unlocked);

        let before = targets(&mut d);
        d.press_switch(&format!("timeline.track.{track}.target"), shift());
        let first = targets(&mut d);
        d.press_switch(&format!("timeline.track.{track}.target"), shift());
        let second = targets(&mut d);
        let (reached, kept, every) =
            if kind == 0 { ([first.0, second.0], [first.1, second.1], video) } else { ([first.1, second.1], [first.0, second.0], audio) };
        assert!(reached == [0, every] || reached == [every, 0], "{track}: all off then all on, or the other way: {reached:?}");
        assert_eq!(kept, [if kind == 0 { before.1 } else { before.0 }; 2], "{track}: the other kind keeps its own");
    }
}

/// Cmd-click on one track's switch and then on another's sets both and every track between them to what the first
/// Cmd-click set, as one undo step; the next Cmd-click starts a new range, and a click without Cmd forgets the first
/// track (Nick, 2026-12-16).
#[test]
fn cmd_on_two_switches_sets_them_and_every_track_between() {
    // tall enough that the third audio track's header is in view
    let mut d = Driver::open(demo_session(), builder().with_size(egui::vec2(1600.0, 1400.0)));
    d.frames(5);
    let cmd = || json!({"command": true});
    let mutes = |d: &mut Driver| d.states("audio", "muted");
    let eyes = |d: &mut Driver| d.states("video", "enabled");
    assert_eq!(mutes(&mut d), "000", "premise: three heard audio tracks");
    assert_eq!(eyes(&mut d), "111", "premise: three shown video tracks");

    d.press_switch("timeline.track.A1.muted", cmd());
    assert_eq!(mutes(&mut d), "100", "the first Cmd-click switches its own track");
    let undo = d.undo_len();
    d.press_switch("timeline.track.A3.muted", cmd());
    assert_eq!(mutes(&mut d), "111", "the second mutes the tracks from the first to it");
    assert_eq!(d.undo_len(), undo + 1, "the range is one undo step");

    // from the bottom up, and back to heard: the first Cmd-click's value is the range's
    d.press_switch("timeline.track.A3.muted", cmd());
    d.press_switch("timeline.track.A1.muted", cmd());
    assert_eq!(mutes(&mut d), "000");

    d.press_switch("timeline.track.V3.enabled", cmd());
    d.press_switch("timeline.track.V1.enabled", cmd());
    assert_eq!(eyes(&mut d), "000", "the eyes too");
    assert_eq!(mutes(&mut d), "000", "and no other kind of switch");

    // a click without Cmd in between: the next Cmd-click starts again
    d.press_switch("timeline.track.A1.muted", cmd());
    d.press_switch("timeline.track.A1.muted", json!({}));
    d.press_switch("timeline.track.A3.muted", cmd());
    assert_eq!(mutes(&mut d), "001", "{}", mutes(&mut d));
}

/// Undo brings back an earlier Alt click with what it kept: a second Alt click then restores the mutes from before
/// that click, not those of a later Alt click on the same track that was undone.
#[test]
fn after_undo_a_second_alt_click_restores_the_mutes_of_the_isolation_it_returned_to() {
    let mut d = Driver::open(demo_session(), builder());
    d.frames(5);
    d.press_switch("timeline.track.A1.muted", json!({}));
    let before = d.states("audio", "muted");
    assert!(before.starts_with("10"), "premise: A1 is muted: {before}");
    d.press_switch("timeline.track.A2.muted", json!({"alt": true}));
    let isolated = d.states("audio", "muted");
    d.press_switch("timeline.track.A2.muted", json!({"alt": true}));
    assert_eq!(d.states("audio", "muted"), before);
    // A1 heard, then a second isolation of A2 that keeps those mutes
    d.press_switch("timeline.track.A1.muted", json!({}));
    assert_ne!(d.states("audio", "muted"), before, "A1 is heard");
    d.press_switch("timeline.track.A2.muted", json!({"alt": true}));
    for _ in 0..3 {
        d.exec("edit.undo", json!({}));
    }
    d.frames(2);
    assert_eq!(d.states("audio", "muted"), isolated, "undo is back at the first isolation");
    d.press_switch("timeline.track.A2.muted", json!({"alt": true}));
    assert_eq!(d.states("audio", "muted"), before, "the mutes from before the first isolation come back");
}
