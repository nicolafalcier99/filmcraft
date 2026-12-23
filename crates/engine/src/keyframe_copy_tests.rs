use super::*;
use filmcraft_project::{Interpolation, Keyframe};

const SECOND: i64 = filmcraft_time::TICKS_PER_SECOND;

/// The demo project with Scale keyframes on its first picture clip at 0.5, 1 and 2 seconds of the clip, the middle one
/// bent by hand, and the second picture clip.
fn fixture() -> (Session, Vec<Value>, ClipId) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let items = &s.active_sequence().unwrap().video_tracks[0].items;
    let (clip, start, other) = (items[0].id, items[0].start, items[1].id);
    for (seconds, value) in [(0.5, 100.0), (1.0, 160.0), (2.0, 120.0)] {
        s.execute("playhead.set", json!({"time": start.0 + (seconds * SECOND as f64) as i64})).unwrap();
        s.execute("effects.setParam", json!({"clip": clip.0, "effect": "motion", "param": "scale", "value": value, "keyframe": true})).unwrap();
    }
    let effect = motion(&s, clip).0;
    let keys: Vec<Value> = scale(&s, clip).iter().map(|k| json!({"clip": clip.0, "effect": effect, "param": "scale", "time": k.time.0})).collect();
    s.execute("effects.setInterpolation", json!({"keyframes": keys, "interpolation": "bezier"})).unwrap();
    let handle = json!({"side": "out", "slope": 50.0, "mode": "split"});
    s.execute("effects.setKeyframe", json!({"clip": clip.0, "effect": "motion", "param": "scale", "mediaTime": keys[1]["time"], "handle": handle})).unwrap();
    s.execute("timeline.select", json!({"clips": []})).ok();
    s.state.selection.clear();
    (s, keys, other)
}

fn item(s: &Session, clip: ClipId) -> TrackItem {
    s.active_sequence().unwrap().find_item(clip).unwrap().1.clone()
}

fn motion(s: &Session, clip: ClipId) -> (usize, Param) {
    let it = item(s, clip);
    let index = it.effects.iter().position(|e| e.effect == "motion").unwrap();
    (index, it.effects[index].params["scale"].clone())
}

fn scale(s: &Session, clip: ClipId) -> Vec<Keyframe> {
    motion(s, clip).1.keyframes
}

/// The Scale the clip has `seconds` after the sequence time `at`.
fn shown(s: &Session, clip: ClipId, at: Tick, seconds: f64) -> f64 {
    let it = item(s, clip);
    motion(s, clip).1.f64_at(it.moving_source_time_at(at + Tick((seconds * SECOND as f64) as i64)))
}

/// Where the first Scale keyframe of the clip stands in the sequence.
fn first_key(s: &Session, clip: ClipId) -> Tick {
    item(s, clip).timeline_time_of(scale(s, clip)[0].time)
}

/// Puts the playhead on the frame `seconds` after the clip's start.
fn playhead(s: &mut Session, clip: ClipId, seconds: i64) -> Tick {
    let time = item(s, clip).start + Tick(seconds * SECOND);
    s.execute("playhead.set", json!({"time": time.0})).unwrap();
    s.playhead()
}

fn assert_same_curve(s: &Session, (a, from): (ClipId, Tick), (b, to): (ClipId, Tick)) {
    for seconds in [0.0, 0.2, 0.4, 0.5, 0.7, 1.0, 1.3, 1.49] {
        let (was, is) = (shown(s, a, from, seconds), shown(s, b, to, seconds));
        assert!((was - is).abs() < 0.05, "{seconds}: {was} {is}");
    }
}

#[test]
fn reversed_keyframes_run_the_curve_backwards_in_one_undo_step() {
    let (mut s, keys, _) = fixture();
    let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
    let (before, undo) = (motion(&s, clip).1, s.history.undo.len());
    let done = s.execute(REVERSE, json!({"keyframes": keys})).unwrap();
    let after = motion(&s, clip).1;
    let (first, last) = (before.keyframes[0].time, before.keyframes[2].time);
    for i in 0..=30 {
        let t = Tick((last - first).0 / 30 * i);
        assert!((before.f64_at(first + t) - after.f64_at(last - t)).abs() < 1e-3, "{i}");
    }
    assert_eq!(s.history.undo.len(), undo + 1);
    // the reply names the same keyframes where they are now
    let named: Vec<i64> = done["keyframes"].as_array().unwrap().iter().map(|k| k["time"].as_i64().unwrap()).collect();
    assert_eq!(named, after.keyframes.iter().rev().map(|k| k.time.0).collect::<Vec<_>>());
    s.undo();
    assert_eq!(motion(&s, clip).1, before);
    // one keyframe alone has nothing to turn round, unless it stands for its whole curve
    assert!(s.execute(REVERSE, json!({"keyframes": [keys[1]]})).is_err());
    s.execute(REVERSE, json!({"keyframes": [keys[1]], "all": true})).unwrap();
    assert_eq!(motion(&s, clip).1, after);
}

#[test]
fn copied_keyframes_go_to_the_playhead_with_their_curves() {
    let (mut s, keys, other) = fixture();
    let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
    let copied_from = first_key(&s, clip);
    assert_eq!(s.execute(COPY, json!({"keyframes": keys})).unwrap()["copied"], 3);
    let at = playhead(&mut s, other, 1);
    s.state.selection = vec![other];
    let undo = s.history.undo.len();
    // Paste is the one command for whatever was copied last
    let done = s.execute("edit.paste", json!({})).unwrap();
    assert_eq!(s.history.undo.len(), undo + 1);
    assert_eq!(done["keyframes"].as_array().unwrap().len(), 3);
    assert_eq!(scale(&s, other)[0].time, item(&s, other).moving_source_time_at(at));
    assert_same_curve(&s, (clip, copied_from), (other, at));
}

/// A clip that plays backwards at another speed shows the same change over the same time.
#[test]
fn a_paste_on_a_reversed_faster_clip_looks_the_same() {
    let (mut s, keys, other) = fixture();
    let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
    s.edit_sequence("test", |q, _, _| {
        let it = q.find_item_mut(other).unwrap().1;
        (it.speed, it.reverse) = (2.0, true);
        Ok(())
    })
    .unwrap();
    s.execute(COPY, json!({"keyframes": keys})).unwrap();
    let at = playhead(&mut s, other, 1);
    s.state.selection = vec![other];
    s.execute(PASTE, json!({})).unwrap();
    assert_same_curve(&s, (clip, first_key(&s, clip)), (other, at));
    // and back onto the clip they came from, over the same keyframes
    let pasted: Vec<Value> =
        scale(&s, other).iter().map(|k| json!({"clip": other.0, "effect": motion(&s, other).0, "param": "scale", "time": k.time.0})).collect();
    let before = motion(&s, clip).1;
    s.execute(COPY, json!({"keyframes": pasted})).unwrap();
    s.execute("playhead.set", json!({"time": first_key(&s, clip).0})).unwrap();
    s.state.selection = vec![clip];
    s.execute(PASTE, json!({})).unwrap();
    let after = motion(&s, clip).1;
    assert_eq!(after.keyframes.len(), 3, "they take the place of the ones there");
    for k in &before.keyframes {
        assert!((after.f64_at(k.time) - k.value.as_f64().unwrap()).abs() < 1e-3);
    }
}

#[test]
fn a_paste_with_the_playhead_elsewhere_keeps_the_distance_from_the_start() {
    let (mut s, keys, other) = fixture();
    let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
    let from_start = first_key(&s, clip) - item(&s, clip).start;
    s.execute(COPY, json!({"keyframes": keys})).unwrap();
    s.execute("playhead.set", json!({"time": 0})).unwrap();
    s.state.selection = vec![other];
    let it = item(&s, other);
    assert!(!it.range().contains(Tick::ZERO), "the premise: the playhead is not on it");
    s.execute(PASTE, json!({})).unwrap();
    assert_eq!(scale(&s, other)[0].time, it.moving_source_time_at(it.start + from_start));
}

#[test]
fn a_paste_nothing_can_take_leaves_no_undo_step() {
    let (mut s, keys, other) = fixture();
    assert!(s.execute(PASTE, json!({})).is_err(), "nothing was copied");
    s.execute(COPY, json!({"keyframes": keys})).unwrap();
    s.edit_sequence("test", |q, _, _| {
        q.find_item_mut(other).unwrap().1.effects.retain(|e| e.effect != "motion");
        Ok(())
    })
    .unwrap();
    s.state.selection = vec![other];
    s.execute("playhead.set", json!({"time": item(&s, other).start.0})).unwrap();
    let undo = s.history.undo.len();
    assert!(s.execute(PASTE, json!({})).is_err());
    assert_eq!(s.history.undo.len(), undo);
    // clips copied later are what Paste places
    s.execute("edit.copy", json!({})).unwrap();
    assert!(s.state.keyframe_clipboard.is_none() && !s.state.clipboard.is_empty());
}

/// X alone goes on a point whose X and Y were one curve, and leaves Y as it was.
#[test]
fn one_coordinate_pastes_alone() {
    let (mut s, keys, other) = fixture();
    let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
    let start = item(&s, clip).start;
    for (seconds, x) in [(0, 0.1), (1, 0.9)] {
        s.execute("playhead.set", json!({"time": (start + Tick(seconds * SECOND)).0})).unwrap();
        s.execute("effects.setParam", json!({"clip": clip.0, "effect": "motion", "param": "position.x", "value": x, "keyframe": true})).unwrap();
    }
    let position = |s: &Session, clip| item(s, clip).effects[motion(s, clip).0].params["position"].clone();
    let from = position(&s, clip);
    let x = &from.lanes()[0];
    assert_eq!(x.keyframes.len(), 2);
    let picked: Vec<Value> =
        x.keyframes.iter().map(|k| json!({"clip": clip.0, "effect": keys[0]["effect"], "param": "position.x", "time": k.time.0})).collect();
    s.execute(COPY, json!({"keyframes": picked})).unwrap();
    let y = position(&s, other).value.as_vec2().unwrap().y;
    s.state.selection = vec![other];
    s.execute("playhead.set", json!({"time": item(&s, other).start.0})).unwrap();
    s.execute(PASTE, json!({})).unwrap();
    let pasted = position(&s, other);
    let it = item(&s, other);
    let point = |seconds: i64| pasted.vec2_at(it.moving_source_time_at(it.start + Tick(seconds * SECOND)));
    assert!((point(0).x - 0.1).abs() < 1e-6 && (point(1).x - 0.9).abs() < 1e-6, "{:?} {:?}", point(0), point(1));
    assert_eq!((point(0).y, point(1).y), (y, y));
    assert!(pasted.lanes().iter().flat_map(|l| &l.keyframes).all(|k| k.interp != Interpolation::Hold));
}
