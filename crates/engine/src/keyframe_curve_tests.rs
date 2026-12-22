//! Limbs, smooth keyframes and separated X and Y through the commands.
use crate::Session;
use filmcraft_project::{Axis, ClipId, HandleSide, Param, ParamValue, TrackItem};
use filmcraft_time::Tick;
use serde_json::{Value, json};

fn seconds(s: f64) -> Tick {
    Tick::from_seconds_f64(s)
}

/// The demo project and its first video clip, Position keyed at 0.5, 1 and 2 s of the clip.
fn moving() -> (Session, ClipId) {
    moving_through([[100.0, 200.0], [500.0, 300.0], [900.0, 250.0]])
}

/// [`moving`] through three other places.
fn moving_through(places: [[f64; 2]; 3]) -> (Session, ClipId) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let it = s.active_sequence().unwrap().video_tracks[0].items[0].clone();
    for (t, v) in [0.5, 1.0, 2.0].into_iter().zip(places) {
        let time = (it.start + seconds(t)).0;
        s.execute("effects.setParam", json!({"clip": it.id.0, "effect": "motion", "param": "position", "value": v, "keyframe": true, "time": time})).unwrap();
    }
    (s, it.id)
}

fn item(s: &Session, clip: ClipId) -> &TrackItem {
    s.active_sequence().unwrap().find_item(clip).unwrap().1
}

fn position(s: &Session, clip: ClipId) -> Param {
    item(s, clip).effect("motion").unwrap().param("position").unwrap().clone()
}

fn on(clip: ClipId, param: &str, more: Value) -> Value {
    let mut v = json!({"clip": clip.0, "effect": "motion", "param": param});
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    v
}

/// The clip's picture position at every tenth of a second of the clip.
fn path(s: &Session, clip: ClipId) -> Vec<(f64, f64)> {
    let it = item(s, clip);
    let p = position(s, clip);
    (0..30).map(|i| p.vec2_at(it.source_time_at(it.start + seconds(f64::from(i) / 10.0)))).map(|v| (v.x, v.y)).collect()
}

fn same(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3)
}

#[test]
fn bezier_flows_through_the_keyframe_and_one_undo_takes_it_back() {
    let (mut s, clip) = moving();
    let (before, undo) = (s.project.clone(), s.history.undo.len());
    let time = position(&s, clip).keyframes[1].time.0;
    s.execute("effects.setInterpolation", on(clip, "position", json!({"mediaTime": time, "interpolation": "bezier"}))).unwrap();
    let slope = position(&s, clip).limb(1, HandleSide::Out).unwrap().slope;
    assert!(slope > 100.0, "it moves through the keyframe: {slope}");
    assert_eq!(s.history.undo.len(), undo + 1);
    s.undo();
    assert_eq!(s.project, before);
    // the selection's menu does the same to every keyframe, whatever their order
    let effect = item(&s, clip).effects.iter().position(|e| e.effect == "motion").unwrap();
    let keys: Vec<Value> =
        position(&s, clip).keyframes.iter().map(|k| json!({"clip": clip.0, "effect": effect, "param": "position", "time": k.time.0})).collect();
    for keys in [keys.clone(), keys.into_iter().rev().collect()] {
        s.execute("effects.setInterpolation", json!({"keyframes": keys, "interpolation": "hold"})).unwrap();
        s.execute("effects.setInterpolation", json!({"keyframes": keys, "interpolation": "bezier"})).unwrap();
        assert!((position(&s, clip).limb(1, HandleSide::Out).unwrap().slope - slope).abs() < 1e-6, "{keys:?}");
    }
}

#[test]
fn a_limb_drag_is_one_undo_step_and_joins_splits_and_rejoins() {
    let (mut s, clip) = moving();
    let scale: Vec<_> = [(0.5, 100.0), (1.0, 150.0), (2.0, 160.0)]
        .iter()
        .map(|&(t, v)| {
            let time = item(&s, clip).start + seconds(t);
            s.execute("effects.setParam", on(clip, "scale", json!({"value": v, "keyframe": true, "time": time.0, "interp": "bezier"}))).unwrap();
            item(&s, clip).source_time_at(time).0
        })
        .collect();
    let undo = s.history.undo.len();
    let limbs = |s: &Session| {
        let p = item(s, clip).effect("motion").unwrap().param("scale").unwrap().clone();
        [HandleSide::In, HandleSide::Out].map(|side| p.limb(1, side).unwrap().slope.round())
    };
    let handle = |side: &str, slope: f64, mode: &str| {
        on(clip, "scale", json!({"mediaTime": scale[1], "merge": "drag", "handle": {"side": side, "length": seconds(0.2).0, "slope": slope, "mode": mode}}))
    };
    for slope in [10.0, 20.0, 40.0] {
        s.execute("effects.setKeyframe", handle("out", slope, "keep")).unwrap();
    }
    assert_eq!((limbs(&s), s.history.undo.len()), ([40.0, 40.0], undo + 1));
    s.execute("effects.setKeyframe", handle("out", -5.0, "split")).unwrap();
    assert_eq!(limbs(&s), [40.0, -5.0]);
    s.execute("effects.setKeyframe", handle("in", 8.0, "join")).unwrap();
    assert_eq!(limbs(&s), [8.0, 8.0]);
    for bad in [
        json!({"side": "up", "length": 5, "slope": 1.0}),
        json!({"side": "in", "length": 5}),
        json!({"side": "in", "length": "far", "slope": 1.0}),
        json!({"side": "in", "length": 5, "slope": 1.0, "mode": "glue"}),
        json!(3),
    ] {
        let before = s.project.clone();
        assert!(s.execute("effects.setKeyframe", on(clip, "scale", json!({"mediaTime": scale[1], "handle": bad}))).is_err());
        assert_eq!(s.project, before);
    }
}

#[test]
fn the_first_edit_of_x_separates_it_in_the_same_undo_step() {
    let (mut s, clip) = moving();
    let (before, was, undo) = (s.project.clone(), path(&s, clip), s.history.undo.len());
    let time = position(&s, clip).keyframes[1].time.0;
    s.execute("effects.setKeyframe", on(clip, "position.x", json!({"mediaTime": time, "value": 700.0}))).unwrap();
    let p = position(&s, clip);
    assert!(p.is_separated());
    assert_eq!(s.history.undo.len(), undo + 1);
    assert_eq!(p.vec2_at(Tick(time)).x, 700.0);
    let now = path(&s, clip);
    assert!(now.iter().zip(&was).all(|(a, b)| (a.1 - b.1).abs() < 1e-6), "Y moves as before");
    s.undo();
    assert_eq!(s.project, before);

    // an edit that moves nothing keeps the whole path
    s.execute("effects.setInterpolation", on(clip, "position.y", json!({"mediaTime": time, "interpolation": "linear"}))).unwrap();
    assert_eq!(s.project, before, "it is linear already: nothing to separate");
    s.execute("effects.setKeyframe", on(clip, "position.y", json!({"mediaTime": time, "inInfluence": 0.5}))).unwrap();
    assert!(position(&s, clip).is_separated() && same(&path(&s, clip), &was));
    // and it can be linked again, which a second time does nothing
    s.execute("effects.linkCoordinates", on(clip, "position", json!({}))).unwrap();
    assert!(!position(&s, clip).is_separated() && same(&path(&s, clip), &was));
    let undo = s.history.undo.len();
    for (param, why) in [("position", "linked already"), ("scale", "not a point")] {
        let refused = s.execute("effects.linkCoordinates", on(clip, param, json!({}))).unwrap_err().to_string();
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(s.history.undo.len(), undo);
}

#[test]
fn a_still_position_takes_a_number_for_x_without_being_separated() {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let clip = s.active_sequence().unwrap().video_tracks[0].items[0].id;
    let y = position(&s, clip).vec2_at(Tick::ZERO).y;
    s.execute("effects.setParam", on(clip, "position.x", json!({"value": 12.0}))).unwrap();
    let p = position(&s, clip);
    assert_eq!((p.is_separated(), p.vec2_at(Tick::ZERO).x, p.vec2_at(Tick::ZERO).y), (false, 12.0, y));
    // the stopwatch of X alone
    s.execute("effects.toggleAnimation", on(clip, "position.x", json!({}))).unwrap();
    let p = position(&s, clip);
    assert_eq!((p.axis(Axis::X).unwrap().is_animated(), p.axis(Axis::Y).unwrap().is_animated()), (true, false));
    s.execute("effects.toggleAnimation", on(clip, "position.x", json!({}))).unwrap();
    assert!(!position(&s, clip).is_separated(), "still again, one value again");
    for bad in ["position.z", "scale.x", "position.", ".x", "position.x.x"] {
        assert!(s.execute("effects.setParam", on(clip, bad, json!({"value": 12.0}))).is_err(), "{bad}");
    }
}

#[test]
fn position_commands_reach_both_coordinates_when_separated() {
    let (mut s, clip) = moving();
    let keys: Vec<i64> = position(&s, clip).keyframes.iter().map(|k| k.time.0).collect();
    s.execute("effects.setInterpolation", on(clip, "position.x", json!({"mediaTime": keys[1], "interpolation": "bezier"}))).unwrap();
    let counts = |s: &Session| Axis::ALL.map(|a| position(s, clip).axis(a).unwrap().keyframes.len());
    let frame = s.sequence_rate().frame_duration().0;
    s.execute("effects.moveKeyframe", on(clip, "position", json!({"mediaTime": keys[1], "to": keys[1] + frame, "value": [1.0, 2.0]}))).unwrap();
    let v = position(&s, clip).vec2_at(Tick(keys[1] + frame));
    assert_eq!((v.x, v.y, counts(&s)), (1.0, 2.0, [3, 3]));
    let effect = item(&s, clip).effects.iter().position(|e| e.effect == "motion").unwrap();
    let key = |param: &str, time: i64| json!({"clip": clip.0, "effect": effect, "param": param, "time": time});
    let r = s.execute("effects.moveKeyframes", json!({"keyframes": [key("position.x", keys[1] + frame), key("position", keys[2])], "delta": -frame})).unwrap();
    assert_eq!(r["keyframes"][0]["param"], "position.x");
    let times = |s: &Session| Axis::ALL.map(|a| position(s, clip).axis(a).unwrap().keyframes.iter().map(|k| k.time.0).collect::<Vec<_>>());
    assert_eq!(times(&s), [vec![keys[0], keys[1], keys[2] - frame], vec![keys[0], keys[1] + frame, keys[2] - frame]]);
    s.execute("effects.deleteKeyframes", json!({"keyframes": [key("position.y", keys[0]), key("position", keys[2] - frame)]})).unwrap();
    assert_eq!(counts(&s), [2, 1]);
    s.execute("effects.deleteKeyframe", on(clip, "position", json!({"mediaTime": keys[0]}))).unwrap();
    assert_eq!(counts(&s), [1, 1]);
    // the Program monitor's drag: only the coordinate that moved gets a keyframe
    let at = item(&s, clip).start + seconds(1.7);
    let here = position(&s, clip).vec2_at(item(&s, clip).source_time_at(at));
    s.execute("effects.setParam", on(clip, "position", json!({"value": [here.x + 50.0, here.y], "time": at.0}))).unwrap();
    assert_eq!(counts(&s), [2, 1]);
}

/// Separated X and Y with slopes, saved and opened again; then the clip changed in every way the timeline has.
#[test]
fn separated_curves_survive_saving_splitting_trimming_and_speed() {
    let (mut s, clip) = moving();
    let keys: Vec<i64> = position(&s, clip).keyframes.iter().map(|k| k.time.0).collect();
    s.execute("effects.setInterpolation", on(clip, "position.x", json!({"mediaTime": keys[1], "interpolation": "bezier"}))).unwrap();
    s.execute(
        "effects.setKeyframe",
        on(clip, "position.x", json!({"mediaTime": keys[1], "handle": {"side": "out", "length": seconds(0.4).0, "slope": 900.0, "mode": "split"}})),
    )
    .unwrap();
    let p = position(&s, clip);
    let read: filmcraft_project::Project = serde_json::from_str(&serde_json::to_string(&*s.project).unwrap()).unwrap();
    assert_eq!(read, *s.project);

    let it = item(&s, clip).clone();
    let cut = s.sequence_rate().snap(it.start + seconds(1.2));
    s.execute("playhead.set", json!({"time": cut.0})).unwrap();
    s.execute("timeline.select", json!({"clips": [clip.0], "linked": false})).unwrap();
    s.execute("timeline.razor", json!({"frame": s.sequence_rate().frame_at(cut)})).unwrap();
    assert_eq!(item(&s, clip).end(), cut, "premise: the clip is cut");
    let right = s.active_sequence().unwrap().video_tracks[0].item_at(cut).unwrap().clone();
    assert_eq!(right.effect("motion").unwrap().param("position"), Some(&p), "both halves carry the whole move");
    s.execute("timeline.trim", json!({"clip": clip.0, "edge": "in", "mode": "regular", "delta": s.sequence_rate().frame_duration().0 * 3, "linked": false}))
        .unwrap();
    assert_eq!(position(&s, clip), p, "the keyframes belong to the media, so a cut changes none");
    let after = item(&s, clip).clone();
    let show = |it: &TrackItem, t: Tick| it.effect("motion").unwrap().vec2_at("position", it.source_time_at(t));
    let t = after.start + seconds(0.5);
    let same_media = it.start + (after.source_time_at(t) - it.source_in);
    assert_eq!(show(&after, t), show(&it, same_media));

    // twice as fast and backwards: the same place at the same picture
    s.execute("clip.speedDuration", json!({"clips": [clip.0], "speed": 200.0, "reverse": true})).unwrap();
    assert_eq!(position(&s, clip), p);
}

#[test]
fn presets_and_paste_attributes_carry_slopes_and_coordinates() {
    let (mut s, clip) = moving();
    let keys: Vec<i64> = position(&s, clip).keyframes.iter().map(|k| k.time.0).collect();
    s.execute("effects.setInterpolation", on(clip, "position.x", json!({"mediaTime": keys[1], "interpolation": "bezier"}))).unwrap();
    s.execute(
        "effects.setKeyframe",
        on(clip, "position.x", json!({"mediaTime": keys[1], "handle": {"side": "out", "length": seconds(0.3).0, "slope": 700.0}})),
    )
    .unwrap();
    let from = item(&s, clip).clone();
    let to = s.active_sequence().unwrap().video_tracks[0].items.iter().find(|i| i.id != clip && i.duration != from.duration).unwrap().clone();
    s.execute("timeline.select", json!({"clips": [clip.0], "linked": false})).unwrap();
    s.execute("edit.copy", json!({})).unwrap();
    s.execute("timeline.select", json!({"clips": [to.id.0], "linked": false})).unwrap();
    s.execute("edit.pasteAttributes", json!({"motion": true, "scaleTimes": true, "clips": [to.id.0]})).unwrap();
    let pasted = item(&s, to.id).clone();
    let place = |it: &TrackItem, part: f64| {
        let media = it.source_in + Tick(((it.source_out() - it.source_in).0 as f64 * part) as i64);
        it.effect("motion").unwrap().vec2_at("position", media)
    };
    assert!(pasted.effect("motion").unwrap().param("position").unwrap().is_separated());
    for i in 0..=20 {
        let part = f64::from(i) / 20.0;
        assert!((place(&from, part) - place(&pasted, part)).length() < 0.01, "the same move, stretched: {part}");
    }

    let motion = from.effects.iter().position(|e| e.effect == "motion").unwrap();
    let mut preset = crate::presets::capture(&from, &[motion], "Move", "", Some(crate::presets::KeyframeMode::AnchorToIn), Tick::ZERO, (1920, 1080));
    let rate = s.sequence_rate();
    let half = crate::presets::instantiate(&preset, &from, (960, 540), rate);
    for i in 0..30 {
        let t = from.source_in + seconds(f64::from(i) / 10.0);
        let (big, small) = (from.effect("motion").unwrap().vec2_at("position", t), half[0].vec2_at("position", t));
        assert!((big * 0.5 - small).length() < 0.01, "half the size: {big:?} {small:?}");
    }
    // onto a clip that already moves, X and Y linked: its later keyframes stay
    preset.effects[0].params.retain(|id, _| id == "position");
    let mut target = from.clone();
    let mut old = Param::new(ParamValue::Vec2(filmcraft_geom::Vec2::ZERO));
    let late = from.source_in + seconds(3.0);
    old.put_keyframe(late, ParamValue::Vec2(filmcraft_geom::Vec2::new(5.0, 6.0)));
    target.effect_mut("motion").unwrap().params.insert("position".into(), old);
    let effects = crate::presets::instantiate(&preset, &target, (1920, 1080), rate);
    crate::presets::put_effects(&mut target, effects);
    assert_eq!(target.effect("motion").unwrap().vec2_at("position", late), filmcraft_geom::Vec2::new(5.0, 6.0));
    // without keyframes: the place at that time
    let still = crate::presets::capture(&from, &[motion], "Still", "", None, Tick(keys[1]), (1920, 1080));
    let p = still.effects[0].param("position").unwrap();
    assert_eq!((p.is_separated(), p.is_animated(), p.vec2_at(Tick::ZERO)), (false, false, from.effect("motion").unwrap().vec2_at("position", Tick(keys[1]))));
}

/// Times and values a command accepts never make a curve that is not a number.
#[test]
fn hostile_limbs_are_limited_or_refused() {
    let (mut s, clip) = moving();
    let time = position(&s, clip).keyframes[1].time.0;
    s.execute("effects.setInterpolation", on(clip, "position.x", json!({"mediaTime": time, "interpolation": "bezier"}))).unwrap();
    for length in [json!(i64::MIN), json!(-1), json!(0), json!(i64::MAX)] {
        for slope in [json!(1e308), json!(-1e308), json!(0.0)] {
            s.execute("effects.setKeyframe", on(clip, "position.x", json!({"mediaTime": time, "handle": {"side": "in", "length": length, "slope": slope}})))
                .unwrap();
            assert!(path(&s, clip).iter().all(|(x, y)| x.is_finite() && y.is_finite()));
        }
    }
    let text = serde_json::to_string(&*s.project).unwrap();
    assert!(serde_json::from_str::<filmcraft_project::Project>(&text).is_ok(), "and it can be opened again");
}

/// A box over the rows of a linked Position picks each of its keyframes in the row of Position, of X and of Y: they move
/// and go as one, and X and Y stay linked.
#[test]
fn keyframes_picked_in_position_and_in_x_and_y_move_as_one() {
    let (mut s, clip) = moving();
    let before = position(&s, clip);
    let effect = item(&s, clip).effects.iter().position(|e| e.effect == "motion").unwrap();
    let time = before.keyframes[1].time;
    let picked: Vec<Value> =
        ["position", "position.x", "position.y"].iter().map(|param| json!({"clip": clip.0, "effect": effect, "param": param, "time": time.0})).collect();
    let frame = s.active_sequence().unwrap().settings.frame_rate.frame_duration();
    let moved = s.execute("effects.moveKeyframes", json!({"keyframes": picked, "delta": frame.0})).unwrap();
    let after = position(&s, clip);
    assert!(!after.is_separated());
    assert_eq!(after.key_times(), [before.keyframes[0].time, time + frame, before.keyframes[2].time]);
    assert_eq!(moved["keyframes"].as_array().unwrap().len(), 3, "all three stay picked");
    s.execute("effects.deleteKeyframes", json!({"keyframes": moved["keyframes"]})).unwrap();
    assert_eq!((position(&s, clip).is_separated(), position(&s, clip).key_times().len()), (false, 2));
}

/// Named in the row of Position and in those of X and Y, a keyframe is changed once: a command does what it does to the
/// keyframe of Position alone, also where the curve of X or Y alone would come out another way.
#[test]
fn a_keyframe_named_in_position_and_in_x_and_y_is_changed_once() {
    let bezier = json!({"interpolation": "bezier"});
    let cases = [
        ("the way turns back", [[100.0, 200.0], [500.0, 300.0], [100.0, 500.0]], false, "effects.setInterpolation", bezier.clone()),
        ("a copy", [[0.0, 0.0], [100.0, 0.0], [200.0, 0.0]], true, "effects.moveKeyframes", json!({"delta": seconds(0.5).0, "copy": true})),
        ("past the next one", [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]], true, "effects.moveKeyframes", json!({"delta": seconds(1.5).0})),
    ];
    let mut wrong = Vec::new();
    for (case, places, smooth, command, more) in cases {
        let (mut s, clip) = moving_through(places);
        let effect = item(&s, clip).effects.iter().position(|e| e.effect == "motion").unwrap();
        let time = position(&s, clip).keyframes[1].time.0;
        let with = |params: &[&str], more: &Value| {
            let keys: Vec<Value> = params.iter().map(|param| json!({"clip": clip.0, "effect": effect, "param": param, "time": time})).collect();
            let mut p = json!({"keyframes": keys});
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            p
        };
        if smooth {
            s.execute("effects.setInterpolation", with(&["position"], &bezier)).unwrap();
            assert!(position(&s, clip).limb(1, HandleSide::In).unwrap().slope > 0.0, "{case}: premise");
        }
        let before = position(&s, clip);
        let alone = s.execute(command, with(&["position"], &more)).unwrap();
        let expected = position(&s, clip);
        assert_ne!(expected, before, "{case}: premise");
        s.undo();
        for rows in [["position", "position.x", "position.y"], ["position.y", "position.x", "position"]] {
            let undo = s.history.undo.len();
            let result = s.execute(command, with(&rows, &more)).unwrap();
            if position(&s, clip) != expected {
                wrong.push((case, rows, position(&s, clip).is_separated()));
            }
            assert_eq!(s.history.undo.len(), undo + 1);
            if command == "effects.moveKeyframes" {
                let picked: Vec<_> = result["keyframes"].as_array().unwrap().iter().map(|k| (k["param"].as_str().unwrap(), &k["time"])).collect();
                assert_eq!(picked, rows.map(|row| (row, &alone["keyframes"][0]["time"])), "{case}: all stay picked");
            }
            s.undo();
        }
    }
    assert!(wrong.is_empty(), "not as Position alone; the last field tells whether X and Y came apart: {wrong:#?}");
}

/// X named at a time at which Position is not gets a keyframe of its own, and a keyframe that is not there is refused
/// also beside one that is.
#[test]
fn x_named_at_another_time_than_position_comes_apart() {
    let (mut s, clip) = moving();
    let effect = item(&s, clip).effects.iter().position(|e| e.effect == "motion").unwrap();
    let keys: Vec<Tick> = position(&s, clip).key_times();
    let named = |param: &str, time: Tick| json!({"clip": clip.0, "effect": effect, "param": param, "time": time.0});
    let step = keys[1] - keys[0];
    // the second keyframe of X makes room for the first one, which moves with Position's; Y's second one is replaced
    for list in [
        vec![named("position", keys[0]), named("position.x", keys[1])],
        vec![named("position", keys[0]), named("position.x", keys[0]), named("position.x", keys[1])],
    ] {
        s.execute("effects.moveKeyframes", json!({"keyframes": list, "delta": step.0})).unwrap();
        let lane = |axis| position(&s, clip).axis(axis).unwrap().keyframes.iter().map(|k| (k.time, k.value.as_f64().unwrap())).collect::<Vec<_>>();
        assert!(position(&s, clip).is_separated());
        assert_eq!(lane(Axis::X), [(keys[1], 100.0), (keys[1] + step, 500.0), (keys[2], 900.0)], "{list:?}");
        assert_eq!(lane(Axis::Y), [(keys[1], 200.0), (keys[2], 250.0)], "{list:?}");
        s.undo();
    }

    s.execute("effects.deleteKeyframes", json!({"keyframes": [named("position.x", keys[1])]})).unwrap();
    let before = s.project.clone();
    let list = json!([named("position", keys[1]), named("position.x", keys[1])]);
    for (command, more) in
        [("effects.setInterpolation", json!({"interpolation": "hold"})), ("effects.moveKeyframes", json!({"delta": 1})), ("effects.deleteKeyframes", json!({}))]
    {
        let mut p = json!({"keyframes": list});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        assert!(s.execute(command, p).is_err(), "{command}: Y has a keyframe there, X has none");
        assert_eq!(s.project, before);
    }
}

/// Several keyframes changed by one command: one undo step and one change of the project, or none at all.
#[test]
fn a_list_of_keyframe_edits_is_made_as_one() {
    let (mut s, clip) = moving();
    let keys: Vec<i64> = position(&s, clip).keyframes.iter().map(|k| k.time.0).collect();
    let (before, undo, revision) = (s.project.clone(), s.history.undo.len(), s.revision);
    let edits = [json!({"mediaTime": keys[0], "value": [1.0, 2.0]}), json!({"mediaTime": keys[2], "value": [3.0, 4.0]})];
    s.execute("effects.setKeyframe", on(clip, "position", json!({"keys": edits}))).unwrap();
    let values: Vec<_> = position(&s, clip).keyframes.iter().map(|k| k.value.as_vec2().unwrap().x).collect();
    assert_eq!((values, s.history.undo.len(), s.revision), (vec![1.0, 500.0, 3.0], undo + 1, revision + 1));
    s.undo();
    assert_eq!(s.project, before);
    for bad in [json!([{"mediaTime": keys[0], "value": [1.0, 2.0]}, {"mediaTime": keys[0] + 1, "value": [1.0, 2.0]}]), json!([{"value": 3.0}]), json!(7)] {
        assert!(s.execute("effects.setKeyframe", on(clip, "position", json!({"keys": bad}))).is_err());
        assert_eq!(s.project, before);
    }
}

/// X and Y with keyframes beside the playhead's frame, at times of their own: `keyframe` finds each one.
#[test]
fn a_keyframe_asked_for_goes_into_the_one_each_coordinate_has_on_the_frame() {
    let (mut s, clip) = moving();
    let title = ClipId(s.execute("graphics.newText", json!({"text": "Title", "time": item(&s, clip).start.0})).unwrap()["clip"].as_u64().unwrap());
    let layer = item(&s, title).effects.iter().position(|e| e.effect == "graphic_text").unwrap();
    let motion = item(&s, clip).effects.iter().position(|e| e.effect == "motion").unwrap();
    let rate = s.sequence_rate();
    let frame = rate.snap(item(&s, clip).start + seconds(1.5));
    let read = |s: &Session, clip: ClipId, effect: usize| item(s, clip).effects[effect].param("position").unwrap().clone();
    for (clip, effect) in [(clip, motion), (title, layer)] {
        let at = |more: Value, param: &str| {
            let mut p = json!({"clip": clip.0, "effect": effect, "param": param, "keyframe": true});
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            p
        };
        for beside in [-0.4, 0.4] {
            s.execute("effects.setParam", at(json!({"value": [10.0, 20.0], "time": (frame + seconds(beside)).0}), "position")).unwrap();
        }
        s.execute("effects.setParam", at(json!({"value": 5.0, "time": (frame - seconds(0.004)).0}), "position.x")).unwrap();
        s.execute("effects.setParam", at(json!({"value": 6.0, "time": (frame + seconds(0.005)).0}), "position.y")).unwrap();
        s.execute("playhead.set", json!({"time": frame.0})).unwrap();
        let times = |s: &Session| Axis::ALL.map(|a| read(s, clip, effect).axis(a).unwrap().key_times());
        let was = times(&s);
        s.execute("effects.setParam", at(json!({"value": [71.0, 72.0]}), "position")).unwrap();
        assert_eq!(times(&s), was, "no keyframe beside another one");
        let p = read(&s, clip, effect);
        let here = item(&s, clip).effect_time_at(frame);
        assert!((p.vec2_at(here) - filmcraft_geom::Vec2::new(71.0, 72.0)).length() < 5.0, "{:?}", p.vec2_at(here));
        if effect == layer {
            let p = json!({"clip": clip.0, "layer": 0, "props": {"position": [81.0, 82.0]}, "keyframe": true});
            s.execute("graphics.set", p).unwrap();
            assert_eq!(times(&s), was, "graphics.set");
        }
    }
}

/// `interp` is for the keyframe the value makes: X gets one, Y has one there already and keeps its kind.
#[test]
fn the_kind_given_with_a_value_is_for_the_new_keyframe_of_that_coordinate() {
    use filmcraft_project::Interpolation;
    let (mut s, clip) = moving();
    let keys: Vec<i64> = position(&s, clip).keyframes.iter().map(|k| k.time.0).collect();
    s.execute("effects.deleteKeyframe", on(clip, "position.x", json!({"mediaTime": keys[1]}))).unwrap();
    let here = position(&s, clip).vec2_at(Tick(keys[1]));
    let at = item(&s, clip).start + (Tick(keys[1]) - item(&s, clip).source_in);
    s.execute("effects.setParam", on(clip, "position", json!({"value": [here.x + 40.0, here.y], "time": at.0, "interp": "hold"}))).unwrap();
    let kinds = |axis| position(&s, clip).axis(axis).unwrap().keyframes.iter().map(|k| k.interp).collect::<Vec<_>>();
    assert_eq!(kinds(Axis::X), [Interpolation::Linear, Interpolation::Hold, Interpolation::Linear]);
    assert_eq!(kinds(Axis::Y), [Interpolation::Linear; 3]);
}

/// Between two keyframes the curve of Opacity, of a mask's Feather and of Scale dips below 0, where 0 is shown. What is
/// stored from there is what was shown.
#[test]
fn what_is_kept_from_a_curve_is_the_value_it_showed() {
    let (mut s, clip) = moving();
    s.execute("masks.add", json!({"clip": clip.0, "effect": "opacity"})).unwrap();
    let start = item(&s, clip).start;
    let dip = start + seconds(1.5);
    s.execute("playhead.set", json!({"time": dip.0})).unwrap();
    let mt = item(&s, clip).effect_time_at(item(&s, clip).held_time(dip, s.sequence_rate()));
    for (effect, param, mask) in [("opacity", "opacity", false), ("motion", "scale", false), ("opacity", "feather", true)] {
        let on = |more: Value| {
            let mut p = json!({"clip": clip.0, "effect": effect, "param": param});
            if mask {
                p["mask"] = json!(0);
            }
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            p
        };
        for t in [1.0, 2.0] {
            let time = (start + seconds(t)).0;
            s.execute("effects.setParam", on(json!({"value": 5.0, "keyframe": true, "time": time, "interp": "bezier"}))).unwrap();
        }
        let read = |s: &Session| {
            let e = item(s, clip).effect(effect).unwrap().clone();
            if mask { e.masks[0].param(param) } else { e.param(param) }.unwrap().clone()
        };
        let first = read(&s).keyframes[0].time;
        let handle = json!({"mediaTime": first.0, "handle": {"side": "out", "length": seconds(0.5).0, "slope": -400.0}});
        s.execute("effects.setKeyframe", on(handle)).unwrap();
        assert!(read(&s).f64_at(mt) < -20.0, "{param}: the curve itself dips");
        if mask {
            let list = s.execute("masks.list", json!({})).unwrap();
            assert_eq!(list["masks"][0][param], 0.0, "{list}");
        }
        let index = item(&s, clip).effects.iter().position(|e| e.effect == effect).unwrap();
        let still = crate::presets::capture(item(&s, clip), &[index], "Still", "", None, mt, (1920, 1080)).effects.remove(0);
        let kept = if mask { still.masks[0].param(param) } else { still.param(param) }.unwrap().clone();
        assert_eq!((kept.is_animated(), kept.value), (false, ParamValue::Float(0.0)), "{param}: a preset without keyframes");
        s.execute("effects.addKeyframe", on(json!({}))).unwrap();
        assert_eq!(read(&s).keyframes[1].value, ParamValue::Float(0.0), "{param}: a keyframe added on it");
        s.undo();
        s.execute("effects.toggleAnimation", on(json!({}))).unwrap();
        assert_eq!((read(&s).is_animated(), read(&s).value), (false, ParamValue::Float(0.0)), "{param}: the stopwatch off");
    }
}
