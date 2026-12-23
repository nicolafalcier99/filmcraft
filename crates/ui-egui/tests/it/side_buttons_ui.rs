//! The mouse's Back and Forward buttons: through the folders of the panel they are over.

use craft::ui::runtime::commands::{ClipItem, ClipboardHandle};
use egui::PointerButton::{self, Extra1, Extra2};
use filmcraft_ui_egui::state::Tool;
use serde_json::json;

use crate::support::{Drive, Launch, current_crumb, driver};

driver!(Driver);

impl Driver {
    /// A press and release of `button` over the middle of the element `over`.
    fn side(&mut self, over: &str, button: PointerButton) {
        let [x, y, w, h] = self.element(over).unwrap_or_else(|| panic!("no {over}"));
        let pos = egui::pos2(x + w / 2.0, y + h / 2.0);
        self.harness.input_mut().events.push(egui::Event::PointerMoved(pos));
        self.frames(2);
        for pressed in [true, false] {
            self.harness.input_mut().events.push(egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() });
            self.frames(2);
        }
        self.frames(3);
    }

    fn crumb(&mut self) -> String {
        current_crumb(&self.harness, "project.breadcrumb").unwrap_or_default()
    }

    fn open(&mut self, bin: u64) {
        self.ok("ui.menu.invoke", json!({"id": "projectPanel.openBin", "params": {"bin": bin, "how": "inPlace"}}));
        self.frames(3);
    }
}

#[test]
fn back_and_forward_walk_the_folders_opened_in_the_project_panel() {
    let mut d = Driver::demo();
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    let outer = d.exec("file.newBin", json!({"name": "Outer"}))["bin"].as_u64().unwrap();
    let inner = d.exec("file.newBin", json!({"name": "Inner", "parent": outer}))["bin"].as_u64().unwrap();
    d.frames(2);
    let top = d.crumb();
    d.open(outer);
    d.open(inner);
    assert_eq!(d.crumb(), "Inner");

    d.side("panel.Project", Extra1);
    assert_eq!(d.crumb(), "Outer");
    d.side("panel.Project", Extra1);
    assert_eq!(d.crumb(), top);
    // nothing earlier: the button does nothing
    d.side("panel.Project", Extra1);
    assert_eq!(d.crumb(), top);
    d.side("panel.Project", Extra2);
    assert_eq!(d.crumb(), "Outer");
    d.side("panel.Project", Extra2);
    assert_eq!(d.crumb(), "Inner");
    d.side("panel.Project", Extra2);
    assert_eq!(d.crumb(), "Inner");
}

#[test]
fn back_and_forward_walk_the_media_browsers_folders_only_over_it() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("Selects");
    std::fs::create_dir(&sub).unwrap();
    let mut d = Driver::demo();
    d.ok("ui.panel.show", json!({"panel": "MediaBrowser"}));
    d.exec("mediaBrowser.navigate", json!({"path": dir.path()}));
    d.exec("mediaBrowser.navigate", json!({"path": sub}));
    d.frames(3);
    let at = |d: &mut Driver| std::path::PathBuf::from(filmcraft_engine::media_browser::current_dir(&d.app().session));

    // over the Timeline the buttons do nothing
    d.side("panel.Timeline", Extra1);
    assert_eq!(at(&mut d), sub);
    d.side("panel.MediaBrowser", Extra1);
    assert_eq!(at(&mut d), dir.path());
    d.side("panel.MediaBrowser", Extra2);
    assert_eq!(at(&mut d), sub);
}

#[test]
fn a_side_button_with_a_command_runs_it_instead_of_walking() {
    let mut d = Driver::demo();
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    let bin = d.exec("file.newBin", json!({"name": "Selects"}))["bin"].as_u64().unwrap();
    d.frames(2);
    d.open(bin);
    d.exec("prefs.set", json!({"key": "mouse.back", "value": "tool.razor"}));
    assert_ne!(d.app().ui.tool, Tool::Razor);

    d.side("panel.Project", Extra1);
    assert_eq!(d.app().ui.tool, Tool::Razor);
    assert_eq!(d.crumb(), "Selects", "the button's command takes the place of walking back");
    // the other button keeps walking
    d.exec("prefs.set", json!({"key": "mouse.back", "value": ""}));
    d.side("panel.Project", Extra1);
    d.side("panel.Project", Extra2);
    assert_eq!(d.crumb(), "Selects");
    // and a command runs over any panel
    d.exec("tool.selection", json!({}));
    d.exec("prefs.set", json!({"key": "mouse.forward", "value": "tool.razor"}));
    d.side("panel.Timeline", Extra2);
    assert_eq!(d.app().ui.tool, Tool::Razor);
}

/// A button's command obeys the rules of the panel in focus, as its key does: Clear in Effect Controls removes the
/// selected effect and keeps the clip, and Mark In in the Source monitor marks the source.
#[test]
fn a_side_buttons_command_goes_where_its_key_would() {
    let mut d = Driver::demo();
    let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].id.0;
    d.exec("effects.apply", json!({"clips": [clip], "effect": "gaussian_blur"}));
    d.exec("timeline.select", json!({"clips": [clip]}));
    d.exec("effects.select", json!({"clip": clip, "effect": "gaussian_blur"}));
    d.exec("prefs.set", json!({"key": "mouse.back", "value": "edit.clear"}));
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    d.frames(3);
    let blurred = |d: &mut Driver| {
        let found = d.app().session.active_sequence().unwrap().find_item(filmcraft_project::ClipId(clip)).map(|(_, it)| it.effects.clone());
        found.expect("the clip stays").iter().any(|e| e.effect == "gaussian_blur")
    };
    assert!(blurred(&mut d));
    d.side("panel.EffectControls", Extra1);
    assert!(!blurred(&mut d), "the effect is removed");

    d.exec("source.open", json!({"item": 5}));
    d.ok("ui.panel.show", json!({"panel": "Source"}));
    d.frames(3);
    d.exec("prefs.set", json!({"key": "mouse.forward", "value": "markers.markIn"}));
    let marks = |d: &mut Driver| {
        let session = &d.app().session;
        let source = format!("{:?}", session.project.item(filmcraft_project::ItemId(5)));
        (source, session.active_sequence().unwrap().mark_in)
    };
    let before = marks(&mut d);
    d.side("panel.Source", Extra2);
    let after = marks(&mut d);
    assert_ne!(after.0, before.0, "the source is marked: {}", d.app().ui.status);
    assert_eq!(after.1, before.1, "the sequence is not");
}

/// With a text field holding the keyboard, a side button's Paste goes into the field and its Clear leaves the
/// sequence alone, as the field's own keys do; with none, Paste pastes the copied clip.
#[test]
fn a_side_buttons_paste_and_clear_leave_the_sequence_to_a_focused_text_field() {
    let mut d = Driver::demo();
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].id.0;
    d.exec("timeline.select", json!({"clips": [clip]}));
    d.exec("edit.copy", json!({}));
    d.exec("playhead.end", json!({}));
    d.exec("prefs.set", json!({"key": "mouse.forward", "value": "edit.paste"}));
    d.exec("prefs.set", json!({"key": "mouse.back", "value": "edit.clear"}));
    d.frames(3);
    let sequence = |d: &mut Driver| format!("{:?}", d.app().session.active_sequence());

    let before = sequence(&mut d);
    d.side("panel.Project", Extra2);
    assert_ne!(sequence(&mut d), before, "with no field focused the clip is pasted: {}", d.app().ui.status);

    d.ok("ui.click", json!({"id": "project.search"}));
    d.frames(3);
    assert!(d.harness.ctx.text_edit_focused(), "premise: the search field has the keyboard");
    let _ = ClipboardHandle::of(&d.harness.ctx).offer(&[ClipItem::Text("hello".into())]).unwrap();
    d.exec("playhead.end", json!({}));
    d.exec("timeline.select", json!({"clips": [clip]}));
    let before = sequence(&mut d);
    d.side("project.search", Extra2);
    assert_eq!(sequence(&mut d), before, "Paste is the field's");
    assert_eq!(d.find_element("project.search").expect("the field")["value"], json!("hello"));
    d.side("project.search", Extra1);
    assert_eq!(sequence(&mut d), before, "Clear does not reach the sequence");
}
