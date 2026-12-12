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
