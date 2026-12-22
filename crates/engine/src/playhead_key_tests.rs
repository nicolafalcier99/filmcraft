//! The keyframe on the playhead's frame: the nearest of those that belong to it, whichever side of it.
use crate::Session;
use filmcraft_project::{ClipId, Param, ParamValue, TrackItem};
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

/// One parameter of a clip's effect or of a mask on it.
#[derive(Clone, Copy)]
struct Spot {
    clip: ClipId,
    effect: usize,
    param: &'static str,
    mask: bool,
}

impl Spot {
    fn read(self, s: &Session) -> Param {
        let e = &item(s, self.clip).effects[self.effect];
        if self.mask { e.masks[0].param(self.param) } else { e.param(self.param) }.unwrap().clone()
    }
    fn on(self, more: Value) -> Value {
        let mut v = json!({"clip": self.clip.0, "effect": self.effect, "param": self.param});
        if self.mask {
            v["mask"] = json!(0);
        }
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    }
}

/// The demo's first video clip and a title above it, both selected in turn by the tests, with `param` keyed 4 ms before
/// or after a frame and again a second later; the playhead stands on that frame.
fn keyed(on_title: bool, effect: &str, param: &'static str, values: Option<[Value; 2]>, before: bool) -> (Session, Spot, Tick) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let (first, rate) = (s.active_sequence().unwrap().video_tracks[0].items[0].id, s.sequence_rate());
    let clip = if on_title { ClipId(s.execute("graphics.newText", json!({"text": "Title", "time": 0})).unwrap()["clip"].as_u64().unwrap()) } else { first };
    s.execute("timeline.select", json!({"clips": [clip.0], "linked": false})).unwrap();
    let effect = item(&s, clip).effects.iter().position(|e| e.effect == effect).unwrap();
    let mask = effect_has_no(&s, clip, effect, param);
    if mask {
        s.execute("masks.add", json!({"clip": clip.0, "effect": effect})).unwrap();
    }
    let spot = Spot { clip, effect, param, mask };
    let frame = rate.tick_of(rate.frame_at(item(&s, clip).start) + 20);
    let at = if before { frame - NEAR } else { frame + NEAR };
    for (i, time) in [at, frame + Tick(filmcraft_time::TICKS_PER_SECOND)].into_iter().enumerate() {
        let value = values.as_ref().map_or(Value::Null, |v| v[i].clone());
        let more = if value.is_null() { json!({"time": time.0}) } else { json!({"time": time.0, "value": value}) };
        assert_eq!(s.execute("effects.addKeyframe", spot.on(more)).unwrap()["added"], true);
    }
    s.execute("playhead.set", json!({"time": frame.0})).unwrap();
    assert_eq!(spot.read(&s).key_times().len(), 2, "premise");
    (s, spot, frame)
}

/// `param` is one of a mask the effect does not have yet.
fn effect_has_no(s: &Session, clip: ClipId, effect: usize, param: &str) -> bool {
    item(s, clip).effects[effect].param(param).is_none()
}

/// Every command that sets a value at the playhead changes the keyframe beside the frame: none is added, none moves.
#[test]
fn every_edit_at_the_playhead_goes_into_the_key_beside_the_frame() {
    let points = || Some([json!([300.0, 200.0]), json!([700.0, 450.0])]);
    let numbers = || Some([json!(40.0), json!(80.0)]);
    type Case = (&'static str, bool, &'static str, &'static str, Option<[Value; 2]>, Value);
    let cases: [Case; 12] = [
        ("graphics.nudgeRight", false, "motion", "position", points(), json!({})),
        ("graphics.nudgeRight", true, "graphic_text", "position", points(), json!({})),
        ("graphics.alignFrame.left", false, "motion", "position", points(), json!({})),
        ("graphics.alignFrame.left", true, "graphic_text", "position", points(), json!({})),
        ("graphics.moveLayers", true, "graphic_text", "position", points(), json!({"delta": [5.0, 6.0]})),
        ("graphics.set", true, "graphic_text", "scale", numbers(), json!({"props": {"scale": 55.0}})),
        ("graphics.set", true, "graphic_text", "scale", numbers(), json!({"props": {"scale": 55.0}, "keyframe": true})),
        ("graphics.fontSizeUp", true, "graphic_text", "size", numbers(), json!({})),
        ("effects.reset", false, "motion", "scale", numbers(), json!({})),
        ("effects.resetParam", false, "motion", "scale", numbers(), json!({"effect": "motion", "param": "scale"})),
        ("masks.set", false, "opacity", "feather", numbers(), json!({"effect": "opacity", "mask": 0, "feather": 33.0})),
        ("masks.translate", false, "opacity", "path", None, json!({"effect": "opacity", "mask": 0, "delta": [5.0, 6.0]})),
    ];
    for (command, on_title, effect, param, values, params) in cases {
        for before in [true, false] {
            let what = format!("{command} of {effect} {param}, before {before}");
            let (mut s, spot, _) = keyed(on_title, effect, param, values.clone(), before);
            let was = spot.read(&s);
            let mut params = params.clone();
            if !command.contains("nudge") && !command.contains("font") {
                params["clip"] = json!(spot.clip.0);
            }
            if command == "effects.reset" {
                params["index"] = json!(spot.effect);
            }
            s.execute(command, params).unwrap_or_else(|e| panic!("{what}: {e}"));
            let now = spot.read(&s);
            assert_eq!(now.key_times(), was.key_times(), "{what}: no key more, and none moves");
            assert_ne!(now.keyframes[0].value, was.keyframes[0].value, "{what}: its value changes");
            assert_eq!(now.keyframes[1], was.keyframes[1], "{what}: the other one stays");
        }
    }
}

/// The key beside the frame has another value than the one shown on the frame. A step moves the key's own value, so the
/// step back gives the first one again.
#[test]
fn a_step_and_the_step_back_give_the_first_value_again() {
    let points = || Some([json!([300.0, 200.0]), json!([700.0, 450.0])]);
    let numbers = || Some([json!(40.0), json!(80.0)]);
    let moved = |d: f64| ("graphics.moveLayers", json!({"delta": [d, 2.0 * d]}));
    type Case = (bool, &'static str, &'static str, Option<[Value; 2]>, [(&'static str, Value); 2]);
    let cases: [Case; 5] = [
        (false, "motion", "position", points(), [("graphics.nudgeRight", json!({})), ("graphics.nudgeLeft", json!({}))]),
        (true, "graphic_text", "position", points(), [("graphics.nudgeUp5", json!({})), ("graphics.nudgeDown5", json!({}))]),
        (true, "graphic_text", "position", points(), [moved(7.0), moved(-7.0)]),
        (true, "graphic_text", "size", numbers(), [("graphics.fontSizeUp", json!({})), ("graphics.fontSizeDown", json!({}))]),
        (true, "graphic_text", "leading", numbers(), [("graphics.leadingUp", json!({})), ("graphics.leadingDown", json!({}))]),
    ];
    for (on_title, effect, param, values, [there, back]) in cases {
        for before in [true, false] {
            for apart in [false, true] {
                if apart && param != "position" {
                    continue;
                }
                let what = format!("{} of {effect} {param}, before {before}, apart {apart}", there.0);
                let (mut s, spot, _) = keyed(on_title, effect, param, values.clone(), before);
                if apart {
                    s.edit_sequence("test", |q, _, _| {
                        assert!(q.find_item_mut(spot.clip).unwrap().1.effects[spot.effect].param_mut(param).unwrap().separate());
                        Ok(())
                    })
                    .unwrap();
                }
                let was = spot.read(&s);
                let first = |p: &Param| match p.value_at(p.key_times()[0]) {
                    ParamValue::Vec2(v) => vec![v.x, v.y],
                    v => vec![v.as_f64().unwrap()],
                };
                s.execute(there.0, there.1.clone()).unwrap_or_else(|e| panic!("{what}: {e}"));
                assert_ne!(first(&spot.read(&s)), first(&was), "{what}");
                s.execute(back.0, back.1.clone()).unwrap();
                let now = spot.read(&s);
                assert_eq!(now.key_times(), was.key_times(), "{what}");
                assert!(first(&now).iter().zip(first(&was)).all(|(a, b)| (a - b).abs() < 1e-9), "{what}: {:?} {:?}", first(&now), first(&was));
            }
        }
    }
}

/// The Program monitor's boxes say where they take what is shown (`fromShown`): the key beside the frame goes as far. A
/// number typed into a field is the key's new value; the coordinate of a point that nobody typed stays the key's own.
#[test]
fn a_drag_moves_the_key_by_its_way_and_a_typed_coordinate_leaves_the_other_one() {
    for (on_title, effect) in [(false, "motion"), (true, "graphic_text")] {
        let (mut s, spot, frame) = keyed(on_title, effect, "position", Some([json!([300.0, 200.0]), json!([700.0, 450.0])]), true);
        let own = |s: &Session| spot.read(s).keyframes[0].value.as_vec2().unwrap();
        let shown = |s: &Session| spot.read(s).vec2_at(item(s, spot.clip).effect_time_at(frame));
        let was = shown(&s);
        assert!(was.x > 300.5 && was.y > 200.5, "premise: another value than the key's {was:?}");
        let set = |s: &mut Session, value: Value, from_shown: bool| {
            let p = if on_title {
                json!({"clip": spot.clip.0, "layer": 0, "props": {"position": value}, "fromShown": from_shown})
            } else {
                spot.on(json!({"value": value, "fromShown": from_shown}))
            };
            s.execute(if on_title { "graphics.set" } else { "effects.setParam" }, p).unwrap();
        };
        set(&mut s, json!([was.x + 50.0, was.y - 20.0]), true);
        assert!((own(&s) - filmcraft_geom::Vec2::new(350.0, 180.0)).length() < 1e-9, "{:?}", own(&s));
        let was = shown(&s);
        set(&mut s, json!([900.0, was.y]), false);
        assert_eq!(own(&s), filmcraft_geom::Vec2::new(900.0, own(&s).y));
        assert!((own(&s).y - 180.0).abs() < 1e-9, "Y stays: {:?}", own(&s));
        assert_eq!(spot.read(&s).key_times().len(), 2);
    }
    // the key's own value stops at the end of the range, as a typed one does
    let (mut s, spot, _) = keyed(false, "opacity", "opacity", Some([json!(98.0), json!(40.0)]), true);
    s.execute("effects.setParam", spot.on(json!({"value": 100.0, "fromShown": true}))).unwrap();
    assert_eq!(spot.read(&s).keyframes[0].value, ParamValue::Float(100.0));
}

/// A field of one coordinate gives the other one, through its whole drag, as it was shown when the drag began. The
/// keyframe beside the frame keeps its own, also where slopes make the way to it depend on both.
#[test]
fn a_drag_of_one_coordinate_never_moves_the_other_one() {
    for (on_title, effect) in [(false, "motion"), (true, "graphic_text")] {
        for (i, sloped) in [(0, true), (1, true), (0, false)] {
            let what = format!("{effect}, coordinate {i}, slopes {sloped}");
            let (mut s, spot, frame) = keyed(on_title, effect, "position", Some([json!([400.0, 200.0]), json!([800.0, 400.0])]), false);
            s.edit_sequence("test", |q, _, _| {
                let it = q.find_item_mut(spot.clip).unwrap().1;
                let early = it.effect_time_at(frame) - Tick(filmcraft_time::TICKS_PER_SECOND / 2);
                let prm = it.effects[spot.effect].param_mut("position").unwrap();
                prm.put_keyframe(early, ParamValue::Vec2(filmcraft_geom::Vec2::new(0.0, 0.0)));
                if sloped {
                    prm.set_interpolations(&[0, 1], filmcraft_project::Interpolation::Bezier);
                }
                Ok(())
            })
            .unwrap();
            let own = |s: &Session| {
                let v = spot.read(s).keyframes[1].value.as_vec2().unwrap();
                [v.x, v.y]
            };
            let shown = spot.read(&s).vec2_at(item(&s, spot.clip).effect_time_at(frame));
            let (was, steps) = (own(&s), s.history.undo.len());
            assert_ne!([shown.x, shown.y], was, "the premise, {what}");
            for update in 0..30 {
                let mut value = [shown.x, shown.y];
                value[i] += f64::from(update);
                let mut p = if on_title {
                    json!({"clip": spot.clip.0, "layer": 0, "props": {"position": value}, "merge": true})
                } else {
                    spot.on(json!({"value": value, "merge": true}))
                };
                p["begin"] = json!(update == 0);
                s.execute(if on_title { "graphics.set" } else { "effects.setParam" }, p).unwrap();
                assert_eq!(own(&s)[1 - i], was[1 - i], "{what}, update {update}");
                assert!(update == 0 || own(&s)[i] == value[i], "{what}, update {update}");
            }
            assert_eq!(s.history.undo.len(), steps + 1, "{what}");
        }
    }
}

/// Text typed into the keyframe beside the frame, a letter at a time: the letters that were there keep their styles.
#[test]
fn typing_into_the_key_beside_the_frame_keeps_the_styles_on_their_letters() {
    let (mut s, spot, _) = keyed(true, "graphic_text", "text", Some([json!("Later"), json!("Last")]), false);
    s.edit_sequence("test", |q, _, _| {
        let it = q.find_item_mut(spot.clip).unwrap().1;
        let prm = it.effects[spot.effect].param_mut("text").unwrap();
        let first = prm.keyframes[0].time - Tick(filmcraft_time::TICKS_PER_SECOND / 4);
        prm.put_keyframe(first, ParamValue::Text("Old".into()));
        Ok(())
    })
    .unwrap();
    // the last letter of what is shown
    s.execute("graphics.setCharStyle", json!({"clip": spot.clip.0, "layer": 0, "start": 2, "end": 3, "style": {"bold": true}})).unwrap();
    for (i, text) in ["xOld", "xyOld", "xyzOld"].into_iter().enumerate() {
        s.execute("graphics.setText", json!({"clip": spot.clip.0, "layer": 0, "text": text, "merge": "typing", "begin": i == 0})).unwrap();
        assert_eq!(spot.read(&s).keyframes[1].value, ParamValue::Text(text.into()));
        let runs = &item(&s, spot.clip).effects[spot.effect].layer.as_ref().unwrap().runs;
        let bold: Vec<bool> = (0..text.len()).map(|at| filmcraft_project::graphic_design::char_style_at(runs, at).faux_bold == Some(true)).collect();
        assert_eq!(bold, (0..text.len()).map(|at| at == text.len() - 1).collect::<Vec<_>>(), "{text}: {runs:?}");
    }
}

/// The text of the keyframe beside the frame can be longer than the one shown: its letters take styles too, and none is
/// cut off by a style for others. Typing that goes on after another edit says what text it goes on from.
#[test]
fn styles_count_in_the_text_of_the_key_beside_the_frame() {
    let (mut s, spot, _) = keyed(true, "graphic_text", "text", Some([json!("Later"), json!("Last")]), false);
    s.edit_sequence("test", |q, _, _| {
        let it = q.find_item_mut(spot.clip).unwrap().1;
        let prm = it.effects[spot.effect].param_mut("text").unwrap();
        let first = prm.keyframes[0].time - Tick(filmcraft_time::TICKS_PER_SECOND / 4);
        prm.put_keyframe(first, ParamValue::Text("Old".into()));
        Ok(())
    })
    .unwrap();
    let on = |more: Value| {
        let mut p = json!({"clip": spot.clip.0, "layer": 0});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let bold = |s: &Session| -> Vec<(usize, usize)> {
        let runs = item(s, spot.clip).effects[spot.effect].layer.as_ref().map_or(Vec::new(), |x| x.runs.clone());
        runs.iter().filter(|r| r.style.faux_bold == Some(true)).map(|r| (r.start, r.end)).collect()
    };
    s.execute("graphics.setCharStyle", on(json!({"start": 4, "end": 5, "style": {"bold": true}}))).unwrap();
    assert_eq!(bold(&s), [(4, 5)]);
    s.execute("graphics.setCharStyle", on(json!({"start": 0, "end": 1, "style": {"italic": true}}))).unwrap();
    assert_eq!(bold(&s), [(4, 5)], "a style for the first letter leaves the last one");
    assert!(s.execute("graphics.setCharStyle", on(json!({"start": 5, "end": 9, "style": {"bold": true}}))).is_err(), "past both texts");
    s.execute("graphics.setText", on(json!({"text": "xLater", "from": "Later"}))).unwrap();
    assert_eq!(bold(&s), [(5, 6)]);
    s.execute("graphics.set", on(json!({"props": {"fill_color": "#ff0000"}}))).unwrap();
    s.execute("graphics.setText", on(json!({"text": "xyLater", "from": "xLater", "merge": "typing"}))).unwrap();
    assert_eq!(bold(&s), [(6, 7)]);
}

/// Without any time the kind of keyframe changes on the playhead's frame, where the button finds it.
#[test]
fn the_kind_of_the_key_beside_the_frame_changes_without_a_time() {
    for before in [true, false] {
        let (mut s, spot, _) = keyed(false, "motion", "scale", Some([json!(40.0), json!(80.0)]), before);
        s.execute("effects.setInterpolation", spot.on(json!({"interpolation": "hold"}))).unwrap();
        let kinds: Vec<_> = spot.read(&s).keyframes.iter().map(|k| k.interp).collect();
        assert_eq!(kinds, [filmcraft_project::Interpolation::Hold, filmcraft_project::Interpolation::Linear]);
    }
}

/// A drag of what is shown takes the key beside the frame exactly as far, also while a held key before it keeps the
/// picture still: each update says where the drag is by now, not how much further.
#[test]
fn a_drag_past_a_held_key_ends_its_own_way_from_the_keys_value() {
    let points = || Some([json!([300.0, 200.0]), json!([700.0, 450.0])]);
    for (on_title, effect, param) in [(false, "motion", "position"), (true, "graphic_text", "position"), (true, "graphic_shape", "corner_radius")] {
        for apart in [false, true] {
            if apart && param != "position" {
                continue;
            }
            let what = format!("{effect} {param}, apart {apart}");
            let (mut s, spot, frame) = if effect == "graphic_shape" { held_corner_radius() } else { keyed(on_title, effect, param, points(), false) };
            s.edit_sequence("test", |q, _, _| {
                let it = q.find_item_mut(spot.clip).unwrap().1;
                let early = it.effect_time_at(frame) - Tick(filmcraft_time::TICKS_PER_SECOND / 4);
                let prm = it.effects[spot.effect].param_mut(param).unwrap();
                let first = if param == "position" { ParamValue::Vec2(filmcraft_geom::Vec2::new(100.0, 90.0)) } else { ParamValue::Float(10.0) };
                prm.put_keyframe(early, first);
                prm.interpolate_at(&[early], filmcraft_project::Interpolation::Hold);
                if apart {
                    assert!(prm.separate());
                }
                Ok(())
            })
            .unwrap();
            let own = |s: &Session| {
                let p = spot.read(s);
                match p.value_at(p.key_times()[1]) {
                    ParamValue::Vec2(v) => vec![v.x, v.y],
                    v => vec![v.as_f64().unwrap()],
                }
            };
            let shown = match spot.read(&s).value_at(item(&s, spot.clip).effect_time_at(frame)) {
                ParamValue::Vec2(v) => vec![v.x, v.y],
                v => vec![v.as_f64().unwrap()],
            };
            let (was, steps) = (own(&s), s.history.undo.len());
            let first = spot.read(&s);
            assert_ne!(was, shown, "premise, {what}");
            for (i, way) in [[4.0, 0.0], [9.0, 3.0], [9.0, 3.0], [0.0, 7.0], [6.0, 0.0]].into_iter().enumerate() {
                let to: Vec<f64> = shown.iter().zip(way).map(|(v, d)| v + d).collect();
                let value = if to.len() == 2 { json!(to) } else { json!(to[0]) };
                let mut p = if on_title {
                    json!({"clip": spot.clip.0, "layer": 0, "props": {param: value}, "fromShown": true, "merge": true})
                } else {
                    spot.on(json!({"value": value, "fromShown": true, "merge": true}))
                };
                p["begin"] = json!(i == 0);
                s.execute(if on_title { "graphics.set" } else { "effects.setParam" }, p).unwrap();
                let far = own(&s).iter().zip(&was).map(|(a, b)| a - b).zip(way).all(|(d, w)| (d - w).abs() < 1e-9);
                assert!(far, "{what}, update {i}: {:?} from {was:?} by {way:?}", own(&s));
            }
            assert_eq!(spot.read(&s).key_times(), first.key_times(), "{what}");
            assert_eq!(s.history.undo.len(), steps + 1, "{what}");
            s.undo();
            assert_eq!(spot.read(&s), first, "{what}");
        }
    }
}

/// A rectangle whose corner radius has a key 4 ms after the playhead's frame and one a second later.
fn held_corner_radius() -> (Session, Spot, Tick) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let made = s.execute("graphics.newRectangle", json!({"time": 0})).unwrap();
    let clip = ClipId(made["clip"].as_u64().unwrap());
    let effect = item(&s, clip).effects.iter().position(|e| e.effect == "graphic_shape").unwrap();
    let spot = Spot { clip, effect, param: "corner_radius", mask: false };
    let rate = s.sequence_rate();
    let frame = rate.tick_of(rate.frame_at(item(&s, clip).start) + 20);
    for (time, value) in [(frame + NEAR, 40.0), (frame + Tick(filmcraft_time::TICKS_PER_SECOND), 80.0)] {
        s.execute("effects.addKeyframe", spot.on(json!({"time": time.0, "value": value}))).unwrap();
    }
    s.execute("playhead.set", json!({"time": frame.0})).unwrap();
    (s, spot, frame)
}

/// The range that a new value is held to counts for a keyframe set anew, alone or as one of several.
#[test]
fn a_keyframe_is_not_set_outside_the_range() {
    let (mut s, spot, _) = keyed(false, "motion", "scale", Some([json!(40.0), json!(80.0)]), false);
    let def = filmcraft_project::find_effect("motion").unwrap().param("scale").unwrap();
    let (min, max) = def.range().expect("premise: a range");
    let (was, steps) = (spot.read(&s), s.history.undo.len());
    let [a, b] = was.key_times()[..] else { panic!("premise") };
    for value in [max + 1.0, min - 1.0] {
        let one = s.execute("effects.setKeyframe", spot.on(json!({"mediaTime": a.0, "value": value})));
        let message = one.expect_err("out of range").to_string();
        assert!(message.contains("must be between"), "{message}");
        let several = json!([{"mediaTime": a.0, "value": 50.0}, {"mediaTime": b.0, "value": value}]);
        assert!(s.execute("effects.setKeyframe", spot.on(json!({"keys": several}))).is_err());
        let moved = spot.on(json!({"mediaTime": a.0, "to": a.0 + 1, "value": value}));
        assert!(s.execute("effects.moveKeyframe", moved).is_err(), "nor by a move that brings a value");
    }
    assert_eq!((spot.read(&s), s.history.undo.len()), (was, steps), "none of them changed anything");
    s.execute("effects.setKeyframe", spot.on(json!({"mediaTime": a.0, "value": max}))).unwrap();
    assert_eq!(spot.read(&s).keyframes[0].value, ParamValue::Float(max));
}

/// An imported timeline can carry a level Volume does not take from anyone: 20 dB, or -300 dB. Such a keyframe moves in
/// time and keeps its level, also when the same drag changed the level before; a new level past the range is refused.
#[test]
fn a_keyframe_past_the_range_moves_in_time_and_keeps_its_level() {
    for far in [20.0, -300.0] {
        let (mut s, clip, rate) = music(1.0, false);
        let start = item(&s, clip).start;
        for (seconds, value) in [(1, -6.0), (3, -9.0)] {
            let time = start.0 + seconds * filmcraft_time::TICKS_PER_SECOND;
            s.execute("effects.addKeyframe", level(clip, json!({"time": time, "value": value}))).unwrap();
        }
        let seq = s.state.active_sequence.unwrap();
        let (_, it) = std::sync::Arc::make_mut(&mut s.project).sequence_mut(seq).unwrap().find_item_mut(clip).unwrap();
        it.effect_mut("volume").unwrap().param_mut("level").unwrap().keyframes[0].value = ParamValue::Float(far);
        let (was, steps) = (keys(&s, clip), s.history.undo.len());
        let (from, frame) = (was[0].0, rate.frame_duration());
        let to = |n: i64| Tick(from.0 + n * frame.0);

        s.execute("effects.moveKeyframe", level(clip, json!({"mediaTime": from.0, "to": to(1).0, "value": far}))).unwrap();
        assert_eq!(keys(&s, clip), [(to(1), far), was[1]], "{far}: in time only");
        s.undo();

        // one drag: in time, then to a level of its own, then back to the level it had
        for (i, value) in [far, 5.0, far].into_iter().enumerate() {
            let n = i as i64;
            let step = json!({"mediaTime": to(n).0, "to": to(n + 1).0, "value": value, "merge": "drag", "begin": i == 0});
            s.execute("effects.moveKeyframe", level(clip, step)).unwrap();
            assert_eq!(keys(&s, clip), [(to(n + 1), value), was[1]], "{far}: update {i}");
        }
        assert_eq!(s.history.undo.len(), steps + 1);
        s.undo();
        assert_eq!(keys(&s, clip), was);

        // the level of a keyframe is no leave for another keyframe, nor for a level still further out
        for (at, value) in [(from, far * 1.5), (was[1].0, far)] {
            let refused = s.execute("effects.moveKeyframe", level(clip, json!({"mediaTime": at.0, "to": at.0 + frame.0, "value": value})));
            assert!(refused.expect_err("out of range").to_string().contains("must be between"));
        }
        assert_eq!(keys(&s, clip), was, "{far}");
    }
}

/// The numbers of a mask have a range too, and both commands refuse one outside it; the path has none.
#[test]
fn a_masks_numbers_are_not_set_outside_their_range() {
    for (param, outside) in [("opacity", [150.0, -1.0]), ("feather", [10_001.0, -1.0]), ("expansion", [10_001.0, -10_001.0])] {
        let (mut s, spot, _) = keyed(false, "opacity", if param == "opacity" { "feather" } else { param }, Some([json!(40.0), json!(80.0)]), false);
        let spot = Spot { param, mask: true, ..spot };
        if param == "opacity" {
            s.execute("effects.addKeyframe", spot.on(json!({}))).unwrap();
        }
        let (was, steps) = (spot.read(&s), s.history.undo.len());
        let key = was.key_times()[0].0;
        for value in outside {
            for (command, more) in [
                ("effects.setParam", json!({"value": value})),
                ("effects.setParam", json!({"value": value, "keyframe": true, "time": 0})),
                ("effects.setKeyframe", json!({"mediaTime": key, "value": value})),
            ] {
                let refused = s.execute(command, spot.on(more)).expect_err(command).to_string();
                assert!(refused.contains("must be between"), "{command} {param} {value}: {refused}");
            }
        }
        assert_eq!((spot.read(&s), s.history.undo.len()), (was, steps), "{param}: none of them changed anything");
        s.execute("effects.setKeyframe", spot.on(json!({"mediaTime": key, "value": 60.0}))).unwrap();
        assert_eq!(spot.read(&s).keyframes[0].value, ParamValue::Float(60.0), "{param}");
    }
    let (mut s, spot, _) = keyed(false, "opacity", "path", None, false);
    let path = |x: f64| json!({"closed": true, "vertices": [{"p": [x, 0.0]}, {"p": [x + 50.0, 0.0]}, {"p": [x, 50.0]}]});
    let key = spot.read(&s).key_times()[0].0;
    for (command, more, x) in [("effects.setParam", json!({}), 10.0), ("effects.setKeyframe", json!({"mediaTime": key}), 20.0)] {
        let mut p = spot.on(more);
        p["value"] = path(x);
        s.execute(command, p).unwrap();
        assert_eq!(spot.read(&s).keyframes[0].value.as_path().unwrap().vertices[0].p.x, x, "{command}");
    }
}
