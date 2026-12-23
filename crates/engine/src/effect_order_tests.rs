//! `effects.reorder`: an effect of a clip moves up or down among the clip's standard effects, so the picture is drawn
//! in the new order. Motion, Opacity and the other fixed effects keep their places (the renderer draws them after the
//! standard ones anyway), and so do graphic layers, which Arrange orders.

use super::*;
use filmcraft_media::{DemoScene, Generator, generators::GeneratorSource};
use filmcraft_project::{ClipId, Label, TrackItem};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND};
use serde_json::json;
use std::sync::Arc;

fn demo() -> Session {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s
}

fn first_clip(s: &Session) -> TrackItem {
    s.active_sequence().unwrap().video_tracks[0].items[0].clone()
}

fn ids(s: &Session, clip: ClipId) -> Vec<String> {
    s.active_sequence().unwrap().find_item(clip).unwrap().1.effects.iter().map(|e| e.effect.clone()).collect()
}

fn index_of(s: &Session, clip: ClipId, effect: &str) -> u64 {
    ids(s, clip).iter().position(|e| e == effect).unwrap() as u64
}

fn frame_at(s: &Session, t: Tick) -> filmcraft_render::Image {
    let provider = s.media.full_res_provider(s.project.clone(), s.services.clone());
    let opts = filmcraft_render::RenderOptions { scale: 0.25, ..Default::default() };
    filmcraft_render::render_sequence(&s.project, s.state.active_sequence.unwrap(), t, opts, &provider)
}

/// A clip with Levels that lift its blacks and then Invert: the lifted picture is inverted, and with Invert first the
/// inverted picture is lifted, which is another picture. Moving Invert above Levels changes the picture, in one undo
/// step that gives the same picture back; the fixed effects stay where they were, and the moved effect keeps its
/// settings and keyframes.
/// A small sequence with one drawn clip on V1, so its frames have a picture to change.
fn drawn_clip() -> Session {
    let mut s = Session::default();
    s.execute("file.newSequence", json!({"width": 128, "height": 72, "fps": 24})).unwrap();
    let source = GeneratorSource::new(Generator::Demo(DemoScene::Aurora), 128, 72, FrameRate::FPS_24, Tick(5 * TICKS_PER_SECOND));
    let item = crate::demo::add_generator(Arc::make_mut(&mut s.project), &s.media, source, "Drawn clip", Label::Iris, None);
    s.execute("timeline.place", json!({"item": item.0, "track": "V1"})).unwrap();
    s
}

#[test]
fn moving_an_effect_up_draws_it_first_in_one_undo_step() {
    let mut s = drawn_clip();
    let clip = first_clip(&s);
    let c = clip.id;
    s.execute("effects.apply", json!({"clips": [c.0], "effect": "levels"})).unwrap();
    s.execute("effects.apply", json!({"clips": [c.0], "effect": "invert"})).unwrap();
    s.execute("effects.setParam", json!({"clip": c.0, "effect": "levels", "param": "out_black", "value": 64.0})).unwrap();
    let at = clip.start + Tick(TICKS_PER_SECOND / 2);
    s.execute("effects.addKeyframe", json!({"clip": c.0, "effect": "invert", "param": "blend", "time": at.0, "value": 10.0})).unwrap();
    let before_ids = ids(&s, c);
    let fixed: Vec<(usize, String)> =
        before_ids.iter().enumerate().filter(|(_, e)| filmcraft_project::find_effect(e).is_some_and(|d| d.intrinsic)).map(|(i, e)| (i, e.clone())).collect();
    assert!(!fixed.is_empty(), "premise: the clip has fixed effects");
    let moved_before = s.active_sequence().unwrap().find_item(c).unwrap().1.effect("invert").unwrap().clone();
    let before = frame_at(&s, at);
    assert!(before.px.chunks(4).any(|p| p[..3] != before.px[..3]), "premise: the frame has a picture, not one flat colour");
    let steps = s.history.undo.len();

    let (from, to) = (index_of(&s, c, "invert"), index_of(&s, c, "levels"));
    let moved = s.execute("effects.reorder", json!({"clip": c.0, "from": from, "to": to})).unwrap();
    assert_eq!(moved["index"].as_u64(), Some(to), "{moved}");
    assert!(index_of(&s, c, "invert") < index_of(&s, c, "levels"), "Invert is above Levels now: {:?}", ids(&s, c));
    let after_ids = ids(&s, c);
    for (i, e) in &fixed {
        assert_eq!(&after_ids[*i], e, "a fixed effect keeps its place");
    }
    let moved_after = s.active_sequence().unwrap().find_item(c).unwrap().1.effect("invert").unwrap().clone();
    assert_eq!(moved_after, moved_before, "the moved effect keeps its settings and keyframes");
    assert_eq!(s.history.undo.len(), steps + 1, "one undo step");
    let after = frame_at(&s, at);
    assert_ne!(after.px, before.px, "the picture is drawn in the new order");

    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(ids(&s, c), before_ids, "Undo puts the order back");
    assert_eq!(frame_at(&s, at).px, before.px, "and the picture");
}

/// The selected effect stays selected where it moves to, also between two effects of the same kind.
#[test]
fn the_selected_effect_follows_its_move() {
    let mut s = demo();
    let c = first_clip(&s).id;
    for effect in ["gaussian_blur", "crop", "gaussian_blur"] {
        s.execute("effects.apply", json!({"clips": [c.0], "effect": effect})).unwrap();
    }
    s.execute("effects.setParam", json!({"clip": c.0, "effect": "gaussian_blur", "param": "blurriness", "value": 7.0})).unwrap();
    let first_blur = index_of(&s, c, "gaussian_blur");
    s.execute("effects.select", json!({"clip": c.0, "effect": first_blur})).unwrap();
    let last = ids(&s, c).len() as u64 - 1;
    s.execute("effects.reorder", json!({"clip": c.0, "from": first_blur, "to": last})).unwrap();
    let effects = s.active_sequence().unwrap().find_item(c).unwrap().1.effects.clone();
    let selected = s.state.selected_effect.as_ref().and_then(|sel| sel.index(&effects)).expect("still selected");
    assert_eq!(selected as u64, last, "the selection moved with the effect");
    assert_eq!(effects[selected].param("blurriness").unwrap().value.as_f64(), Some(7.0), "it is the blur that was moved");
}

/// A fixed effect does not move, a standard effect does not move into the fixed effects' places, a move to where the
/// effect is already leaves no undo step, and an index past the end is refused: none of them changes the project.
#[test]
fn moves_that_would_break_the_fixed_effects_or_do_nothing_are_refused() {
    let mut s = demo();
    let c = first_clip(&s).id;
    s.execute("effects.apply", json!({"clips": [c.0], "effect": "crop"})).unwrap();
    s.execute("effects.apply", json!({"clips": [c.0], "effect": "gaussian_blur"})).unwrap();
    let (motion, crop, blur) = (index_of(&s, c, "motion"), index_of(&s, c, "crop"), index_of(&s, c, "gaussian_blur"));
    let before = std::sync::Arc::clone(&s.project);
    let steps = s.history.undo.len();
    for (from, to) in [(motion, crop), (crop, motion), (crop, crop), (crop, 99), (99, crop)] {
        assert!(s.execute("effects.reorder", json!({"clip": c.0, "from": from, "to": to})).is_err(), "{from} -> {to} is refused");
    }
    assert!(std::sync::Arc::ptr_eq(&before, &s.project) && s.history.undo.len() == steps, "nothing changed");
    s.execute("effects.reorder", json!({"clip": c.0, "from": crop, "to": blur})).unwrap();
    assert!(index_of(&s, c, "crop") > index_of(&s, c, "gaussian_blur"), "a move down works");
}

/// Of two blurs, each with a mask, the selected mask stays on its own blur when either one moves past the other.
#[test]
fn the_selected_mask_follows_its_effect() {
    let mut s = demo();
    let c = first_clip(&s).id;
    for _ in 0..2 {
        s.execute("effects.apply", json!({"clips": [c.0], "effect": "gaussian_blur"})).unwrap();
    }
    let places: Vec<usize> = ids(&s, c).iter().enumerate().filter(|(_, e)| *e == "gaussian_blur").map(|(i, _)| i).collect();
    let (upper, lower) = (places[0], places[1]);
    for (effect, value) in [(upper, 7.0), (lower, 9.0)] {
        s.execute("effects.setParam", json!({"clip": c.0, "effect": effect, "param": "blurriness", "value": value})).unwrap();
        s.execute("masks.add", json!({"clip": c.0, "effect": effect, "shape": "ellipse"})).unwrap();
    }
    let selected = |s: &Session| {
        let mask = s.state.selected_mask.expect("a mask is selected");
        s.active_sequence().unwrap().find_item(c).unwrap().1.effects[mask.effect].param("blurriness").unwrap().value.as_f64()
    };
    assert_eq!(selected(&s), Some(9.0), "premise: the mask added last is selected");
    // the selected mask's effect moves up, then the other one does
    for (from, to) in [(lower, upper), (lower, upper), (upper, lower)] {
        s.execute("effects.reorder", json!({"clip": c.0, "from": from, "to": to})).unwrap();
        assert_eq!(selected(&s), Some(9.0), "{from} -> {to}");
    }
}

/// Undo and Redo of a move take the selected mask, or the selected effect, and a running mask track with their effect,
/// also between two effects of the same kind.
#[test]
fn undo_and_redo_of_a_move_take_the_selections_and_a_running_track_along() {
    for select_mask in [true, false] {
        let mut s = demo();
        let clip = first_clip(&s);
        let c = clip.id;
        for _ in 0..2 {
            s.execute("effects.apply", json!({"clips": [c.0], "effect": "gaussian_blur"})).unwrap();
        }
        let places: Vec<usize> = ids(&s, c).iter().enumerate().filter(|(_, e)| *e == "gaussian_blur").map(|(i, _)| i).collect();
        let (upper, lower) = (places[0], places[1]);
        for (effect, value) in [(upper, 7.0), (lower, 9.0)] {
            s.execute("effects.setParam", json!({"clip": c.0, "effect": effect, "param": "blurriness", "value": value})).unwrap();
            s.execute("masks.add", json!({"clip": c.0, "effect": effect, "shape": "ellipse"})).unwrap();
        }
        if select_mask {
            s.execute("masks.select", json!({"clip": c.0, "effect": upper, "mask": 0})).unwrap();
        } else {
            s.execute("effects.select", json!({"clip": c.0, "effect": upper})).unwrap();
        }
        s.execute("playhead.set", json!({"time": clip.start.0})).unwrap();
        s.execute("masks.track", json!({"clip": c.0, "effect": upper, "mask": 0})).unwrap();
        s.execute("effects.reorder", json!({"clip": c.0, "from": upper, "to": lower})).unwrap();

        // the blur each of them names
        let check = |s: &Session, when: &str| {
            let effects = &s.active_sequence().unwrap().find_item(c).unwrap().1.effects;
            let blur = |i: usize| effects[i].param("blurriness").unwrap().value.as_f64();
            if select_mask {
                assert_eq!(blur(s.state.selected_mask.expect("a mask is selected").effect), Some(7.0), "selected mask {when}");
            } else {
                let selected = s.state.selected_effect.as_ref().and_then(|sel| sel.index(effects)).expect("still selected");
                assert_eq!(blur(selected), Some(7.0), "selected effect {when}");
            }
            assert_eq!(blur(s.mask_jobs[0].target.effect), Some(7.0), "running track {when}");
        };
        check(&s, "after the move");
        // not `edit.undo`: a command first writes what the track has found, as its own undo step
        s.undo().unwrap();
        check(&s, "after Undo");
        s.redo().unwrap();
        check(&s, "after Redo");
        crate::masks::discard_jobs(&mut s);
    }
}

/// An effect applied in front of another (`before`), as a drop between two effects of Effect Controls does, lands there
/// in one undo step. The effects below it move down one place, and the selected mask and effect stay with theirs, through
/// Undo and Redo too.
#[test]
fn an_effect_applied_before_another_lands_there_in_one_undo_step() {
    let mut s = demo();
    let c = first_clip(&s).id;
    for value in [7.0, 9.0] {
        s.execute("effects.apply", json!({"clips": [c.0], "effect": "gaussian_blur"})).unwrap();
        let last = ids(&s, c).len() - 1;
        s.execute("effects.setParam", json!({"clip": c.0, "effect": last, "param": "blurriness", "value": value})).unwrap();
        s.execute("masks.add", json!({"clip": c.0, "effect": last, "shape": "ellipse"})).unwrap();
    }
    let lower = ids(&s, c).len() - 1;
    s.execute("effects.select", json!({"clip": c.0, "effect": lower})).unwrap();
    s.state.selected_mask = Some(crate::masks::MaskSel { clip: c, effect: lower, mask: 0 });
    let (before, undo) = (ids(&s, c), s.history.undo.len());

    let applied = s.execute("effects.apply", json!({"clips": [c.0], "effect": "gaussian_blur", "before": lower})).unwrap();
    assert_eq!(applied["applied"][0]["index"], json!(lower), "the answer says where it is");
    let check = |s: &Session, blurs: &[f64], when: &str| {
        let effects = &s.active_sequence().unwrap().find_item(c).unwrap().1.effects;
        let value = |i: usize| effects[i].param("blurriness").and_then(|p| p.value.as_f64());
        let shown: Vec<f64> = (0..effects.len()).filter_map(value).collect();
        assert_eq!(shown, blurs, "{when}");
        assert_eq!(value(s.state.selected_mask.expect("a mask is selected").effect), Some(9.0), "selected mask {when}");
        let selected = s.state.selected_effect.as_ref().and_then(|sel| sel.index(effects)).expect("still selected");
        assert_eq!(value(selected), Some(9.0), "selected effect {when}");
    };
    let new = filmcraft_project::find_effect("gaussian_blur").unwrap().instance().param("blurriness").unwrap().value.as_f64().unwrap();
    check(&s, &[7.0, new, 9.0], "applied");
    assert_eq!(s.history.undo.len(), undo + 1, "one undo step");
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(ids(&s, c), before);
    check(&s, &[7.0, 9.0], "after Undo");
    s.execute("edit.redo", json!({})).unwrap();
    check(&s, &[7.0, new, 9.0], "after Redo");
}

/// A preset's effects land together, in their order, in front of the effect named; a Color Grading preset too.
#[test]
fn presets_applied_before_an_effect_keep_their_effects_together() {
    let mut s = demo();
    let c = first_clip(&s).id;
    for effect in ["crop", "invert"] {
        s.execute("effects.apply", json!({"clips": [c.0], "effect": effect})).unwrap();
    }
    let two = [index_of(&s, c, "crop"), index_of(&s, c, "invert")];
    s.execute("presets.save", json!({"clip": c.0, "effects": two, "name": "Two effects"})).unwrap();
    for effect in two.into_iter().rev() {
        s.execute("effects.remove", json!({"clip": c.0, "index": effect})).unwrap();
    }
    for effect in ["levels", "tint"] {
        s.execute("effects.apply", json!({"clips": [c.0], "effect": effect})).unwrap();
    }
    let standard = |s: &Session| -> Vec<String> { ids(s, c).into_iter().filter(|e| filmcraft_project::find_effect(e).is_some_and(|d| !d.intrinsic)).collect() };
    s.execute("presets.apply", json!({"preset": "Two effects", "clips": [c.0], "before": index_of(&s, c, "tint")})).unwrap();
    assert_eq!(standard(&s), ["levels", "crop", "invert", "tint"]);
    s.execute("lumetri.applyPreset", json!({"name": "Neutral Mono", "clips": [c.0], "before": index_of(&s, c, "levels")})).unwrap();
    assert_eq!(standard(&s)[1..], ["levels", "crop", "invert", "tint"], "{:?}", standard(&s));
}

/// The place must be a standard effect of the one clip named: anything else is refused and changes nothing.
#[test]
fn an_effect_is_not_applied_before_a_fixed_effect_or_on_several_clips() {
    let mut s = demo();
    let items = &s.active_sequence().unwrap().video_tracks[0].items;
    let (c, other) = (items[0].id, items[1].id);
    s.execute("effects.apply", json!({"clips": [c.0], "effect": "crop"})).unwrap();
    let (project, crop, motion) = (s.project.clone(), index_of(&s, c, "crop"), index_of(&s, c, "motion"));
    for (clips, before) in [(vec![c.0], motion), (vec![c.0], 99), (vec![c.0, other.0], crop)] {
        for (command, name) in [("effects.apply", "effect"), ("lumetri.applyPreset", "name")] {
            let what = if name == "effect" { "tint" } else { "Neutral Mono" };
            s.execute(command, json!({name: what, "clips": clips, "before": before})).unwrap_err();
            assert!(Arc::ptr_eq(&s.project, &project), "{command} before {before} on {clips:?}");
        }
    }
}
