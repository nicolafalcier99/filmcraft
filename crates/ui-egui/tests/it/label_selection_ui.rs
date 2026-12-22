//! Headless UI tests of the Label submenu of the Timeline clip menu and the Project panel item menu: a right click on
//! a selected clip or item labels the whole selection in one undo step, and a right click outside the selection labels
//! only what was clicked, as the menus' other rows do (Interpret Footage, Create Proxies, Clear).

use filmcraft_project::{ClipId, Label};

use crate::support::{Drive, Launch, builder, demo_session, driver};
use serde_json::json;

driver!(Driver);

impl Driver {
    fn demo() -> Self {
        Self::open(demo_session(), builder())
    }

    /// The label of the clip `clip` of the active sequence.
    fn clip_label(&mut self, clip: ClipId) -> Label {
        self.app().session.active_sequence().unwrap().find_item(clip).unwrap().1.label
    }

    /// The label of the project item `item`.
    fn item_label(&mut self, item: u64) -> Label {
        self.app().session.project.item(filmcraft_project::ItemId(item)).unwrap().label
    }

    /// Right-clicks the timeline clip `clip` and picks `label` in its Label submenu.
    fn label_clip(&mut self, clip: ClipId, label: Label) {
        self.ok("ui.click", json!({"id": format!("timeline.clip.{}", clip.0), "fx": 0.5, "button": "right"}));
        self.frames(3);
        self.click("timeline.clipMenu.edit.label");
        self.click(&format!("timeline.clipMenu.label.{}", label.name()));
        self.frames(2);
    }

    /// Right-clicks the Project panel item `item` and picks `label` in its Label submenu.
    fn label_item(&mut self, item: u64, label: Label) {
        self.ok("ui.click", json!({"id": format!("project.item.{item}"), "fx": 0.3, "button": "right"}));
        self.frames(3);
        self.click("project.itemMenu.label");
        self.click(&format!("project.itemMenu.label.{}", label.name()));
        self.frames(2);
    }
}

#[test]
fn a_label_picked_on_a_selected_timeline_clip_labels_every_selected_clip_in_one_undo_step() {
    let mut d = Driver::demo();
    let clips: Vec<ClipId> = d.app().session.active_sequence().unwrap().video_tracks[0].items.iter().map(|it| it.id).collect();
    assert!(clips.len() >= 3, "the demo sequence needs three clips on its first video track");
    let (a, b, c) = (clips[0], clips[1], clips[2]);
    let before = [d.clip_label(a), d.clip_label(b), d.clip_label(c)];
    assert!(!before.contains(&Label::Forest), "the test label must be a new one: {before:?}");
    d.exec("timeline.select", json!({"clips": [a.0, b.0]}));
    d.frames(3);
    let undo = d.app().session.history.undo.len();
    // right-click the second of the two selected clips
    d.label_clip(b, Label::Forest);
    assert_eq!(d.clip_label(a), Label::Forest, "the other selected clip is labelled too");
    assert_eq!(d.clip_label(b), Label::Forest);
    assert_eq!(d.clip_label(c), before[2], "an unselected clip is untouched");
    assert_eq!(d.app().session.history.undo.len(), undo + 1, "one undo step for the whole selection");
    // one undo step puts both back
    d.exec("edit.undo", json!({}));
    assert_eq!([d.clip_label(a), d.clip_label(b)], [before[0], before[1]]);
}

#[test]
fn a_label_picked_on_an_unselected_timeline_clip_labels_only_that_clip() {
    let mut d = Driver::demo();
    let clips: Vec<ClipId> = d.app().session.active_sequence().unwrap().video_tracks[0].items.iter().map(|it| it.id).collect();
    assert!(clips.len() >= 3, "the demo sequence needs three clips on its first video track");
    let (a, b, c) = (clips[0], clips[1], clips[2]);
    let before = [d.clip_label(a), d.clip_label(b)];
    d.exec("timeline.select", json!({"clips": [a.0, b.0]}));
    d.frames(3);
    d.label_clip(c, Label::Forest);
    assert_eq!(d.clip_label(c), Label::Forest);
    assert_eq!([d.clip_label(a), d.clip_label(b)], before, "the clips selected before the click are untouched");
}

/// Three audio items imported into the demo project, shown in the Project panel's list view.
fn three_items(d: &mut Driver) -> [u64; 3] {
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    d.exec("project.view.set", json!({"view": "list"}));
    let wav: std::sync::Arc<[u8]> = filmcraft_engine::previews::write_wav_f32(&[0.0; 9_600], 48_000).into();
    let items: Vec<u64> = ["/takes/a.wav", "/takes/b.wav", "/takes/c.wav"]
        .iter()
        .map(|n| filmcraft_engine::commands::import_bytes(&mut d.harness.state_mut().session, n, wav.clone(), None).unwrap().0)
        .collect();
    d.frames(4);
    [items[0], items[1], items[2]]
}

#[test]
fn a_label_picked_on_a_selected_project_item_labels_every_selected_item_in_one_undo_step() {
    let mut d = Driver::demo();
    let [a, b, c] = three_items(&mut d);
    let before = [d.item_label(a), d.item_label(b), d.item_label(c)];
    assert!(!before.contains(&Label::Forest), "the test label must be a new one: {before:?}");
    d.exec("project.select", json!({"items": [a, b]}));
    d.frames(4);
    let undo = d.app().session.history.undo.len();
    // right-click the second of the two selected items
    d.label_item(b, Label::Forest);
    assert_eq!(d.item_label(a), Label::Forest, "the other selected item is labelled too");
    assert_eq!(d.item_label(b), Label::Forest);
    assert_eq!(d.item_label(c), before[2], "an unselected item is untouched");
    assert_eq!(d.app().session.history.undo.len(), undo + 1, "one undo step for the whole selection");
    assert_eq!(d.app().session.state.project_selection.iter().map(|i| i.0).collect::<Vec<_>>(), vec![a, b], "the selection stays");
    // one undo step puts both back
    d.exec("edit.undo", json!({}));
    assert_eq!([d.item_label(a), d.item_label(b)], [before[0], before[1]]);
}

#[test]
fn a_label_picked_on_an_unselected_project_item_labels_only_that_item() {
    let mut d = Driver::demo();
    let [a, b, c] = three_items(&mut d);
    let before = [d.item_label(a), d.item_label(b)];
    d.exec("project.select", json!({"items": [a, b]}));
    d.frames(4);
    d.label_item(c, Label::Forest);
    assert_eq!(d.item_label(c), Label::Forest);
    assert_eq!([d.item_label(a), d.item_label(b)], before, "the items selected before the click are untouched");
}

#[test]
fn a_custom_colour_picked_on_a_selected_project_item_colours_every_selected_item_in_one_undo_step() {
    let mut d = Driver::demo();
    let [a, b, c] = three_items(&mut d);
    let teal = filmcraft_project::HexColor([18, 171, 205]);
    d.exec("colors.addCustom", json!({"color": teal.hex()}));
    d.exec("project.select", json!({"items": [a, b]}));
    d.frames(4);
    let custom = |d: &mut Driver, item: u64| d.app().session.project.item(filmcraft_project::ItemId(item)).unwrap().custom_label_color;
    let undo = d.app().session.history.undo.len();
    d.ok("ui.click", json!({"id": format!("project.item.{b}"), "fx": 0.3, "button": "right"}));
    d.frames(3);
    d.click("project.itemMenu.label");
    d.click(&format!("project.itemMenu.label.custom.{}", teal.hex()));
    d.frames(2);
    assert_eq!(custom(&mut d, a), Some(teal), "the other selected item gets the colour too");
    assert_eq!(custom(&mut d, b), Some(teal));
    assert_eq!(custom(&mut d, c), None, "an unselected item is untouched");
    assert_eq!(d.app().session.history.undo.len(), undo + 1, "one undo step for the whole selection");
}

#[test]
fn a_label_picked_on_a_project_item_leaves_the_selected_timeline_clip_alone() {
    let mut d = Driver::demo();
    let [a, b, _] = three_items(&mut d);
    let clip = d.app().session.active_sequence().unwrap().video_tracks.iter().flat_map(|t| &t.items).next().expect("the demo timeline has a clip").id;
    let before = d.clip_label(clip);
    assert_ne!(before, Label::Forest, "the test label must be a new one");
    d.exec("timeline.select", json!({"clips": [clip.0]}));
    d.exec("project.select", json!({"items": [a, b]}));
    d.frames(4);
    assert!(d.app().session.state.selection.contains(&clip), "the clip is still selected in the timeline");
    d.label_item(b, Label::Forest);
    assert_eq!([d.item_label(a), d.item_label(b)], [Label::Forest; 2]);
    assert_eq!(d.clip_label(clip), before, "the timeline clip was not a target of the Project panel's menu");
}
