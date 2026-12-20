//! The number pad's keys are apart from the number row: each runs only what is assigned to it.

use egui::{Key, Modifiers};
use serde_json::json;

use crate::support::{Drive, Launch, driver};

driver!(Driver);

impl Driver {
    /// A press and release of `key`, from the position `physical` on the keyboard.
    fn press_at(&mut self, key: Key, physical: Key) {
        for pressed in [true, false] {
            let event = egui::Event::Key { key, physical_key: Some(physical), pressed, repeat: false, modifiers: Modifiers::NONE };
            self.harness.input_mut().events.push(event);
            self.frames(1);
        }
        self.frames(3);
    }

    fn tool(&self) -> String {
        format!("{:?}", self.harness.state().ui.tool)
    }

    fn assign(&mut self, command: &str, keys: &str) {
        self.exec("shortcuts.set", json!({"command": command, "keys": keys}));
        self.frames(2);
    }
}

#[test]
fn a_number_pad_key_and_its_number_run_their_own_shortcuts() {
    let mut d = Driver::demo();
    d.assign("tool.razor", "1");
    d.press_at(Key::Num1, Key::Numpad1);
    assert_eq!(d.tool(), "Selection", "the pad's 1 does not run what 1 runs");
    d.press_at(Key::Num1, Key::Num1);
    assert_eq!(d.tool(), "Razor", "the number row's 1 does");

    d.assign("tool.ripple", "Numpad1");
    d.press_at(Key::Num1, Key::Numpad1);
    assert_eq!(d.tool(), "Ripple", "the pad's 1 runs its own");
    d.press_at(Key::Num1, Key::Num1);
    assert_eq!(d.tool(), "Razor", "and 1 still runs its own");
}

#[test]
fn a_number_given_to_a_command_runs_it() {
    let mut d = Driver::demo();
    let recording = d.harness.state().ui.multicam_record;
    d.press_at(Key::Num0, Key::Num0);
    assert_ne!(d.harness.state().ui.multicam_record, recording, "0 is Multi-Camera Record On/Off out of the box");
    d.assign("tool.razor", "Shift+4");
    let event = |pressed| egui::Event::Key { key: Key::Num4, physical_key: Some(Key::Num4), pressed, repeat: false, modifiers: Modifiers::SHIFT };
    for pressed in [true, false] {
        d.harness.input_mut().events.push(event(pressed));
        d.frames(1);
    }
    d.frames(3);
    assert_eq!(d.tool(), "Razor");
}
