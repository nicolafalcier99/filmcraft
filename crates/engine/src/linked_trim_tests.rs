//! Trimming and rate-stretching one side of a linked clip (#3300): `"linked": false` (Alt held
//! in the Timeline) edits only the given clip, while the default still edits its partners too.

use crate::Session;
use filmcraft_project::ClipId;
use filmcraft_time::Tick;
use serde_json::json;

fn linked_pair() -> (Session, ClipId, ClipId) {
    linked_pair_at(json!({"name": "Linked trim", "video": 1, "audio": 1}))
}

/// [`linked_pair`] in a sequence made with `settings`.
fn linked_pair_at(settings: serde_json::Value) -> (Session, ClipId, ClipId) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.execute("file.newSequence", settings).unwrap();
    let item = s.project.items.values().find(|i| i.has_video() && i.has_audio() && i.as_media().is_some()).unwrap().id;
    s.execute("timeline.place", json!({"item": item.0, "frame": 0, "duration": s.sequence_rate().tick_of(48).0})).unwrap();
    let q = s.active_sequence().unwrap();
    let (video, sound) = (q.video_tracks[0].items[0].id, q.audio_tracks[0].items[0].id);
    assert!(q.find_item(video).unwrap().1.link.is_some(), "the pair is linked");
    (s, video, sound)
}

fn state(s: &Session, id: ClipId) -> (Tick, Tick, Tick) {
    let (_, it) = s.active_sequence().unwrap().find_item(id).unwrap();
    (it.start, it.duration, it.source_in)
}

#[test]
fn unlinked_trim_leaves_the_partner_alone() {
    for mode in ["regular", "ripple"] {
        for edge in ["in", "out"] {
            let (mut s, video, sound) = linked_pair();
            let (before_v, before_a) = (state(&s, video), state(&s, sound));
            let delta = if edge == "in" { 10 } else { -10 };
            s.execute("timeline.trim", json!({"clip": video.0, "edge": edge, "mode": mode, "deltaFrames": delta, "linked": false})).unwrap();
            assert_eq!(state(&s, video).1, before_v.1 - s.sequence_rate().tick_of(10), "{mode} {edge}: the video is trimmed");
            assert_eq!(state(&s, sound), before_a, "{mode} {edge}: the linked audio keeps its range");
            assert!(s.state.linked_selection, "the global toggle stays on");

            // without the flag, the partner follows as before
            let (mut s, video, sound) = linked_pair();
            s.execute("timeline.trim", json!({"clip": video.0, "edge": edge, "mode": mode, "deltaFrames": delta})).unwrap();
            assert_eq!(state(&s, video).1, before_v.1 - s.sequence_rate().tick_of(10));
            assert_eq!(state(&s, sound).1, before_a.1 - s.sequence_rate().tick_of(10), "{mode} {edge}: the linked audio follows");
        }
    }
}

#[test]
fn unlinked_rate_stretch_leaves_the_partner_alone() {
    let (mut s, video, sound) = linked_pair();
    let (before_v, before_a) = (state(&s, video), state(&s, sound));
    s.execute("timeline.rateStretch", json!({"clip": video.0, "edge": "out", "deltaFrames": 12, "linked": false})).unwrap();
    assert_eq!(state(&s, video).1, before_v.1 + s.sequence_rate().tick_of(12));
    assert_eq!(state(&s, sound), before_a, "the linked audio keeps its range");

    let (mut s, video, sound) = linked_pair();
    s.execute("timeline.rateStretch", json!({"clip": video.0, "edge": "out", "deltaFrames": 12})).unwrap();
    assert_eq!(state(&s, video).1, before_v.1 + s.sequence_rate().tick_of(12));
    assert_eq!(state(&s, sound).1, before_a.1 + s.sequence_rate().tick_of(12), "the linked audio follows");
}

/// A rate stretch gives a linked picture and its sound one speed, also when the sound was trimmed apart (Alt) between
/// two frames so the two differ in length: the picture's edges stay on frames, each member keeps its media, and the
/// command answers the speed both took. A stretch asked between two frames on the sound moves the picture by whole
/// frames.
#[test]
fn rate_stretch_of_a_split_linked_pair_gives_one_speed_and_keeps_video_on_frames() {
    let media = |s: &Session, id: ClipId| {
        let (_, it) = s.active_sequence().unwrap().find_item(id).unwrap();
        it.source_out() - it.source_in
    };
    for edge in ["in", "out"] {
        for on_sound in [false, true] {
            let (mut s, video, sound) = linked_pair();
            let rate = s.sequence_rate();
            let between = Tick(rate.frame_duration().0 / 3);
            let cut = if edge == "in" { between } else { -between };
            s.execute("timeline.trim", json!({"clip": sound.0, "edge": edge, "mode": "regular", "delta": cut.0, "linked": false})).unwrap();
            let lengths = (state(&s, video).1, state(&s, sound).1);
            assert_ne!(lengths.0, lengths.1, "{edge}: the sound is now shorter than the picture");
            let before = (media(&s, video), media(&s, sound));
            // a whole-frame stretch from the picture, or one between two frames from the sound
            let (target, delta) = if on_sound { (sound, rate.tick_of(10) + Tick(1_000_000_000)) } else { (video, rate.tick_of(10)) };
            let r = s.execute("timeline.rateStretch", json!({"clip": target.0, "edge": edge, "delta": delta.0})).unwrap();
            let q = s.active_sequence().unwrap();
            let (v, a) = (q.find_item(video).unwrap().1, q.find_item(sound).unwrap().1);
            let what = format!("{edge} edge from the {}", if on_sound { "sound" } else { "picture" });
            assert_ne!(v.duration, lengths.0, "{what}: the picture is stretched");
            assert_ne!(a.duration, lengths.1, "{what}: the sound is stretched");
            assert!((v.speed - a.speed).abs() < 1e-12, "{what}: one speed for the pair: picture {} sound {}", v.speed, a.speed);
            assert!((r["speed"].as_f64().unwrap() - v.speed).abs() < 1e-12, "{what}: the command answers the pair's speed");
            assert_eq!((rate.snap(v.start), rate.snap(v.end())), (v.start, v.end()), "{what}: the picture stays on frames");
            for (name, it, src) in [("picture", v, before.0), ("sound", a, before.1)] {
                let used = it.duration.0 as f64 * it.speed;
                assert!((used - src.0 as f64).abs() <= 1.0, "{what}: the {name} keeps its media: {used} of {}", src.0);
            }
        }
    }
}

/// A picture edge stays on the frame grid through a linked trim: a delta asked between two frames, and a trim stopped
/// by a partner whose edge stands between two frames (sound trimmed apart with Alt), move the pair by whole frames, so
/// the sound keeps its offset from the picture.
#[test]
fn a_linked_trim_keeps_the_picture_on_frames() {
    let on_frame = |s: &Session, id: ClipId| {
        let rate = s.sequence_rate();
        let (start, duration, _) = state(s, id);
        rate.snap(start) == start && rate.snap(start + duration) == start + duration
    };
    for mode in ["regular", "ripple"] {
        for edge in ["in", "out"] {
            // a delta asked between two frames, on either clip of the pair
            for clip in [0, 1] {
                let (mut s, video, sound) = linked_pair();
                let rate = s.sequence_rate();
                let off = rate.tick_of(3) + Tick(1001);
                let delta = if edge == "in" { off } else { -off };
                let target = if clip == 0 { video } else { sound };
                s.execute("timeline.trim", json!({"clip": target.0, "edge": edge, "mode": mode, "delta": delta.0})).unwrap();
                assert!(on_frame(&s, video), "{mode} {edge} of clip {clip}: the picture stays on frames: {:?}", state(&s, video));
                assert_eq!(state(&s, video).1, state(&s, sound).1, "{mode} {edge} of clip {clip}: the pair keeps one length");
            }
            // a partner's limit between two frames: the sound's end a tenth of a frame short of the picture's
            let (mut s, video, sound) = linked_pair();
            let rate = s.sequence_rate();
            let tenth = Tick(rate.frame_duration().0 / 10);
            let sound_edge = if edge == "in" { tenth } else { -tenth };
            s.execute("timeline.trim", json!({"clip": sound.0, "edge": edge, "mode": "regular", "delta": sound_edge.0, "linked": false})).unwrap();
            let offset =
                |s: &Session| (state(s, sound).0 - state(s, video).0, (state(s, sound).0 + state(s, sound).1) - (state(s, video).0 + state(s, video).1));
            let before = offset(&s);
            let far = rate.tick_of(10_000);
            let delta = if edge == "in" { far } else { -far };
            s.execute("timeline.trim", json!({"clip": video.0, "edge": edge, "mode": mode, "delta": delta.0})).unwrap();
            assert!(on_frame(&s, video), "{mode} {edge} to the limit: the picture stays on frames: {:?}", state(&s, video));
            assert_eq!(offset(&s), before, "{mode} {edge} to the limit: the sound keeps its offset from the picture");
        }
    }
}

/// A linked rate stretch by part of a frame (a tick delta from a script, from the picture or from its sound) moves the
/// picture's edge by whole frames, and the sound's edge by the same amount, also at a rate whose frame is no whole
/// number of ticks (13 fps), where a stretch of whole frames lands on a frame too (from review of
/// storytold/filmcraft#6706).
#[test]
fn a_linked_rate_stretch_between_two_frames_keeps_the_picture_on_frames() {
    // each case: (stretched from the sound, a stretch of whole frames)
    let cases = [(false, false), (true, false), (false, true)];
    for fps in [23.976, 13.0] {
        for edge in ["in", "out"] {
            for (from_sound, whole) in cases {
                let (mut s, video, sound) = linked_pair_at(json!({"name": "Linked trim", "video": 1, "audio": 1, "fps": fps}));
                let rate = s.sequence_rate();
                // the In edge shortens the pair (it starts the sequence), the Out edge lengthens it
                let delta = if whole { rate.tick_of(13) } else { rate.tick_of(10) + Tick(rate.frame_duration().0 / 3) };
                let (v0, a0) = (state(&s, video), state(&s, sound));
                let clip = if from_sound { sound } else { video };
                s.execute("timeline.rateStretch", json!({"clip": clip.0, "edge": edge, "delta": delta.0})).unwrap();
                let from = if from_sound { "sound" } else { "picture" };
                let what = format!("{fps} fps, {edge} edge from the {from}, whole frames {whole}");
                let (v, a) = (state(&s, video), state(&s, sound));
                assert_ne!(v.1, v0.1, "{what}: the picture is stretched");
                assert_eq!((rate.snap(v.0), rate.snap(v.0 + v.1)), (v.0, v.0 + v.1), "{what}: the picture stays on frames");
                let moved = |x: (Tick, Tick, Tick), y: (Tick, Tick, Tick)| (x.0 - y.0, (x.0 + x.1) - (y.0 + y.1));
                assert_eq!(moved(a, a0), moved(v, v0), "{what}: the sound moves with the picture");
            }
        }
    }
}

/// Two pictures linked to each other with the same media and length, one starting later, take one delta in a rate
/// stretch; at a rate whose frame is no whole number of ticks (13 fps) a delta that puts one picture's edge on a frame
/// can put the other's a tick before one, so the stretch stops where both pictures' edges are on frames (from review of
/// storytold/filmcraft#6706).
#[test]
fn a_rate_stretch_of_two_linked_pictures_keeps_both_on_frames() {
    for (first, second) in [(0, 7), (7, 0)] {
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        s.execute("file.newSequence", json!({"name": "Two pictures", "video": 2, "audio": 1, "fps": 13.0})).unwrap();
        let rate = s.sequence_rate();
        let item = s.project.items.values().find(|i| i.has_video() && !i.has_audio() && i.as_media().is_some()).unwrap().id;
        let place = |s: &mut Session, track: &str, frame: i64| {
            s.execute("timeline.place", json!({"item": item.0, "track": track, "frame": frame, "duration": rate.tick_of(48).0})).unwrap()["clips"][0]
                .as_u64()
                .map(ClipId)
                .unwrap()
        };
        let (a, b) = (place(&mut s, "V1", first), place(&mut s, "V2", second));
        s.execute("clip.link", json!({"clips": [a.0, b.0]})).unwrap();
        let delta = rate.tick_of(10) + Tick(rate.frame_duration().0 / 3);
        let (a0, b0) = (state(&s, a), state(&s, b));
        s.execute("timeline.rateStretch", json!({"clip": a.0, "edge": "out", "delta": delta.0})).unwrap();
        let what = format!("starts at frames {first} and {second}");
        let (a1, b1) = (state(&s, a), state(&s, b));
        assert!(a1.1 > a0.1 && a1.1 - a0.1 <= delta, "{what}: the pictures are stretched, by no more than asked");
        assert_eq!(b1.1 - b0.1, a1.1 - a0.1, "{what}: both pictures take one delta");
        for (x, name) in [(a1, "first"), (b1, "second")] {
            assert_eq!(rate.snap(x.0 + x.1), x.0 + x.1, "{what}: the {name} picture ends on a frame");
        }
    }
}

/// A picture on a locked track stays where it is, so it holds its linked sound to no whole frame:
/// Extend to Playhead, a trim of part of a frame and a Razor cut of the sound go where asked.
#[test]
fn a_locked_picture_does_not_hold_its_sound_to_frames() {
    let lock = |s: &mut Session| {
        s.execute("timeline.setTrack", json!({"track": "V1", "locked": true})).unwrap();
    };
    let end = |s: &Session, id: ClipId| state(s, id).0 + state(s, id).1;

    let (mut s, video, sound) = linked_pair();
    let rate = s.sequence_rate();
    let part = Tick(rate.frame_duration().0 / 3);
    let picture = state(&s, video);
    s.execute("timeline.trim", json!({"clip": sound.0, "edge": "out", "mode": "regular", "delta": -part.0, "linked": false})).unwrap();
    lock(&mut s);
    s.execute("trim.selectEditPoint", json!({"clip": sound.0, "edge": "out", "kind": "trim"})).unwrap();
    s.execute("playhead.set", json!({"frame": 30})).unwrap();
    s.execute("trim.extendToPlayhead", json!({})).unwrap();
    assert_eq!(end(&s, sound), rate.tick_of(30), "the sound lands on the playhead");
    assert_eq!(state(&s, video), picture, "the locked picture stays");

    let (mut s, _, sound) = linked_pair();
    lock(&mut s);
    let before = end(&s, sound);
    s.execute("timeline.trim", json!({"clip": sound.0, "edge": "out", "mode": "regular", "delta": -part.0})).unwrap();
    assert_eq!(end(&s, sound), before - part, "the sound moves by the part of a frame");

    let (mut s, _, sound) = linked_pair();
    lock(&mut s);
    let at = rate.tick_of(10) + part;
    s.execute("timeline.razor", json!({"time": at.0, "clip": sound.0})).unwrap();
    let first = &s.active_sequence().unwrap().audio_tracks[0].items[0];
    assert_eq!(first.end(), at, "the cut lands where asked");
}
