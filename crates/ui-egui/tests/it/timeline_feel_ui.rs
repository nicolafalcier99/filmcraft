//! Timeline handling: the arrows step the playhead after a clip is clicked, a clicked transition shows its controls, and
//! a clip too short on screen for edge handles is moved, not trimmed.

use crate::support::{Drive, Launch, driver, pointer_drag};
use egui::{Key, Modifiers, pos2};
use filmcraft_ui_egui::dock::{LayoutExt, PanelKind};
use serde_json::{Value, json};

driver!(Driver);

impl Driver {
    fn demo() -> Driver {
        let mut s = crate::support::demo_session();
        s.execute("playhead.set", json!({"time": s.active_sequence().unwrap().settings.frame_rate.tick_of(48).0})).unwrap();
        let mut d = Driver::open(s, crate::support::builder().with_size(egui::vec2(1600.0, 980.0)));
        d.frames(4);
        d
    }

    fn playhead(&self) -> i64 {
        self.harness.state().session.playhead().0
    }

    fn press_key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.harness.input_mut().events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
            self.frames(1);
        }
        self.frames(3);
    }

    fn centre(&mut self, key: &str) -> egui::Pos2 {
        let r = self.rect_of(key);
        pos2(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    /// x, y, width and height of the element with this key.
    fn rect_of(&mut self, key: &str) -> [f32; 4] {
        let els = self.ok("ui.elements", json!({"prefix": key}));
        let el = els.as_array().expect("elements").iter().find(|e| e["id"] == key).unwrap_or_else(|| panic!("no {key}: {els}")).clone();
        let r: Vec<f32> = el["rect"].as_array().expect("rect").iter().map(|v: &Value| v.as_f64().expect("number") as f32).collect();
        [r[0], r[1], r[2], r[3]]
    }

    /// A real press and release at `at`, as the mouse sends it.
    fn mouse_click(&mut self, at: egui::Pos2) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.frames(1);
        for pressed in [true, false] {
            self.harness.input_mut().events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            self.frames(1);
        }
        self.frames(4);
    }

    /// One notch of the wheel towards him with Option held: the Timeline zooms out around `at`.
    fn wheel_out(&mut self, at: egui::Pos2) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.harness.input_mut().events.push(egui::Event::ModifiersChanged(Modifiers::ALT));
        self.frames(2);
        self.harness.input_mut().events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, -1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::ALT,
        });
        self.frames(2);
        self.harness.input_mut().events.push(egui::Event::ModifiersChanged(Modifiers::NONE));
        self.frames(20);
    }

    fn first_v1_clip(&self) -> u64 {
        self.harness.state().session.active_sequence().unwrap().video_tracks[0].items[0].id.0
    }
}

#[test]
fn the_arrows_step_the_playhead_after_a_clip_is_clicked() {
    let mut d = Driver::demo();
    let frame = d.harness.state().session.active_sequence().unwrap().settings.frame_rate.frame_duration().0;
    let id = d.first_v1_clip();
    let at = d.centre(&format!("timeline.clip.{id}"));
    d.mouse_click(at);
    assert!(d.harness.state().session.state.selection.iter().any(|c| c.0 == id), "premise: the clip is selected");
    let before = d.playhead();
    d.press_key(Key::ArrowRight);
    assert_eq!(d.playhead(), before + frame, "Right arrow steps one frame");
    d.press_key(Key::ArrowLeft);
    d.press_key(Key::ArrowLeft);
    assert_eq!(d.playhead(), before - frame, "Left arrow steps back");
}

#[test]
fn a_clicked_transition_shows_its_controls() {
    let mut d = Driver::demo();
    let id = d.harness.state().session.active_sequence().unwrap().video_tracks[0].transitions.first().expect("the demo has a transition").id.0;
    // the Source monitor stands in front of Effect Controls
    let tab = d.centre("panel.tab.Source");
    d.mouse_click(tab);
    assert!(!d.harness.state().ui.dock.is_visible(PanelKind::EffectControls), "premise");
    let at = d.centre(&format!("timeline.transition.{id}"));
    d.mouse_click(at);
    assert!(d.harness.state().ui.dock.is_visible(PanelKind::EffectControls), "Effect Controls came forward");
    let els = d.ok("ui.elements", json!({"prefix": "effectControls.transition"}));
    assert!(!els.as_array().expect("elements").is_empty(), "with the transition's controls");
}

/// The keys handed back after a clicked clip are the app's: Delete removes that clip.
#[test]
fn delete_after_a_clicked_clip_removes_it() {
    let mut d = Driver::demo();
    let id = d.first_v1_clip();
    let at = d.centre(&format!("timeline.clip.{id}"));
    d.mouse_click(at);
    d.press_key(Key::Backspace);
    assert!(d.harness.state().session.active_sequence().unwrap().video_tracks[0].items.iter().all(|i| i.id.0 != id), "Delete removes the clicked clip");
}

/// Zoomed out, a clip is a few points wide and edge handles would cover all of it: a drag from near its end moves it.
#[test]
fn zoomed_out_a_short_clip_is_moved_by_its_end_and_not_trimmed() {
    let mut d = Driver::demo();
    d.harness.state_mut().session.execute("sequence.snap", json!({"on": false})).unwrap();
    let id = d.first_v1_clip();
    let key = format!("timeline.clip.{id}");
    let mut rect = d.rect_of(&key);
    for _ in 0..30 {
        if rect[2] < 24.0 {
            break;
        }
        d.wheel_out(pos2(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0));
        rect = d.rect_of(&key);
    }
    assert!((9.0..24.0).contains(&rect[2]), "premise: a short clip on screen: {} points", rect[2]);
    let span = |d: &Driver| {
        let q = d.harness.state().session.active_sequence().unwrap();
        let (_, item) = q.find_item(filmcraft_project::ClipId(id)).unwrap();
        (item.start.0, item.end().0 - item.start.0)
    };
    let (start, length) = span(&d);
    let from = pos2(rect[0] + rect[2] - 3.0, rect[1] + 10.0);
    pointer_drag(&mut d, from, from + egui::vec2(60.0, 0.0), 15);
    d.frames(4);
    let (start_after, length_after) = span(&d);
    assert_eq!(length_after, length, "the clip kept its length");
    assert!(start_after > start, "and moved");
}
