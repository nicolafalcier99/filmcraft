//! The Source monitor takes the keys when a clip is opened in it and when the pointer is pressed or dragged in it,
//! also while a Project panel field or list row still holds the keyboard. The Program monitor's and the Timeline's
//! time rulers do the same for the sequence.

use crate::support::{Drive, Launch, demo_footage, driver, egui_rect};
use serde_json::json;

driver!(Driver);

/// The demo's sound-only clip.
const AUDIO: u64 = 11;

fn open() -> Driver {
    let mut d = Driver::demo();
    d.exec("source.open", json!({"item": AUDIO}));
    d.frames(4);
    d
}

/// A point of the element `id`, `x` of the way across and `y` of the way down.
fn at(d: &mut Driver, id: &str, x: f32, y: f32) -> serde_json::Value {
    let r = egui_rect(d.expect_rect(id));
    json!({"x": r.left() + r.width() * x, "y": r.top() + r.height() * y})
}

/// Types a search into the Project panel, which keeps the keyboard.
fn search(d: &mut Driver) {
    let p = at(d, "project.search", 0.5, 0.5);
    d.ok("ui.click", p);
    d.frames(2);
    d.ok("ui.type", json!({"text": "a"}));
    d.frames(2);
    assert!(d.harness.ctx.text_edit_focused(), "premise: the search field has the keyboard");
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Click,
    Drag,
}

fn act(d: &mut Driver, id: &str, how: Act) {
    match how {
        Act::Click => {
            let p = at(d, id, 0.4, 0.5);
            d.ok("ui.click", p);
        }
        Act::Drag => {
            let (from, to) = (at(d, id, 0.4, 0.5), at(d, id, 0.6, 0.5));
            d.ok("ui.drag", json!({"from": from, "to": to}));
        }
    }
    d.frames(4);
}

/// Presses Space and gives (the Source clip plays, the sequence plays).
fn space(d: &mut Driver) -> (bool, bool) {
    d.ok("ui.key", json!({"key": "Space"}));
    d.frames(2);
    (d.app().source_playback.clock.playing, d.app().playback.playing)
}

const SOURCE_PARTS: [&str; 6] = ["source.scrubBar", "source.waveform", "source.zoomBar", "source.playhead", "source.volume", "source.name"];

/// Collects every case that fails, so one run names them all.
fn check(holder: &str, hold: impl Fn(&mut Driver)) {
    let mut wrong = Vec::new();
    for id in SOURCE_PARTS {
        for how in [Act::Click, Act::Drag] {
            let mut d = open();
            hold(&mut d);
            act(&mut d, id, how);
            let focused = d.ok("ui.docking", json!({}))["focused"].clone();
            let got = space(&mut d);
            if got != (true, false) || focused != json!("Source") {
                wrong.push(format!("{how:?} {id}: focused {focused}, playing (source, sequence) {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "with the keyboard on {holder}:\n{}", wrong.join("\n"));
}

#[test]
fn space_plays_the_source_after_a_press_or_drag_in_it_from_the_project_search() {
    check("the Project search field", search);
}

#[test]
fn space_plays_the_source_after_a_press_or_drag_in_it_from_a_project_item() {
    check("a Project bin", pick_bin);
}

#[test]
fn space_plays_the_source_after_a_clip_is_opened_while_the_project_search_has_the_keyboard() {
    let mut d = Driver::demo();
    search(&mut d);
    d.exec("source.open", json!({"item": AUDIO}));
    d.frames(4);
    assert!(!d.harness.ctx.text_edit_focused(), "opening a clip ends the typing");
    assert_eq!(space(&mut d), (true, false));
}

/// A press on a Project bin and the keyboard stays on it.
fn pick_bin(d: &mut Driver) {
    let p = at(d, "project.bin.2", 0.5, 0.4);
    d.ok("ui.click", p);
    d.frames(3);
}

/// However a clip gets into the Source monitor, and also the one it shows already, the keys go with it.
#[test]
fn space_plays_the_source_after_a_clip_is_opened_while_a_project_item_has_the_keyboard() {
    let mut wrong = Vec::new();
    for (what, id, params) in [
        ("a clip", "source.open", json!({"item": AUDIO})),
        ("a recent clip that is shown already", "source.open", json!({"item": AUDIO, "ifDifferent": true})),
        ("the Source panel's shortcut", "window.panel.Source", json!({})),
    ] {
        let mut d = open();
        pick_bin(&mut d);
        d.ok("ui.menu.invoke", json!({"id": id, "params": params}));
        d.frames(4);
        let got = space(&mut d);
        if got != (true, false) {
            wrong.push(format!("{what}: playing (source, sequence) {got:?}"));
        }
    }
    for id in ["window.panel.Timeline", "window.panel.Program"] {
        let mut d = open();
        pick_bin(&mut d);
        d.ok("ui.menu.invoke", json!({"id": id}));
        d.frames(4);
        let got = space(&mut d);
        if got != (false, true) {
            wrong.push(format!("{id}: playing (source, sequence) {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Enter on a Project item opens it in the Source monitor, and Space is the Source monitor's.
#[test]
fn space_plays_the_source_after_enter_on_a_project_item() {
    let mut d = Driver::demo();
    let (bin, items) = demo_footage(d.app());
    d.ok("ui.menu.invoke", json!({"id": "projectPanel.openBin", "params": {"bin": bin}}));
    d.frames(3);
    let p = at(&mut d, &format!("project.item.{}", items[0]), 0.5, 0.4);
    d.ok("ui.click", p);
    d.frames(3);
    d.ok("ui.key", json!({"key": "Enter"}));
    d.frames(4);
    assert_eq!(d.app().session.state.source_item.map(|i| i.0), Some(items[0]), "premise: Enter opened the item");
    assert_eq!(space(&mut d), (true, false));
}

/// The Program monitor and the Timeline ruler take the keys from a Project item too.
#[test]
fn space_plays_the_sequence_after_a_press_or_drag_in_the_timeline_or_program_from_a_project_item() {
    let mut wrong = Vec::new();
    for id in ["program.picture", "program.scrubBar", "program.zoomBar", "timeline.ruler"] {
        for how in [Act::Click, Act::Drag] {
            let mut d = open();
            pick_bin(&mut d);
            act(&mut d, id, how);
            let got = space(&mut d);
            if got != (false, true) {
                wrong.push(format!("{how:?} {id}: playing (source, sequence) {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A drag on the other monitor's and the Timeline's time rulers moves the keys there too.
#[test]
fn space_plays_the_sequence_after_a_drag_on_its_rulers_from_the_project_search() {
    let mut wrong = Vec::new();
    for id in ["program.scrubBar", "timeline.ruler", "program.zoomBar"] {
        for how in [Act::Click, Act::Drag] {
            let mut d = open();
            search(&mut d);
            act(&mut d, id, how);
            let got = space(&mut d);
            if got != (false, true) {
                wrong.push(format!("{how:?} {id}: playing (source, sequence) {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_space_typed_in_the_project_search_stays_text() {
    let mut d = open();
    search(&mut d);
    assert_eq!(space(&mut d), (false, false));
    assert!(d.harness.ctx.text_edit_focused());
}
