//! Audio transitions with audio edited between frames: they are timed in audio samples, as audio clips are.

use filmcraft_project::{ClipId, Transition};
use filmcraft_time::{FrameRate, Tick};
use serde_json::{Value, json};

use crate::Session;

/// The demo, with its music (an audio clip with no picture) cut in two 101 samples past a frame.
fn demo() -> (Session, ClipId, ClipId, Tick) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let q = s.active_sequence().unwrap();
    let music = q.audio_tracks.iter().flat_map(|t| &t.items).find(|i| i.name.contains("Ambient")).unwrap().clone();
    let cut = q.settings.frame_rate.snap(music.start + music.duration.mul_ratio(1, 2)) + samples(&s).tick_of(101);
    s.execute("timeline.razor", json!({"clip": music.id.0, "time": cut.0})).unwrap();
    let q = s.active_sequence().unwrap();
    let (track, left) = q.find_item(music.id).unwrap();
    let left_end = left.end();
    let right = q.track(track).unwrap().items.iter().find(|i| i.start == left_end).unwrap().id;
    // the razor cuts on a frame: put the cut between two frames with a roll
    s.execute("timeline.roll", json!({"left": music.id.0, "right": right.0, "delta": (cut - left_end).0})).unwrap();
    assert_eq!(s.active_sequence().unwrap().find_item(right).unwrap().1.start, cut, "premise: the cut is between frames");
    (s, music.id, right, cut)
}

fn samples(s: &Session) -> FrameRate {
    FrameRate::new(i64::from(s.active_sequence().unwrap().settings.sample_rate), 1)
}

fn transition(s: &Session, result: &Value) -> Transition {
    let id = result["transition"].as_u64().unwrap();
    s.active_sequence().unwrap().all_tracks().flat_map(|t| &t.transitions).find(|x| x.id.0 == id).unwrap().clone()
}

fn whole_frames(s: &Session, t: Tick) -> bool {
    let frame = s.sequence_rate();
    frame.snap_nearest(t) == t
}

#[test]
fn an_audio_transition_between_frames_is_timed_in_samples() {
    let (mut s, left, _, cut) = demo();
    let r = s.execute("sequence.applyAudioTransition", json!({"clip": left.0, "edge": "out", "betweenFrames": true})).unwrap();
    let made = transition(&s, &r);
    assert_eq!(made.duration, Tick::from_seconds_f64(1.0), "the default second, not the nearest whole frames");
    assert_eq!(made.start + Tick(made.duration.0 / 2), cut, "centred on the cut to the sample");

    let fine = samples(&s).tick_of(12_345);
    let id = made.id.0;
    s.execute("sequence.setTransition", json!({"transition": id, "duration": fine.0, "align": "center", "betweenFrames": true})).unwrap();
    let set = transition(&s, &r);
    assert_eq!(set.duration, fine, "the typed duration is kept to the sample");
    assert!((set.start.0 * 2 + fine.0 - cut.0 * 2).abs() <= samples(&s).tick_of(1).0, "and stays centred: {:?}", set.start);

    let start = set.start + samples(&s).tick_of(7);
    s.execute("sequence.setTransition", json!({"transition": id, "start": start.0, "duration": fine.0, "betweenFrames": true})).unwrap();
    assert_eq!(transition(&s, &r).start, start, "a slide goes by samples");

    // shorter than a frame is a length too
    let short = samples(&s).tick_of(500);
    s.execute("sequence.setTransition", json!({"transition": id, "duration": short.0, "betweenFrames": true})).unwrap();
    assert_eq!(transition(&s, &r).duration, short);
}

#[test]
fn audio_transitions_stay_on_frames_with_the_switch_off_and_picture_ones_always() {
    let (mut s, left, ..) = demo();
    let r = s.execute("sequence.applyAudioTransition", json!({"clip": left.0, "edge": "out"})).unwrap();
    assert!(whole_frames(&s, transition(&s, &r).duration), "off: the default is whole frames");
    let fine = samples(&s).tick_of(12_345);
    s.execute("sequence.setTransition", json!({"transition": r["transition"], "duration": fine.0})).unwrap();
    assert!(whole_frames(&s, transition(&s, &r).duration), "off: a duration lands on a frame");

    let picture = s.active_sequence().unwrap().video_tracks[0].items[0].id.0;
    let v = s.execute("sequence.applyVideoTransition", json!({"clip": picture, "edge": "out", "betweenFrames": true})).unwrap();
    s.execute("sequence.setTransition", json!({"transition": v["transition"], "duration": fine.0, "betweenFrames": true})).unwrap();
    assert!(whole_frames(&s, transition(&s, &v).duration), "a picture's transition has no time between frames");
}

/// The mix of the music's track from sample `start`.
fn mix(s: &Session, clip: ClipId, start: i64, frames: usize) -> Vec<f32> {
    let q = s.active_sequence().unwrap();
    let track = q.track(q.find_item(clip).unwrap().0).unwrap();
    let provider = s.media.provider(s.project.clone(), s.services.clone());
    filmcraft_render::audio::track_input(&s.project, track, start, frames, q.settings.sample_rate, &provider).channels[0].clone()
}

#[test]
fn the_mixer_plays_a_fade_that_starts_between_frames() {
    let (mut s, left, _, cut) = demo();
    let rate = samples(&s);
    let r = s.execute("sequence.applyAudioTransition", json!({"clip": left.0, "edge": "out", "betweenFrames": true})).unwrap();
    // two fades 500 samples apart, well inside one frame of each other
    let (from, len) = (rate.frame_at(cut) - 3000, 4000);
    let mut fade = |length: i64| {
        s.execute("sequence.setTransition", json!({"transition": r["transition"], "duration": rate.tick_of(length).0, "betweenFrames": true})).unwrap();
        mix(&s, left, from, len)
    };
    let (short, long) = (fade(1000), fade(1500));
    // centred on the cut, the longer one starts 750 samples before it (2250 into the window), the shorter 500
    assert_eq!(short[..2250], long[..2250], "nothing changes before the longer fade starts");
    assert_ne!(short[2250..2500], long[2250..2500], "it plays from its own sample, not from a frame");
}

/// Where the transition sits and what Effect Controls calls that.
fn placed(s: &mut Session, made: &Value) -> (Transition, String) {
    let id = made["transition"].clone();
    let r = s.execute("sequence.setTransition", json!({"transition": id, "reverse": false, "betweenFrames": true})).unwrap();
    (transition(s, made), r["align"].as_str().unwrap().to_owned())
}

#[test]
fn a_slide_of_less_than_half_a_frame_is_not_lost_by_the_next_duration() {
    let (mut s, left, _, _) = demo();
    let rate = samples(&s);
    let r = s.execute("sequence.applyAudioTransition", json!({"clip": left.0, "edge": "out", "betweenFrames": true})).unwrap();
    let made = transition(&s, &r);
    for slide in [480, -480, 3] {
        let start = made.start + rate.tick_of(slide);
        s.execute("sequence.setTransition", json!({"transition": r["transition"], "start": start.0, "duration": made.duration.0, "betweenFrames": true}))
            .unwrap();
        assert_eq!(placed(&mut s, &r).1, "custom", "slid {slide} samples");
        let longer = made.duration + rate.tick_of(2);
        s.execute("sequence.setTransition", json!({"transition": r["transition"], "duration": longer.0, "betweenFrames": true})).unwrap();
        assert_eq!(transition(&s, &r).start, start - rate.tick_of(1), "the ends move equally around where it was put");
        s.execute("sequence.setTransition", json!({"transition": r["transition"], "align": "center", "betweenFrames": true})).unwrap();
        s.execute("sequence.setTransition", json!({"transition": r["transition"], "duration": made.duration.0, "betweenFrames": true})).unwrap();
        assert_eq!(transition(&s, &r).start, made.start);
    }
}

#[test]
fn a_transition_centred_on_frames_still_reads_as_centred_between_frames() {
    let (mut s, left, _, cut) = demo();
    // an odd number of frames can't be halved: one side of the cut gets a frame more
    let r = s.execute("sequence.applyAudioTransition", json!({"clip": left.0, "edge": "out", "frames": 23})).unwrap();
    assert_eq!(placed(&mut s, &r).1, "center");
    let fine = samples(&s).tick_of(12_345);
    s.execute("sequence.setTransition", json!({"transition": r["transition"], "duration": fine.0, "betweenFrames": true})).unwrap();
    let set = transition(&s, &r);
    assert!((set.start.0 * 2 + set.duration.0 - cut.0 * 2).abs() <= samples(&s).tick_of(2).0, "re-centred to the sample: {:?}", set.start);
}
