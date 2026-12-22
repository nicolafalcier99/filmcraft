//! Drags of values in the panels while the keyframe of the playhead's frame stands a few milliseconds beside it: the
//! field shows the value on the frame, the drag writes into that keyframe, and it goes on to the end.

use crate::support::{Drive, Launch, builder, demo_session, driver, reveal_in_effect_controls};
use filmcraft_project::{ClipId, Interpolation, Param, ParamValue, TrackItem, gtemplate};
use filmcraft_time::{TICKS_PER_SECOND, Tick};
use serde_json::json;

driver!(Driver);

const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// A control that sets one parameter by a drag.
struct Control {
    /// The automation id of what is dragged, and how far.
    id: &'static str,
    by: egui::Vec2,
    on: On,
    effect: &'static str,
    param: &'static str,
    /// What the control shows on the frame, and how much more the keyframe beside it has.
    shown: &'static [f64],
    more: &'static [f64],
    /// Brings the control on screen.
    open: fn(&mut Driver, u64),
}

#[derive(Clone, Copy, PartialEq)]
enum On {
    Video,
    Audio,
    Title,
    /// A title made from a template that has a slider for its scale, and its position and text.
    Template,
}

fn effect_controls(d: &mut Driver, id: &str) {
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    d.frames(3);
    reveal_in_effect_controls(d, id, Driver::expect_rect);
}

fn properties(d: &mut Driver, _: u64) {
    d.ok("ui.panel.show", json!({"panel": "Properties"}));
    d.frames(3);
}

fn clip_mixer(d: &mut Driver, _: u64) {
    d.ok("ui.panel.show", json!({"panel": "AudioClipMixer"}));
    d.frames(3);
}

fn lumetri(d: &mut Driver, _: u64) {
    d.ok("ui.set", json!({"workspace": "Color"}));
    d.frames(3);
}

fn fx_editor(d: &mut Driver, clip: u64) {
    let index = d.item(clip).effects.iter().position(|e| e.effect == "parametric_eq").unwrap();
    let ctx = d.harness.ctx.clone();
    filmcraft_ui_egui::panels::audio_fx_editor::open(d.app(), &ctx, filmcraft_ui_egui::panels::audio_fx_editor::FxTarget::Clip { clip, index });
    d.frames(4);
}

const CONTROLS: [Control; 16] = [
    Control {
        id: "effectControls.motion.scale",
        by: egui::vec2(40.0, 0.0),
        on: On::Video,
        effect: "motion",
        param: "scale",
        shown: &[80.0],
        more: &[1.0],
        open: |d, _| effect_controls(d, "effectControls.motion.scale"),
    },
    Control {
        id: "effectControls.motion.rotation",
        by: egui::vec2(-40.0, 0.0),
        on: On::Video,
        effect: "motion",
        param: "rotation",
        shown: &[10.0],
        more: &[1.0],
        open: |d, _| effect_controls(d, "effectControls.motion.rotation"),
    },
    Control {
        id: "effectControls.motion.position.x",
        by: egui::vec2(40.0, 0.0),
        on: On::Video,
        effect: "motion",
        param: "position",
        shown: &[900.0, 500.0],
        more: &[3.0, -2.0],
        open: |d, _| effect_controls(d, "effectControls.motion.position.x"),
    },
    Control {
        id: "properties.motion.scale.value",
        by: egui::vec2(40.0, 0.0),
        on: On::Video,
        effect: "motion",
        param: "scale",
        shown: &[80.0],
        more: &[1.0],
        open: properties,
    },
    Control {
        id: "lumetri.param.temperature.track",
        by: egui::vec2(30.0, 0.0),
        on: On::Video,
        effect: "lumetri",
        param: "temperature",
        shown: &[5.0],
        more: &[1.0],
        open: lumetri,
    },
    Control {
        id: "program.mask.vertex.0",
        by: egui::vec2(20.0, -30.0),
        on: On::Video,
        effect: "opacity",
        param: "path",
        shown: &[600.0, 300.0, 900.0, 300.0, 900.0, 700.0, 600.0, 700.0],
        more: &[2.0; 8],
        open: |d, _| d.frames(3),
    },
    Control {
        id: "program.mask.offset.0",
        by: egui::vec2(0.0, -30.0),
        on: On::Video,
        effect: "opacity",
        param: "feather",
        shown: &[60.0],
        more: &[1.0],
        open: |d, _| d.frames(3),
    },
    Control {
        id: "graphics.prop.scale",
        by: egui::vec2(40.0, 0.0),
        on: On::Title,
        effect: "graphic_text",
        param: "scale",
        shown: &[80.0],
        more: &[1.0],
        open: properties,
    },
    Control {
        id: "graphics.prop.position.x",
        by: egui::vec2(40.0, 0.0),
        on: On::Title,
        effect: "graphic_text",
        param: "position",
        shown: &[900.0, 500.0],
        more: &[3.0, -2.0],
        open: properties,
    },
    Control {
        id: "gfxTemplates.control.scale",
        by: egui::vec2(20.0, 0.0),
        on: On::Template,
        effect: "graphic_text",
        param: "scale",
        shown: &[80.0],
        more: &[1.0],
        open: properties,
    },
    Control {
        id: "gfxTemplates.control.position.x",
        by: egui::vec2(40.0, 0.0),
        on: On::Template,
        effect: "graphic_text",
        param: "position",
        shown: &[900.0, 500.0],
        more: &[3.0, -2.0],
        open: properties,
    },
    Control {
        id: "clipMixer.A1.fader",
        by: egui::vec2(0.0, 40.0),
        on: On::Audio,
        effect: "volume",
        param: "level",
        shown: &[-8.0],
        more: &[0.5],
        open: clip_mixer,
    },
    Control {
        id: "clipMixer.A1.pan",
        by: egui::vec2(20.0, -20.0),
        on: On::Audio,
        effect: "panner",
        param: "balance",
        shown: &[5.0],
        more: &[1.0],
        open: clip_mixer,
    },
    Control {
        id: "clipMixer.A1.value",
        by: egui::vec2(-20.0, 0.0),
        on: On::Audio,
        effect: "volume",
        param: "level",
        shown: &[-8.0],
        more: &[0.5],
        open: clip_mixer,
    },
    Control {
        id: "fxEditor.parametric_eq.param.master_gain.track",
        by: egui::vec2(30.0, 0.0),
        on: On::Audio,
        effect: "parametric_eq",
        param: "master_gain",
        shown: &[2.0],
        more: &[0.4],
        open: fx_editor,
    },
    Control {
        id: "fxEditor.parametric_eq.node.b1",
        by: egui::vec2(0.0, -30.0),
        on: On::Audio,
        effect: "parametric_eq",
        param: "b1_gain",
        shown: &[2.0],
        more: &[0.4],
        open: fx_editor,
    },
];

/// The numbers of a value, of a path its corners.
fn numbers(value: &ParamValue) -> Vec<f64> {
    match value {
        ParamValue::Float(v) => vec![*v],
        ParamValue::Vec2(v) => vec![v.x, v.y],
        ParamValue::Path(path) => path.vertices.iter().flat_map(|v| [v.p.x, v.p.y]).collect(),
        other => panic!("{other:?}"),
    }
}

impl Driver {
    fn item(&self, clip: u64) -> TrackItem {
        self.harness.state().session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.clone()
    }

    fn param(&self, clip: u64, control: &Control) -> Param {
        let it = self.item(clip);
        let e = it.effect(control.effect).unwrap();
        e.param(control.param).or_else(|| e.masks.first()?.param(control.param)).unwrap().clone()
    }

    /// Makes the title `clip` one that came from a template with a control for each of three of its parameters.
    fn link_template(&mut self, clip: u64) {
        let edit = self.app().session.edit_sequence("test", |q, _, _| {
            let it = q.find_item_mut(ClipId(clip)).unwrap().1;
            let layer = gtemplate::layer_uid(it.effect("graphic_text").unwrap());
            let control = |param: &str| gtemplate::TemplateControl {
                id: param.to_owned(),
                name: param.to_owned(),
                kind: gtemplate::ControlKind::for_param(param),
                layer,
                param: param.to_owned(),
                min: Some(0.0),
                max: Some(160.0),
            };
            let controls = ["scale", "position", "text"].map(control).into();
            let link = gtemplate::TemplateLink { id: "test".to_owned(), name: "Test".to_owned(), controls };
            it.graphic.get_or_insert_default().template = Some(link);
            Ok(())
        });
        edit.unwrap();
    }

    fn undo_len(&self) -> usize {
        self.harness.state().session.history.undo.len()
    }

    fn push(&mut self, event: egui::Event) {
        self.harness.input_mut().events.push(event);
        self.frames(1);
    }

    fn button(&mut self, pos: egui::Pos2, pressed: bool) {
        self.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: NONE });
    }

    fn press_drag(&mut self, from: egui::Pos2, by: egui::Vec2) {
        self.push(egui::Event::PointerMoved(from));
        self.button(from, true);
        // a field that scrubs holds the pointer: the rest of the way comes as raw motion
        let mut system = crate::support::SystemPointer::at(from);
        for _ in 0..6 {
            system.hand(self, by / 6.0);
            system.frame(self);
        }
    }

    /// The demo project with a clip for `control`, whose parameter has a keyframe `beside` milliseconds beside the
    /// playhead's frame and one 100 ms before or after that. The value on the frame is the same for each `beside`.
    fn keyed(control: &Control, beside: i64) -> (Self, u64) {
        let mut d = Self::open(demo_session(), builder().with_step_dt(1.0 / 60.0));
        let clip = match control.on {
            On::Title | On::Template => d.exec("graphics.newText", json!({"text": "Title", "position": [900, 500], "size": 120}))["clip"].as_u64().unwrap(),
            on => d.exec("sequence.inspect", json!({}))[if on == On::Audio { "audio" } else { "video" }][0]["items"][0]["clip"].as_u64().unwrap(),
        };
        if control.on == On::Template {
            d.link_template(clip);
        }
        d.exec("sequence.linkedSelection", json!({"on": false}));
        d.exec("timeline.select", json!({"clips": [clip]}));
        if d.item(clip).effect(control.effect).is_none() {
            d.exec("effects.apply", json!({"clips": [clip], "effect": control.effect}));
        }
        let mask = d.item(clip).effect(control.effect).unwrap().param(control.param).is_none();
        if mask {
            d.exec("masks.add", json!({"clip": clip, "effect": control.effect, "shape": "rectangle", "center": [750, 500], "size": [300, 400]}));
        }
        let rate = d.harness.state().session.sequence_rate();
        let frame = rate.tick_of(rate.frame_at(d.item(clip).start) + 20);
        let time = |ms: i64| (frame + Tick(TICKS_PER_SECOND / 1000 * ms)).0;
        let far = if beside > 0 { -100 } else { 100 };
        // a straight line through `shown` on the frame
        let at = |ms: i64| {
            let per_ms = if beside == 0 { 0.25 } else { 1.0 / beside as f64 };
            let values: Vec<f64> = control.shown.iter().zip(control.more).map(|(v, more)| v + more * per_ms * ms as f64).collect();
            match values[..] {
                [v] => json!(v),
                [x, y] => json!([x, y]),
                _ => json!({"closed": true, "vertices": values.chunks(2).map(|p| json!({"p": p, "in": [0.0, 0.0], "out": [0.0, 0.0]})).collect::<Vec<_>>()}),
            }
        };
        for ms in [beside, far] {
            let mut key = json!({"clip": clip, "effect": control.effect, "param": control.param, "time": time(ms), "value": at(ms), "keyframe": true});
            if mask {
                key["mask"] = json!(0);
            }
            d.exec("effects.setParam", key);
        }
        d.exec("playhead.set", json!({"time": frame.0}));
        (control.open)(&mut d, clip);
        d.wait_for(control.id);
        let it = d.item(clip);
        let seen = numbers(&d.param(clip, control).value_at(it.effect_time_at(frame)));
        assert!(seen.iter().zip(control.shown).all(|(a, b)| (a - b).abs() < 1e-6), "the premise, {}: {seen:?}", control.id);
        (d, clip)
    }

    fn grab(&mut self, control: &Control) -> egui::Pos2 {
        let r = self.element(control.id).unwrap();
        egui::pos2(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    /// The keyframe nearest to the playhead.
    fn own(&self, clip: u64, control: &Control) -> Vec<f64> {
        let (it, param) = (self.item(clip), self.param(clip, control));
        let now = it.effect_time_at(self.harness.state().session.playhead());
        numbers(&param.keyframes.iter().min_by_key(|k| (k.time - now).0.abs()).unwrap().value)
    }
}

/// The keyframe beside the frame goes with the pointer to the end of the drag and lands where a keyframe on the frame
/// does: none is added, and the drag is one undo step.
#[test]
fn a_drag_goes_on_to_its_end_with_the_keyframe_beside_the_frame() {
    let mut wrong = Vec::new();
    for control in &CONTROLS {
        let landed = [0, -4, 4].map(|beside| {
            let (mut d, clip) = Driver::keyed(control, beside);
            let (before, own, undo) = (d.param(clip, control), d.own(clip, control), d.undo_len());
            let from = d.grab(control);
            d.press_drag(from, control.by);
            d.button(from + control.by, false);
            d.frames(2);
            let now = d.own(clip, control);
            let what = format!("{}, {beside} ms", control.id);
            if d.param(clip, control).key_times() != before.key_times() {
                wrong.push(format!("{what}: other keyframes"));
            }
            if d.undo_len() != undo + 1 {
                wrong.push(format!("{what}: {} undo steps", d.undo_len() - undo));
            }
            if own.len() == 2 && now[1] != own[1] {
                wrong.push(format!("{what}: the other coordinate {own:?} {now:?}"));
            }
            now
        });
        let way = (landed[0][0] - control.shown[0]).abs();
        assert!(way > 0.5, "the premise, {}: {landed:?}", control.id);
        let compared = if control.param == "position" { 1 } else { landed[0].len() };
        let same = |to: &Vec<f64>| to.iter().zip(&landed[0]).take(compared).all(|(a, b)| (a - b).abs() < 0.02 * way);
        if !same(&landed[1]) || !same(&landed[2]) {
            wrong.push(format!("{}: {:?} and {:?}, not {:?}", control.id, landed[1], landed[2], landed[0]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Escape takes the whole drag back, and it leaves no undo step.
#[test]
fn escape_takes_a_drag_back_with_the_keyframe_beside_the_frame() {
    let mut wrong = Vec::new();
    for control in &CONTROLS {
        let (mut d, clip) = Driver::keyed(control, 4);
        let (before, undo) = (d.param(clip, control), d.undo_len());
        let from = d.grab(control);
        d.press_drag(from, control.by);
        if d.param(clip, control) == before {
            wrong.push(format!("the premise, {}: the drag moved nothing", control.id));
        }
        for pressed in [true, false] {
            d.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: NONE });
        }
        d.button(from + control.by, false);
        d.frames(2);
        if (d.param(clip, control) == before, d.undo_len()) != (true, undo) {
            wrong.push(format!("{}: {:?} from {before:?}, {} undo steps", control.id, d.param(clip, control), d.undo_len() - undo));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A drag of the feather's handle changes the feather alone: the keyframe of the expansion beside the frame keeps its
/// own value.
#[test]
fn the_feathers_handle_leaves_the_keyframe_of_the_expansion() {
    let feather = CONTROLS.iter().find(|c| c.id == "program.mask.offset.0").unwrap();
    let expansion = Control { param: "expansion", id: "program.mask.offset.1", ..*feather };
    let (mut d, clip) = Driver::keyed(&expansion, 4);
    let (before, undo) = (d.param(clip, &expansion), d.undo_len());
    let from = d.grab(feather);
    d.press_drag(from, feather.by);
    d.button(from + feather.by, false);
    d.frames(2);
    assert_ne!(d.param(clip, feather).value.as_f64(), Some(0.0), "the premise");
    assert_eq!(d.param(clip, &expansion), before);
    assert_eq!(d.undo_len(), undo + 1);
}

/// Slopes make what is seen on the frame depend on both coordinates of the keyframe beside it: each field of a point still
/// moves its own alone.
#[test]
fn a_drag_of_one_coordinate_keeps_the_other_one_where_the_keyframe_has_slopes() {
    let mut wrong = Vec::new();
    let properties_x = Control { id: "properties.motion.position.value.x", open: properties, ..*control("effectControls.motion.position.x") };
    let y = |id, x: &'static Control| Control { id, ..*x };
    let ys = [
        y("effectControls.motion.position.y", control("effectControls.motion.position.x")),
        y("graphics.prop.position.y", control("graphics.prop.position.x")),
        y("gfxTemplates.control.position.y", control("gfxTemplates.control.position.x")),
    ];
    let xs = CONTROLS.iter().filter(|c| c.id.ends_with("position.x"));
    for control in xs.chain([&properties_x]).chain(&ys) {
        let (mut d, clip) = Driver::keyed(control, 4);
        let effect = d.item(clip).effects.iter().position(|e| e.effect == control.effect).unwrap();
        let edit = d.app().session.edit_sequence("test", |q, _, _| {
            let param = q.find_item_mut(ClipId(clip)).unwrap().1.effects[effect].param_mut("position").unwrap();
            let last = param.keyframes[1].time + Tick(TICKS_PER_SECOND);
            param.put_keyframe(last, ParamValue::Vec2(filmcraft_geom::Vec2::new(1400.0, 100.0)));
            param.set_interpolations(&[1], Interpolation::Bezier);
            Ok(())
        });
        edit.unwrap();
        d.frames(2);
        let (before, undo) = (d.own(clip, control), d.undo_len());
        let from = d.grab(control);
        d.press_drag(from, control.by);
        d.button(from + control.by, false);
        d.frames(2);
        let after = d.own(clip, control);
        let (own, other) = if control.id.ends_with('y') { (1, 0) } else { (0, 1) };
        if after[other] != before[other] || (after[own] - before[own]).abs() < 10.0 || d.undo_len() != undo + 1 {
            wrong.push(format!("{}: {before:?} to {after:?}", control.id));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The sequence plays on while a field of X is dragged: Y, which moves by its own keyframes, gets none from the drag.
#[test]
fn a_drag_of_x_leaves_the_keyframes_of_y_while_the_playhead_moves() {
    let properties_x = Control { id: "properties.motion.position.value.x", open: properties, ..*control("effectControls.motion.position.x") };
    let mut wrong = Vec::new();
    for control in CONTROLS.iter().filter(|c| c.id.ends_with("position.x")).chain([&properties_x]) {
        let (mut d, clip) = Driver::keyed(control, 0);
        let effect = d.item(clip).effects.iter().position(|e| e.effect == control.effect).unwrap();
        let edit = d.app().session.edit_sequence("test", |q, _, _| {
            let param = q.find_item_mut(ClipId(clip)).unwrap().1.effects[effect].param_mut("position").unwrap();
            assert!(param.separate());
            // X stands still past its last keyframe, Y goes on
            let [x, y] = param.lanes_mut() else { panic!("X and Y") };
            x.keyframes.truncate(1);
            y.put_keyframe(y.keyframes[1].time + Tick(TICKS_PER_SECOND), ParamValue::Float(500.0));
            Ok(())
        });
        edit.unwrap();
        d.frames(2);
        let lanes = |d: &Driver| d.param(clip, control).lanes().to_vec();
        let (before, undo) = (lanes(&d), d.undo_len());
        let (from, frame) = (d.grab(control), d.harness.state().session.sequence_rate().frame_duration());
        d.push(egui::Event::PointerMoved(from));
        d.button(from, true);
        let mut system = crate::support::SystemPointer::at(from);
        for _ in 0..6 {
            system.hand(&mut d, control.by / 6.0);
            system.frame(&mut d);
            let next = d.harness.state().session.playhead() + frame;
            d.app().session.set_playhead(next);
            d.frames(1);
        }
        d.button(from + control.by, false);
        d.frames(2);
        let after = lanes(&d);
        if after[1] != before[1] || after[0].keyframes.len() < 4 || d.undo_len() != undo + 1 {
            wrong.push(format!("{}: X {:?}, Y {:?} from {:?}", control.id, after[0].keyframes, after[1].keyframes, before[1].keyframes));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn control(id: &str) -> &'static Control {
    CONTROLS.iter().find(|c| c.id == id).unwrap()
}

/// Text holds until the next keyframe, so what is typed into the keyframe after the frame is not seen on the frame: each
/// letter still goes on from the one before, on the monitor as in the panels, and it is one undo step.
#[test]
fn typing_goes_on_into_the_keyframe_beside_the_frame() {
    for place in ["program.textEdit", "gfxTemplates.control.text", "graphics.sourceText"] {
        let (mut d, clip) = Driver::keyed(control("gfxTemplates.control.scale"), 0);
        let playhead = d.harness.state().session.playhead();
        for (time, text) in [(playhead - Tick(TICKS_PER_SECOND / 4), "Old"), (playhead + Tick(TICKS_PER_SECOND / 250), "New")] {
            d.exec("effects.setParam", json!({"clip": clip, "effect": "graphic_text", "param": "text", "time": time.0, "value": text, "keyframe": true}));
        }
        let texts = |d: &Driver| -> Vec<String> {
            let it = d.item(clip);
            let text = it.effect("graphic_text").unwrap().param("text").unwrap();
            text.keyframes.iter().map(|k| if let ParamValue::Text(text) = &k.value { text.clone() } else { panic!("no text") }).collect()
        };
        let key = |d: &mut Driver, key: &str| {
            d.ok("ui.key", json!({"key": key}));
            d.frames(2);
        };
        if place == "program.textEdit" {
            d.ok("ui.set", json!({"gfxEdit": {"clip": clip, "layer": 0, "caret": 3, "anchor": 3}}));
            d.frames(4);
        } else {
            d.wait_for(place);
            d.ok("ui.click", json!({"id": place}));
            key(&mut d, "End");
        }
        let undo = d.undo_len();
        for (typed, now) in [("a", "Olda"), ("b", "Oldab")] {
            d.ok("ui.type", json!({"text": typed}));
            d.frames(2);
            assert_eq!(texts(&d), ["Old", now], "{place}");
        }
        for now in ["Olda", "Old", "Ol"] {
            key(&mut d, "Backspace");
            assert_eq!(texts(&d), ["Old", now], "{place}");
        }
        assert_eq!(d.undo_len(), undo + 1, "{place}: one step");
        d.exec("edit.undo", json!({}));
        d.frames(2);
        assert_eq!(texts(&d), ["Old", "New"], "{place}");
        if place == "program.textEdit" {
            // the edit that was taken back is not gone on with
            d.ok("ui.type", json!({"text": "c"}));
            d.frames(2);
            assert_eq!(texts(&d), ["Old", "Olcd"], "at the caret, which stood behind the l");
        }
    }
}

/// The letters typed into the keyframe after the frame take styles as those that show on the frame, and keep them while
/// the typing goes on after a change of the look.
#[test]
fn letters_typed_into_the_keyframe_beside_the_frame_take_and_keep_styles() {
    let (mut d, clip) = Driver::keyed(control("gfxTemplates.control.scale"), 0);
    let playhead = d.harness.state().session.playhead();
    for (time, text) in [(playhead - Tick(TICKS_PER_SECOND / 4), "Old"), (playhead + Tick(TICKS_PER_SECOND / 250), "New")] {
        d.exec("effects.setParam", json!({"clip": clip, "effect": "graphic_text", "param": "text", "time": time.0, "value": text, "keyframe": true}));
    }
    // the letters that are bold, of the text in the keyframe beside the frame
    let bold = |d: &Driver| -> String {
        let it = d.item(clip);
        let e = it.effect("graphic_text").unwrap();
        let ParamValue::Text(text) = &e.param("text").unwrap().keyframes[1].value else { panic!("no text") };
        let runs = e.layer.as_ref().map_or(&[][..], |x| &x.runs[..]);
        let is_bold = |i: usize| filmcraft_project::graphic_design::char_style_at(runs, i).faux_bold == Some(true);
        text.chars().enumerate().map(|(i, c)| if is_bold(i) { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }).collect()
    };
    let select = |d: &mut Driver, anchor: usize, caret: usize| {
        d.ok("ui.set", json!({"gfxEdit": {"clip": clip, "layer": 0, "caret": caret, "anchor": anchor}}));
        d.frames(4);
    };
    let typed = |d: &mut Driver, text: &str| {
        d.ok("ui.type", json!({"text": text}));
        d.frames(2);
    };
    let press_bold = |d: &mut Driver| {
        crate::support::reveal_in_panel(d, "graphics.prop.faux_bold");
        d.ok("ui.click", json!({"id": "graphics.prop.faux_bold"}));
        d.frames(3);
    };
    select(&mut d, 3, 3);
    typed(&mut d, "a");
    typed(&mut d, "b");
    assert_eq!(bold(&d), "oldab");
    select(&mut d, 4, 5);
    press_bold(&mut d);
    assert_eq!(bold(&d), "oldaB", "the last letter: {}", d.harness.state().ui.status);
    press_bold(&mut d);
    assert_eq!(bold(&d), "oldab", "the button shows it on, and takes it off");
    select(&mut d, 0, 5);
    press_bold(&mut d);
    assert_eq!(bold(&d), "OLDAB", "every letter");
    select(&mut d, 4, 5);
    press_bold(&mut d);
    select(&mut d, 0, 5);
    press_bold(&mut d);
    assert_eq!(bold(&d), "OLDAB", "one letter was not bold, so the button was off and styles them all");
    press_bold(&mut d);
    select(&mut d, 4, 5);
    press_bold(&mut d);
    // the editor's box is laid out with the styles of the letters it edits
    let height = d.element("program.textEdit").unwrap()[3];
    d.exec("graphics.setCharStyle", json!({"clip": clip, "layer": 0, "start": 4, "end": 5, "style": {"size": 400}}));
    d.frames(2);
    assert!(d.element("program.textEdit").unwrap()[3] > height * 1.5);
    // a change of the look is a step of its own: the next letter goes on from the text it left
    select(&mut d, 0, 0);
    typed(&mut d, "x");
    assert_eq!(bold(&d), "xoldaB");
    d.exec("graphics.set", json!({"clip": clip, "layer": 0, "props": {"fill_color": "#ff0000"}}));
    d.frames(2);
    typed(&mut d, "y");
    assert_eq!(bold(&d), "xyoldaB");
}
