//! The mouse side of Keyboard Shortcuts: it shows what the preferences say, and OK keeps what was picked.

use filmcraft_engine::settings::EndJob;
use serde_json::{Value, json};

use crate::support::{Drive, Launch, driver};

driver!(Driver);

impl Driver {
    fn says(&mut self, text: &str) -> bool {
        let tree = self.ok("ui.accessTree", json!({}));
        let holds = |node: &Value| ["name", "value"].iter().any(|key| node[key].as_str() == Some(text));
        tree["nodes"].as_array().unwrap().iter().any(holds)
    }

    fn press(&mut self, id: &str) {
        self.ok("ui.click", json!({"id": id}));
        self.frames(4);
    }

    fn open_shortcuts(&mut self) {
        self.ok("ui.menu.invoke", json!({"id": "help.shortcuts"}));
        self.frames(6);
    }
}

#[test]
fn a_job_picked_for_shift_is_kept_on_ok_and_dropped_on_cancel() {
    let mut d = Driver::demo();
    for end in ["shortcuts.cancel", "shortcuts.ok"] {
        d.open_shortcuts();
        assert!(d.says("Drag a clip's end"), "the Selection tool's gestures");
        d.press("shortcuts.mod.Shift");
        d.press("shortcuts.mouse.open.end");
        d.press("shortcuts.mouse.pick.end.shift.ripple");
        d.press(end);
        assert_eq!(d.app().session.prefs.mouse.end.shift == EndJob::Ripple, end == "shortcuts.ok", "{end}");
    }
}

#[test]
fn a_tool_over_the_keys_shows_its_own_gestures_and_keeps_a_yes_or_no_job() {
    let mut d = Driver::demo();
    d.open_shortcuts();
    assert!(!d.says("Split the clip"));
    d.press("shortcuts.mouse.tool.tool.razor");
    assert!(d.says("Split the clip"), "the Razor's click");
    d.press("shortcuts.mod.Cmd");
    d.press("shortcuts.mouse.open.razorAllTracks");
    d.press("shortcuts.mouse.pick.razorAllTracks.cmd.true");
    d.press("shortcuts.ok");
    assert!(d.app().session.prefs.mouse.razor_all_tracks.cmd);
}

#[test]
fn picking_a_tool_or_a_key_leaves_show_naming_an_area() {
    let mut d = Driver::demo();
    d.open_shortcuts();
    for id in ["shortcuts.mouse.tool.tool.razor", "shortcuts.key.M"] {
        d.press(id);
        let shown = d.ok("ui.elements", json!({"prefix": "shortcuts.context"}));
        assert_eq!(shown[0]["value"], json!("Application"), "after {id}");
    }
}
