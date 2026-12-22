//! The keyframe on the playhead's frame: the nearest one less than half a frame away, whichever side of it.
use crate::Session;
use filmcraft_project::{ClipId, TrackItem};
use filmcraft_time::{FrameRate, Tick};
use serde_json::{Value, json};

/// The demo's music clip, played at `speed`, backwards or not.
fn music(speed: f64, reverse: bool) -> (Session, ClipId, FrameRate) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let q = s.active_sequence().unwrap();
    let (clip, rate) = (q.audio_tracks.iter().flat_map(|t| &t.items).find(|it| it.name == "Ambient_Score.wav").unwrap().id, q.settings.frame_rate);
    s.edit_sequence("test speed", |q, _, _| {
        let it = q.find_item_mut(clip).unwrap().1;
        (it.speed, it.reverse) = (speed, reverse);
        Ok(())
    })
    .unwrap();
    (s, clip, rate)
}

fn item(s: &Session, clip: ClipId) -> &TrackItem {
    s.active_sequence().unwrap().find_item(clip).unwrap().1
}

fn keys(s: &Session, clip: ClipId) -> Vec<(Tick, f64)> {
    item(s, clip).effect("volume").unwrap().param("level").unwrap().keyframes.iter().map(|k| (k.time, k.value.as_f64().unwrap())).collect()
}

fn level(clip: ClipId, more: Value) -> Value {
    let mut v = json!({"clip": clip.0, "effect": "volume", "param": "level"});
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    v
}

const NEAR: Tick = Tick(filmcraft_time::TICKS_PER_SECOND / 250); // 4 ms

#[test]
fn the_key_beside_the_playheads_frame_is_the_one_the_button_and_the_value_change() {
    for (speed, reverse) in [(1.0, false), (1.0, true), (0.5, false), (2.0, false), (2.0, true), (0.5, true)] {
        for before in [true, false] {
            let (mut s, clip, rate) = music(speed, reverse);
            let frame = rate.tick_of(rate.frame_at(item(&s, clip).start) + 20);
            let at = if before { frame - NEAR } else { frame + NEAR };
            let case = format!("speed {speed} reverse {reverse} before {before}");
            let far = frame + rate.frame_duration();
            for (time, value) in [(at, -6.0), (far, -9.0)] {
                s.execute("effects.addKeyframe", level(clip, json!({"time": time.0, "value": value}))).unwrap();
            }
            let was = keys(&s, clip);
            s.execute("playhead.set", json!({"time": frame.0})).unwrap();
            s.execute("effects.setParam", level(clip, json!({"value": -20.0}))).unwrap();
            let changed: Vec<_> = keys(&s, clip).into_iter().zip(&was).filter(|(a, b)| a != *b).collect();
            assert_eq!(keys(&s, clip).len(), 2, "{case}: no key beside it");
            assert_eq!(changed.len(), 1, "{case}");
            assert_eq!((changed[0].0.0, changed[0].0.1, changed[0].1.1), (changed[0].1.0, -20.0, -6.0), "{case}: its time stays");
            // "keyframe" asks for a key here, and here is one
            s.execute("effects.setParam", level(clip, json!({"value": -21.0, "keyframe": true}))).unwrap();
            assert_eq!(keys(&s, clip).len(), 2, "{case}");
            let r = s.execute("effects.addKeyframe", level(clip, json!({}))).unwrap();
            assert_eq!(r, json!({"added": false, "mediaTime": changed[0].0.0.0}), "{case}: the button takes it away");
            assert_eq!(keys(&s, clip).len(), 1, "{case}: and the key a frame further stays");
            let r = s.execute("effects.addKeyframe", level(clip, json!({}))).unwrap();
            assert_eq!(r["added"], true, "{case}: with none on the frame it makes one");
        }
    }
}

#[test]
fn the_ends_of_a_clip_have_their_keys_on_its_first_and_last_frame() {
    let (mut s, clip, rate) = music(1.0, false);
    let it = item(&s, clip).clone();
    let (first, last) = (it.start, rate.snap(it.end() - Tick(1)));
    for (frame, at) in [(first, first + NEAR), (last, last - NEAR), (last, last + NEAR)] {
        s.execute("effects.addKeyframe", level(clip, json!({"time": at.0, "value": -6.0}))).unwrap();
        s.execute("playhead.set", json!({"time": frame.0})).unwrap();
        assert_eq!(s.execute("effects.addKeyframe", level(clip, json!({}))).unwrap()["added"], false, "{frame:?} {at:?}");
        assert!(keys(&s, clip).is_empty());
    }
    // past the middle of the last frame there is no later frame of the clip to belong to
    let late = last + Tick(rate.frame_duration().0 * 3 / 4);
    assert!(late < it.end(), "premise");
    s.execute("effects.addKeyframe", level(clip, json!({"time": late.0}))).unwrap();
    s.execute("playhead.set", json!({"time": last.0})).unwrap();
    assert_eq!(s.execute("effects.addKeyframe", level(clip, json!({}))).unwrap()["added"], false);
}

#[test]
fn of_two_keys_in_one_frame_the_nearest_counts_and_a_drag_stays_on_it() {
    let (mut s, clip, rate) = music(1.0, false);
    let frame = rate.tick_of(rate.frame_at(item(&s, clip).start) + 20);
    // the timeline puts them there on purpose: an explicit time is kept to the tick
    for (at, value) in [(frame - NEAR, -6.0), (frame + Tick(NEAR.0 / 2), -8.0)] {
        assert_eq!(s.execute("effects.addKeyframe", level(clip, json!({"time": at.0, "value": value}))).unwrap()["added"], true);
    }
    let was = keys(&s, clip);
    s.execute("playhead.set", json!({"time": frame.0})).unwrap();
    let undo = s.history.undo.len();
    for value in [-10.0, -15.0, -18.0] {
        s.execute("effects.setParam", level(clip, json!({"value": value, "merge": "drag"}))).unwrap();
    }
    assert_eq!(keys(&s, clip), [was[0], (was[1].0, -18.0)]);
    assert_eq!(s.history.undo.len(), undo + 1);
    // an explicit time between them makes a third
    s.execute("effects.setParam", level(clip, json!({"value": -3.0, "time": frame.0}))).unwrap();
    assert_eq!(keys(&s, clip).len(), 3);
}

#[test]
fn the_clip_mixers_fader_changes_the_key_beside_the_playheads_frame() {
    for before in [true, false] {
        for gesture in [true, false] {
            let (mut s, clip, rate) = music(1.0, false);
            let frame = rate.tick_of(rate.frame_at(item(&s, clip).start) + 20);
            let at = if before { frame - NEAR } else { frame + NEAR };
            let far = frame + rate.frame_duration();
            for (time, value) in [(at, -6.0), (far, -9.0)] {
                s.execute("effects.addKeyframe", level(clip, json!({"time": time.0, "value": value}))).unwrap();
            }
            let was = keys(&s, clip);
            s.execute("playhead.set", json!({"time": frame.0})).unwrap();
            let track = s.active_sequence().unwrap().audio_tracks.iter().find(|t| t.items.iter().any(|it| it.id == clip)).unwrap().id;
            if gesture {
                s.execute("clipMixer.touch", json!({"track": track.0, "lane": "volume", "value": -20.0, "time": frame.0})).unwrap();
                s.execute("clipMixer.release", json!({"track": track.0, "lane": "volume", "time": frame.0})).unwrap();
            } else {
                s.execute("clipMixer.set", level(clip, json!({"value": -20.0, "keyframe": true}))).unwrap();
            }
            assert_eq!(keys(&s, clip), [(was[0].0, -20.0), was[1]], "before {before} gesture {gesture}");
            if !gesture {
                // an explicit time is kept to the tick
                s.execute("clipMixer.set", level(clip, json!({"value": -3.0, "time": frame.0}))).unwrap();
                assert_eq!(keys(&s, clip).len(), 3, "before {before}");
            }
        }
    }
}
