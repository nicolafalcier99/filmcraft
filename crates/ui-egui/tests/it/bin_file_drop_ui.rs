//! Files dropped from the OS straight onto a folder in the Project panel.

use std::path::{Path, PathBuf};

use filmcraft_project::{BinEntry, BinId};
use serde_json::json;

use crate::support::{Drive, Launch, builder, demo_session, egui_rect};

crate::support::driver!(Driver);

/// A file the OS dropped on the window, as the native integration hands it to egui.
#[derive(Debug)]
struct OsFile(PathBuf);

impl egui::DroppedFile for OsFile {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn fixtures() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/ui-egui/bin-drop");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A small generated PNG still.
fn still(dir: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 140, 220, 255])).save(&path).unwrap();
    path
}

impl Driver {
    /// The demo project with an empty folder "Shots" at the top of the Project panel.
    fn with_bin() -> (Self, BinId) {
        let mut session = demo_session();
        let made = session.execute("file.newBin", json!({"name": "Shots"})).unwrap();
        let bin = BinId(made["bin"].as_u64().unwrap());
        let mut d = Self::open(session, builder());
        d.exec("project.view.set", json!({"view": "list"}));
        d.frames(3);
        (d, bin)
    }

    fn drop_on(&mut self, id: &str, path: &Path) {
        let at = egui_rect(self.expect_rect(id)).center();
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.frames(1);
        self.harness.input_mut().dropped_files.push(std::sync::Arc::new(OsFile(path.to_path_buf())));
        self.frames(1);
        self.harness.input_mut().dropped_files.clear();
        self.frames(3);
    }

    /// The names in `bin`, a folder marked with a slash.
    fn names(&mut self, bin: BinId) -> Vec<String> {
        let project = &self.app().session.project;
        let Some(bin) = project.root.find_bin(bin) else { return Vec::new() };
        bin.children
            .iter()
            .filter_map(|child| match child {
                BinEntry::Item(id) => project.item(*id).map(|item| item.name.clone()),
                BinEntry::Bin(inner) => Some(format!("{}/", inner.name)),
            })
            .collect()
    }

    fn top(&mut self) -> Vec<String> {
        let root = self.app().session.project.root.id;
        self.names(root)
    }
}

#[test]
fn a_file_dropped_on_a_folder_lands_in_it() {
    let (mut d, bin) = Driver::with_bin();
    let top = d.top();
    let file = still(&fixtures(), "onto-folder.png");
    d.drop_on(&format!("project.bin.{}", bin.0), &file);
    assert_eq!(d.names(bin), ["onto-folder.png"], "{}", d.app().ui.status);
    assert_eq!(d.top(), top, "the top of the project is as it was");

    d.exec("edit.undo", json!({}));
    assert!(d.names(bin).is_empty(), "one undo takes the drop back");
}

#[test]
fn a_folder_dropped_on_a_folder_becomes_a_folder_inside_it() {
    let (mut d, bin) = Driver::with_bin();
    let top = d.top();
    let folder = fixtures().join("Takes");
    still(&folder, "take.png");
    d.drop_on(&format!("project.bin.{}", bin.0), &folder);
    assert_eq!(d.names(bin), ["Takes/"], "{}", d.app().ui.status);
    assert_eq!(d.top(), top);
}

#[test]
fn a_file_dropped_on_a_folder_in_the_icon_view_lands_in_it() {
    let (mut d, bin) = Driver::with_bin();
    d.exec("project.view.set", json!({"view": "icon"}));
    d.frames(3);
    let file = still(&fixtures(), "onto-icon.png");
    d.drop_on(&format!("project.bin.{}", bin.0), &file);
    assert_eq!(d.names(bin), ["onto-icon.png"], "{}", d.app().ui.status);
}

#[test]
fn files_held_over_a_closed_folder_open_it() {
    let (mut d, bin) = Driver::with_bin();
    let inner = d.app().session.execute("file.newBin", json!({"name": "Inside", "parent": bin.0})).unwrap();
    let row = format!("project.bin.{}", inner["bin"].as_u64().unwrap());
    // a new folder opens its parent: close it as the user would
    if d.has(&row) {
        let parent = d.expect_rect(&format!("project.bin.{}", bin.0));
        let at = egui::pos2(parent[0] as f32 + 12.0, (parent[1] + parent[3] / 2.0) as f32);
        d.ok("ui.click", json!({"x": at.x, "y": at.y}));
        d.frames(3);
    }
    assert!(!d.has(&row), "premise: the folder is closed");
    let at = egui_rect(d.expect_rect(&format!("project.bin.{}", bin.0))).center();
    d.harness.input_mut().events.push(egui::Event::PointerMoved(at));
    d.harness.input_mut().hovered_files.push(egui::HoveredFile { path: Some(fixtures().join("held.png")), ..Default::default() });
    d.frames(1);
    assert!(!d.has(&row), "not at once");
    d.frames(90);
    assert!(d.has(&row), "files resting on the folder open it");
}
