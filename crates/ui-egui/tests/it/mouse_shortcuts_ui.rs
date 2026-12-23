//! The mouse side of Keyboard Shortcuts: it shows what the preferences say, and OK keeps what was picked.

use filmcraft_engine::settings::EndJob;
use serde_json::{Value, json};

use crate::support::{Drive, Launch, builder, demo_session, driver};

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
        d.press("shortcuts.mouse.pick.end.shift.inPlace");
        d.press(end);
        assert_eq!(d.app().session.prefs.mouse.end.shift == EndJob::InPlace, end == "shortcuts.ok", "{end}");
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
fn the_rate_stretch_tool_says_which_key_stretches_picture_or_sound_only() {
    let mut d = Driver::demo();
    // clicking a clip with Option would say the same words: give that key another job here
    d.exec("prefs.set", json!({"key": "mouse.click.alt", "value": "select"}));
    d.open_shortcuts();
    d.press("shortcuts.mouse.tool.tool.rateStretch");
    assert!(!d.says("Picture or sound only"));
    d.press("shortcuts.mod.Alt");
    assert!(d.says("Picture or sound only"));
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

#[test]
fn the_command_list_has_room_at_every_window_size() {
    let sizes = [
        (1280.0, 800.0),
        (1366.0, 850.0),
        (1440.0, 900.0),
        (1470.0, 920.0),
        (1512.0, 945.0),
        (1600.0, 980.0),
        (1728.0, 1050.0),
        (1920.0, 1080.0),
        (2560.0, 1400.0),
    ];
    let mut without = Vec::new();
    for (width, height) in sizes {
        let mut d = Driver::open(demo_session(), builder().with_size(egui::vec2(width, height)));
        d.open_shortcuts();
        d.frames(10);
        let rows = d.ok("ui.elements", json!({"prefix": "shortcuts.row."}));
        let shown = rows.as_array().unwrap().len();
        if shown < 3 {
            without.push((width, height, shown));
        }
    }
    assert!(without.is_empty(), "sizes showing fewer than three commands: {without:?}");
}

#[test]
fn the_tools_split_into_even_rows() {
    for (width, height) in [(1280.0, 800.0), (1512.0, 945.0), (1728.0, 1050.0), (2560.0, 1400.0)] {
        let mut d = Driver::open(demo_session(), builder().with_size(egui::vec2(width, height)));
        d.open_shortcuts();
        d.frames(10);
        let tools = d.ok("ui.elements", json!({"prefix": "shortcuts.mouse.tool."}));
        // how many tools each row holds, by the row's height on screen
        let mut rows = std::collections::BTreeMap::<i64, usize>::new();
        for tool in tools.as_array().unwrap() {
            let top = tool["rect"][1].as_f64().unwrap();
            *rows.entry(top.round() as i64).or_default() += 1;
        }
        let most = rows.values().max().unwrap();
        let least = rows.values().min().unwrap();
        assert!(most - least <= 1, "at {width}x{height} the rows hold {:?}", rows.values().collect::<Vec<_>>());
    }
}
