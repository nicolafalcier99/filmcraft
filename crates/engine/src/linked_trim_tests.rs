//! Trimming and rate-stretching one side of a linked clip (#3300): `"linked": false` (Alt held
//! in the Timeline) edits only the given clip, while the default still edits its partners too.

use crate::Session;
use filmcraft_project::ClipId;
use filmcraft_time::Tick;
use serde_json::json;

fn linked_pair() -> (Session, ClipId, ClipId) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.execute("file.newSequence", json!({"name": "Linked trim", "video": 1, "audio": 1})).unwrap();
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
