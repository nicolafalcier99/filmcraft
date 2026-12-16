//! The Plug-ins panel, driven headless through the control channel: it opens from the Window menu
//! and comes back after a restart, a layout from before it existed still opens, the example
//! plug-in's controls are drawn and its button fades the selected clip in one undo step, values
//! are remembered, a broken plug-in shows its reason, and an empty folder says where plug-ins go.

use std::path::{Path, PathBuf};

use crate::support::{Drive, Launch, builder, demo_session, driver, painted_texts};
use filmcraft_engine::plugins::{EXAMPLE_FOLDER, FOLDER, MANIFEST_FILE, Plugins, STATE_FILE};
use filmcraft_ui_egui::dock::PanelKind;
use serde_json::{Value, json};

driver!(Driver);

/// The id of the example plug-in, and the prefix of its controls in the panel.
const FADE: &str = "filmcraft.fade-in-out";
const FADE_UI: &str = "plugins.filmcraft.fade-in-out";

fn data_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("filmcraft-plugins-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A data folder as a first start of the app leaves it: the example plug-in in `Plug-ins`.
fn seeded(name: &str) -> PathBuf {
    let d = data_dir(name);
    Plugins::seed(&d);
    d
}

impl Driver {
    /// The demo project with its preferences, workspaces and plug-ins in `data`.
    fn launch(data: &Path) -> Self {
        let mut session = demo_session();
        session.prefs_path = Some(data.join("preferences.json"));
        session.plugins.set_dir(data);
        Self::open(session, builder())
    }

    fn open_panel(&mut self) {
        self.ok("ui.menu.invoke", json!({"id": "window.panel.Plugins", "params": {}}));
        self.frames(4);
    }

    fn shows(&mut self, p: PanelKind) -> bool {
        self.app().ui.dock.contains(&p)
    }

    /// The value the engine holds for a control of the example.
    fn value(&mut self, control: &str) -> Value {
        let list = self.exec("plugins.list", json!({}));
        let fade = list["plugins"].as_array().unwrap().iter().find(|p| p["id"] == FADE).expect("the example is listed").clone();
        fade["controls"].as_array().unwrap().iter().find(|c| c["id"] == control).unwrap_or_else(|| panic!("no control {control}"))["value"].clone()
    }

    /// What the panel says about the last press of a plug-in's button.
    fn result(&mut self, plugin: &str) -> Value {
        self.ok("ui.inspect", json!({}))["ui"]["plugins"]["results"][plugin].clone()
    }

    /// The overlay clip of the demo: alone on V2, so both its edges are free.
    fn overlay(&mut self) -> u64 {
        self.app().session.active_sequence().unwrap().video_tracks[1].items[0].id.0
    }

    fn overlay_fades(&mut self) -> usize {
        self.app().session.active_sequence().unwrap().video_tracks[1].transitions.len()
    }

    fn undo_steps(&mut self) -> usize {
        self.app().session.history.undo.len()
    }

    fn painted(&mut self) -> String {
        self.frames(1);
        painted_texts(&self.harness).iter().map(|t| t.galley.text().to_string()).collect::<Vec<_>>().join("\n")
    }

    /// Give a control the keyboard focus, as Tab would, and press `key`.
    fn press_on(&mut self, id: &str, key: &str) {
        let widget = self.find_element(id).unwrap_or_else(|| panic!("no element {id}"))["widgetId"].clone();
        self.ok("ui.focus", json!({"id": widget}));
        self.frames(2);
        self.ok("ui.key", json!({"key": key}));
        self.frames(4);
    }
}

#[test]
fn the_panel_opens_from_the_window_menu_and_comes_back_after_a_restart() {
    let data = seeded("restart");
    let mut d = Driver::launch(&data);
    assert!(!d.shows(PanelKind::Plugins), "not part of the built-in workspaces");
    let menu = d.ok("ui.menu.list", json!({}));
    let row = menu.as_array().unwrap().iter().find(|m| m["id"] == "window.panel.Plugins").expect("Window ▸ Plug-ins").clone();
    assert_eq!(row["label"], "Plug-ins");
    assert_eq!(row["checked"], json!(false));
    d.open_panel();
    assert!(d.shows(PanelKind::Plugins));
    assert!(d.shows(PanelKind::Program) && d.shows(PanelKind::Timeline), "it opens beside the others, not over them");
    assert!(!d.ids("program.").is_empty(), "the Program monitor is still shown");
    assert!(d.has("plugins.search"), "the panel is drawn");
    let before = serde_json::to_value(&d.app().ui.dock).unwrap();
    d.app().remember_layout();
    drop(d);

    let mut reopened = Driver::launch(&data);
    assert!(reopened.shows(PanelKind::Plugins), "the panel is part of the remembered layout");
    assert_eq!(serde_json::to_value(&reopened.app().ui.dock).unwrap(), before, "in the same place");
    // closing it is remembered as well
    reopened.ok("ui.panel.close", json!({"panel": "Plugins"}));
    reopened.app().remember_layout();
    drop(reopened);
    assert!(!Driver::launch(&data).shows(PanelKind::Plugins));
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn a_layout_saved_before_the_panel_existed_still_opens() {
    let data = seeded("old-layout");
    // a workspaces file as an earlier version wrote it: its own workspace in use, no Plug-ins panel anywhere
    let mut first = Driver::launch(&data);
    first.ok("ui.panel.close", json!({"panel": "Metadata"}));
    first.ok("ui.menu.invoke", json!({"id": "window.workspace.saveAs", "params": {"name": "Mine"}}));
    first.app().remember_layout();
    drop(first);
    let written: Value = serde_json::from_slice(&std::fs::read(data.join("workspaces.json")).unwrap()).unwrap();
    assert!(!written.to_string().contains("Plugins"), "the file names no Plug-ins panel, like one from an earlier version");

    let mut d = Driver::launch(&data);
    assert_eq!(d.app().ui.workspace, "Mine", "the saved workspace opens");
    assert!(!d.shows(PanelKind::Metadata) && d.shows(PanelKind::Timeline) && d.shows(PanelKind::Project), "with its panels as saved");
    assert!(!d.shows(PanelKind::Plugins));
    d.open_panel();
    assert!(d.shows(PanelKind::Plugins) && d.shows(PanelKind::Timeline) && d.shows(PanelKind::Project), "and the new panel opens in it");
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn the_example_is_drawn_and_one_press_fades_the_selected_clip_in_one_undo_step() {
    let data = seeded("press");
    let mut d = Driver::launch(&data);
    d.open_panel();
    let ids = d.ids("plugins.");
    for id in ["plugins.search", "plugins.reload", "plugins.openFolder"] {
        assert!(ids.iter().any(|i| i == id), "missing {id} in {ids:?}");
    }
    // every control of the manifest is drawn, with its label as its name
    for (control, label) in [
        ("frames", "Frames"),
        ("fadeIn", "Fade in"),
        ("fadeOut", "Fade out"),
        ("sound", "Sound too"),
        ("touching", "Also between touching clips"),
        ("apply", "Apply Fades"),
    ] {
        let element = d.find_element(&format!("{FADE_UI}.{control}")).unwrap_or_else(|| panic!("missing {control} in {ids:?}"));
        assert!(element["label"].as_str().unwrap_or_default().starts_with(label), "{control} is named {:?}", element["label"]);
    }
    for id in ["enabled", "reset"] {
        assert!(d.has(&format!("{FADE_UI}.{id}")), "missing {id} in {ids:?}");
    }
    // nothing selected: the press changes nothing and the panel says what to do
    d.exec("edit.deselectAll", json!({}));
    let steps = d.undo_steps();
    d.click(&format!("{FADE_UI}.apply"));
    d.frames(3);
    assert_eq!(d.undo_steps(), steps);
    let said = d.result(FADE);
    assert_eq!(said["ok"], json!(false), "{said}");
    assert!(said["message"].as_str().unwrap().contains("select"), "{said}");
    assert!(d.painted().contains("select one or more clips"), "the reason is on the panel");
    // the overlay selected: one press, a fade at each end, one undo step
    let overlay = d.overlay();
    d.exec("timeline.select", json!({"clips": [overlay]}));
    d.frames(2);
    assert_eq!(d.overlay_fades(), 0);
    d.click(&format!("{FADE_UI}.apply"));
    d.frames(3);
    assert_eq!(d.overlay_fades(), 2, "{}", d.result(FADE));
    assert_eq!(d.undo_steps(), steps + 1);
    assert_eq!(d.result(FADE)["ok"], json!(true));
    assert_eq!(d.exec("history.list", json!({}))["undo"].as_array().unwrap().last().unwrap(), "Fade In and Out");
    d.exec("edit.undo", json!({}));
    assert_eq!(d.overlay_fades(), 0, "one undo takes both fades back");
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn controls_work_from_the_keyboard_and_their_values_are_remembered() {
    let data = seeded("keyboard");
    let mut d = Driver::launch(&data);
    d.open_panel();
    assert_eq!(d.value("touching"), json!(false));
    // Space on the focused check box turns it on
    d.press_on(&format!("{FADE_UI}.touching"), "Space");
    assert_eq!(d.value("touching"), json!(true), "the check box answers the keyboard");
    // a number typed into the field, committed with Enter
    d.click(&format!("{FADE_UI}.frames"));
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.type", json!({"text": "30"}));
    d.ok("ui.key", json!({"key": "Enter"}));
    d.frames(4);
    assert_eq!(d.value("frames"), json!(30));
    // the button answers the keyboard too
    let overlay = d.overlay();
    d.exec("timeline.select", json!({"clips": [overlay]}));
    d.frames(2);
    d.press_on(&format!("{FADE_UI}.apply"), "Space");
    assert_eq!(d.overlay_fades(), 2, "{}", d.result(FADE));
    assert!(data.join(STATE_FILE).is_file(), "the values are written beside the Plug-ins folder");
    drop(d);

    // the next start shows them again
    let mut again = Driver::launch(&data);
    again.open_panel();
    assert_eq!(again.value("frames"), json!(30));
    assert_eq!(again.value("touching"), json!(true));
    // the panel draws the remembered value: one more press turns the box off, a box drawn off would turn on
    again.press_on(&format!("{FADE_UI}.touching"), "Space");
    assert_eq!(again.value("touching"), json!(false), "the check box was drawn on");
    again.press_on(&format!("{FADE_UI}.touching"), "Space");
    assert_eq!(again.value("touching"), json!(true));
    // Reset puts the defaults back
    again.click(&format!("{FADE_UI}.reset"));
    again.frames(3);
    assert_eq!(again.value("frames"), json!(12));
    assert_eq!(again.value("touching"), json!(false));
    // turned off, the plug-in keeps its row but its button is gone from reach
    again.click(&format!("{FADE_UI}.enabled"));
    again.frames(3);
    let list = again.exec("plugins.list", json!({}));
    assert_eq!(list["plugins"][0]["enabled"], json!(false));
    let steps = again.undo_steps();
    let button = again.find_element(&format!("{FADE_UI}.apply"));
    if button.is_some() {
        again.click(&format!("{FADE_UI}.apply"));
        again.frames(3);
    }
    assert_eq!(again.undo_steps(), steps, "a plug-in that is off does nothing");
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn search_narrows_the_list_and_a_broken_plug_in_shows_its_reason_beside_the_working_one() {
    let data = seeded("broken");
    let broken = data.join(FOLDER).join("Broken One");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join(MANIFEST_FILE), "{ this is not json").unwrap();
    let mut d = Driver::launch(&data);
    d.open_panel();
    let painted = d.painted();
    assert!(painted.contains("Broken One"), "the broken plug-in is listed by its folder: {painted}");
    assert!(painted.contains("not valid JSON"), "with its reason: {painted}");
    assert!(d.has(&format!("{FADE_UI}.apply")), "and the working one is still there");
    // search by name
    d.click("plugins.search");
    d.ok("ui.type", json!({"text": "broken"}));
    d.frames(4);
    assert!(!d.has(&format!("{FADE_UI}.apply")), "the example does not match `broken`");
    assert!(d.painted().contains("Broken One"));
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.type", json!({"text": "zzzz"}));
    d.frames(4);
    assert!(d.painted().contains("No plug-in matches"), "{}", d.painted());
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.type", json!({"text": "fade"}));
    d.frames(4);
    assert!(d.has(&format!("{FADE_UI}.apply")));
    // a plug-in added while the app runs appears after Reload
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.key", json!({"key": "Backspace"}));
    let added = data.join(FOLDER).join("Violet");
    std::fs::create_dir_all(&added).unwrap();
    let violet = r#"{"schema":1,"id":"test.violet","name":"Violet Label","controls":[{"type":"button","id":"go","label":"Label Clips","action":"label"}],
        "actions":[{"id":"label","steps":[{"command":"edit.label","target":"selectedClips","params":{"label":"Violet"}}]}]}"#;
    std::fs::write(added.join(MANIFEST_FILE), violet).unwrap();
    d.frames(3);
    assert!(!d.has("plugins.test.violet.go"), "not before Reload");
    d.click("plugins.reload");
    d.frames(4);
    assert!(d.has("plugins.test.violet.go"), "{:?}", d.ids("plugins."));
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn with_no_plug_ins_the_panel_says_where_to_put_them() {
    let data = data_dir("empty");
    std::fs::create_dir_all(data.join(FOLDER)).unwrap();
    let mut d = Driver::launch(&data);
    d.open_panel();
    let painted = d.painted();
    assert!(painted.contains("No plug-ins yet"), "{painted}");
    assert!(painted.contains(MANIFEST_FILE), "it names the file a plug-in needs: {painted}");
    assert!(d.has("plugins.openFolder"), "and offers to open the folder");
    assert!(!data.join(FOLDER).join(EXAMPLE_FOLDER).exists(), "an existing folder is left as it is");
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn every_kind_of_control_is_drawn_and_a_text_typed_as_a_path_is_refused_in_plain_words() {
    let data = data_dir("kinds");
    let all = r##"{"schema":1,"id":"test.kinds","name":"All Kinds","description":"One control of each kind.","controls":[
        {"type":"slider","id":"amount","label":"Amount","min":0,"max":100,"step":5,"default":50},
        {"type":"number","id":"count","label":"Count","min":1,"max":9,"step":1,"default":3},
        {"type":"checkbox","id":"loud","label":"Loud"},
        {"type":"dropdown","id":"mood","label":"Mood","options":["Calm","Wild"],"default":"Wild"},
        {"type":"text","id":"title","label":"New name","default":"Take"},
        {"type":"color","id":"tint","label":"Tint","default":"#336699"},
        {"type":"button","id":"go","label":"Rename Clips","action":"rename"}],
        "actions":[{"id":"rename","steps":[{"command":"clip.rename","target":"selectedClips","params":{"name":"{title} {count}"}}]}]}"##;
    let dir = data.join(FOLDER).join("All Kinds");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(MANIFEST_FILE), all).unwrap();
    let mut d = Driver::launch(&data);
    d.open_panel();
    for (control, label) in
        [("amount", "Amount"), ("count", "Count"), ("loud", "Loud"), ("mood", "Mood"), ("title", "New name"), ("tint", "Tint"), ("go", "Rename Clips")]
    {
        let element = d.find_element(&format!("plugins.test.kinds.{control}")).unwrap_or_else(|| panic!("{control} is not drawn: {:?}", d.ids("plugins.")));
        assert!(element["label"].as_str().unwrap_or_default().starts_with(label), "{control} is named {:?}", element["label"]);
    }
    // the values go into the command: the selected clip is renamed from the text and the number
    let overlay = d.overlay();
    d.exec("timeline.select", json!({"clips": [overlay]}));
    d.frames(2);
    d.click("plugins.test.kinds.go");
    d.frames(3);
    let name = |d: &mut Driver| d.app().session.active_sequence().unwrap().video_tracks[1].items[0].name.clone();
    assert_eq!(name(&mut d), "Take 3", "{}", d.result("test.kinds"));
    // a path typed into the text field: nothing is renamed and the panel says why
    d.click("plugins.test.kinds.title");
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.type", json!({"text": "/Users/someone/secret"}));
    d.frames(4);
    d.click("plugins.test.kinds.go");
    d.frames(3);
    assert_eq!(name(&mut d), "Take 3");
    let said = d.result("test.kinds");
    assert_eq!(said["ok"], json!(false), "{said}");
    assert!(said["message"].as_str().unwrap().contains("file path"), "{said}");
    assert!(said["message"].as_str().unwrap().contains("Nothing was changed"), "{said}");
    let _ = std::fs::remove_dir_all(&data);
}

/// A data folder with one plug-in that has a text control and a button that renames the selected clips to it.
fn with_a_text(name: &str) -> PathBuf {
    let data = data_dir(name);
    let manifest = r##"{"schema":1,"id":"test.text","name":"Rename","controls":[
        {"type":"text","id":"title","label":"New name","default":"Take"},
        {"type":"button","id":"go","label":"Rename Clips","action":"rename"}],
        "actions":[{"id":"rename","steps":[{"command":"clip.rename","target":"selectedClips","params":{"name":"{title}"}}]}]}"##;
    let dir = data.join(FOLDER).join("Rename");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
    data
}

/// A text is stored when its edit ends (Tab, Enter, a press elsewhere), not at each key: storing writes the file of
/// remembered values.
#[test]
fn a_typed_text_is_stored_when_its_edit_ends() {
    let data = with_a_text("typed");
    let mut d = Driver::launch(&data);
    d.open_panel();
    let stored = |d: &mut Driver| d.exec("plugins.list", json!({}))["plugins"][0]["controls"][0]["value"].clone();
    assert_eq!(stored(&mut d), json!("Take"), "premise: the default");
    d.click("plugins.test.text.title");
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.type", json!({"text": "Opening"}));
    d.frames(4);
    assert_eq!(stored(&mut d), json!("Take"), "nothing is stored while the text is typed");
    assert!(!data.join(STATE_FILE).exists(), "and the file of remembered values is not written");
    d.ok("ui.key", json!({"key": "Tab"}));
    d.frames(4);
    assert_eq!(stored(&mut d), json!("Opening"), "the text is stored when the field is left");
    // a press right after typing takes the typed text, with no key between
    d.click("plugins.test.text.title");
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.type", json!({"text": "Closing"}));
    let overlay = d.overlay();
    d.exec("timeline.select", json!({"clips": [overlay]}));
    d.click("plugins.test.text.go");
    d.frames(3);
    let name = d.app().session.active_sequence().unwrap().video_tracks[1].items[0].name.clone();
    assert_eq!(name, "Closing", "{}", d.result("test.text"));
    let _ = std::fs::remove_dir_all(&data);
}

/// Reload reads the plug-ins again: what the last press of the old ones said is no longer shown under them.
#[test]
fn reload_forgets_what_the_last_press_said() {
    let data = with_a_text("reload-notice");
    let mut d = Driver::launch(&data);
    d.open_panel();
    d.exec("edit.deselectAll", json!({}));
    d.click("plugins.test.text.go");
    d.frames(3);
    assert_eq!(d.result("test.text")["ok"], json!(false), "premise: a press with nothing selected says why it did nothing");
    d.click("plugins.reload");
    d.frames(3);
    assert!(d.result("test.text").is_null(), "the notice of the old press is gone: {}", d.result("test.text"));
    let _ = std::fs::remove_dir_all(&data);
}

/// A Plug-ins folder that is a link is not read. The panel says so, instead of "No plug-ins yet" and the advice to put
/// a plug-in into the folder, which would change nothing.
#[cfg(unix)]
#[test]
fn a_plug_ins_folder_that_is_a_link_says_so_in_the_panel() {
    let real = with_a_text("link-target");
    let data = data_dir("link");
    std::os::unix::fs::symlink(real.join(FOLDER), data.join(FOLDER)).unwrap();
    let mut d = Driver::launch(&data);
    d.open_panel();
    let painted = d.painted();
    assert!(painted.contains("link"), "the reason is on the panel: {painted}");
    assert!(!painted.contains("No plug-ins yet"), "{painted}");
    assert!(!d.has("plugins.test.text.go"), "nothing behind the link is loaded");
    let _ = std::fs::remove_dir_all(&data);
    let _ = std::fs::remove_dir_all(&real);
}
