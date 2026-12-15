//! Craft Link in the window: the Import EffectCraft Composition form lists what the helper answers and
//! imports the composition ticked, the linked clip gets its row in the clip menu, the linked bin item
//! its row in the item menu, and the menu bar has the File ▸ Craft Link entries.
//!
//! The helper is craft-link's fake one (`crates/craft-link/examples/fake_helper.rs`: one composition,
//! id "1" named "Fake", 64x36 at 25 fps, 50 frames). Cargo builds it with craft-link's own tests:
//!
//! ```text
//! cargo test -p craft-link --no-run
//! cargo test -p filmcraft-ui-egui --test it craft_link
//! ```
//!
//! Without the binary, or when a link would start any other program (an installed EffectCraft), the
//! test prints a line that starts with SKIPPED and tests nothing: it never starts the real application.
//! With `FILMCRAFT_UI_SHOTS` set it also writes `F-import-form.png`, `F-timeline-linked.png`,
//! `F-clip-menu.png`, `F-bin-menu.png` and `F-menus.txt` there.

use std::io::Write;
use std::path::{Path, PathBuf};

use craft_link::App;
use filmcraft_engine::Session;
use serde_json::json;

use crate::support::{Drive, Launch, builder, driver, save_settled_shot, save_shot, shots_dir, with_shots};

driver! { Driver }

/// The fake helper, set as the EffectCraft every link of this process starts; the reason when it cannot be.
fn fake_helper() -> Result<PathBuf, String> {
    let helper = match std::env::var_os("CRAFT_LINK_FAKE_HELPER").filter(|v| !v.is_empty()).map(PathBuf::from) {
        Some(named) => named,
        None => {
            // Cargo runs this binary from `target/<profile>/deps` or a folder deeper; the example is in `target/<profile>/examples`
            let exe = std::env::current_exe().map_err(|e| format!("the test binary's own path is unknown: {e}"))?;
            let name = format!("fake_helper{}", std::env::consts::EXE_SUFFIX);
            let found = exe.ancestors().skip(1).take(6).map(|folder| folder.join("examples").join(&name)).find(|helper| helper.is_file());
            found.ok_or_else(|| format!("examples/{name} is not built (run `cargo test -p craft-link --no-run` first)"))?
        }
    };
    if !helper.is_file() {
        return Err(format!("{} is not a file", helper.display()));
    }
    craft_link::locate::set_override(App::Effectcraft, Some(helper.clone()));
    // the environment wins over the override: ask the search itself what a link would start
    let started = craft_link::locate::find(App::Effectcraft).map_err(|e| e.to_string())?;
    let same = |a: &Path, b: &Path| a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if !same(&started.program, &helper) {
        return Err(format!("a link would start {} and not the fake helper (is CRAFT_LINK_EFFECTCRAFT set?)", started.program.display()));
    }
    Ok(helper)
}

/// The label of the element `id`.
fn label_of(d: &mut Driver, id: &str) -> String {
    d.find_element(id).unwrap_or_else(|| panic!("no element {id}"))["label"].as_str().unwrap_or_default().to_owned()
}

/// The elements under `prefix` as lines of `id<TAB>label`.
fn rows_text(d: &mut Driver, prefix: &str) -> String {
    d.elements(prefix).iter().map(|e| format!("{}\t{}\n", e["id"].as_str().unwrap_or_default(), e["label"].as_str().unwrap_or_default())).collect()
}

#[test]
fn the_import_form_lists_the_helpers_composition_and_the_linked_clip_gets_its_menu_rows() {
    if let Err(why) = fake_helper() {
        // to the standard error itself: a run that tested nothing must show that it did
        let _ = std::io::stderr().write_all(format!("SKIPPED (craft_link_ui): {why}\n").as_bytes());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("fake.ecproj");
    std::fs::write(&project, br#"{"fake":"first save"}"#).unwrap();

    let mut s = Session::default();
    s.execute("file.newSequence", json!({"name": "Seq", "width": 640, "height": 360, "fps": 25})).unwrap();
    let mut d = Driver::open(s, with_shots(builder()));
    let mut text = String::new();

    // the menu bar: both Craft Link commands under File ▸ Craft Link
    let bar = filmcraft_ui_egui::menu_model::shipped();
    for id in ["link.importComposition", "link.refresh"] {
        let entry = bar.iter().find(|it| it.id == id).unwrap_or_else(|| panic!("{id} is not in the menu bar"));
        assert_eq!(entry.path, ["File", "Craft Link"], "{id}");
    }
    text.push_str("MENU BAR, File:\n");
    for it in bar.iter().filter(|it| it.path.first().is_some_and(|top| top == "File")) {
        text.push_str(&format!("{}\t{}\t{}\n", it.path.join(" > "), it.label, it.id));
    }

    // the menu command with a project named opens the form, which lists what the helper answers
    let before = d.app().session.project.items.len();
    d.ok("ui.menu.invoke", json!({"id": "link.importComposition", "params": {"project": project.to_string_lossy()}}));
    d.wait_for("craftLinkImport.target.0");
    let row = label_of(&mut d, "craftLinkImport.target.0");
    assert!(row.contains("Fake") && row.contains("64") && row.contains("36"), "the row names the composition and its size: {row}");
    text.push_str("\nIMPORT FORM:\n");
    text.push_str(&rows_text(&mut d, "craftLinkImport"));
    save_shot(&mut d, 3, "F-import-form.png");

    // the only composition starts ticked: Import makes it a bin item
    d.click("craftLinkImport.ok");
    d.frames(3);
    assert!(!d.has("craftLinkImport.ok"), "the form closed");
    let linked: Vec<u64> = {
        let session = &d.app().session;
        session.project.items.keys().filter(|id| filmcraft_engine::craft_link_open::is_link_item(session, **id)).map(|id| id.0).collect()
    };
    assert_eq!(linked.len(), 1, "one linked item of {} new items", d.app().session.project.items.len() - before);
    let item = linked[0];
    text.push_str(&format!("\nSTATUS LINE after Import: {}\n", d.app().ui.status));

    // on the timeline the linked clip offers the replace row, and the bin item Edit Original
    let clip = d.exec("timeline.place", json!({"item": item, "track": "V1"}))["clips"][0].as_u64().expect("a clip");
    save_settled_shot(&mut d, "F-timeline-linked.png");
    d.ok("ui.click", json!({"id": format!("timeline.clip.{clip}"), "button": "right"}));
    d.frames(3);
    assert!(d.has("timeline.clipMenu.link.replaceWithComposition"));
    text.push_str("\nCLIP MENU:\n");
    text.push_str(&rows_text(&mut d, "timeline.clipMenu."));
    save_shot(&mut d, 2, "F-clip-menu.png");
    d.ok("ui.key", json!({"key": "Escape"}));
    d.frames(3);

    d.ok("ui.click", json!({"id": format!("project.item.{item}"), "button": "right"}));
    d.frames(3);
    assert!(d.has("project.itemMenu.link.editOriginal"));
    text.push_str("\nBIN ITEM MENU:\n");
    text.push_str(&rows_text(&mut d, "project.itemMenu."));
    save_shot(&mut d, 2, "F-bin-menu.png");

    if let Some(dir) = shots_dir() {
        std::fs::write(dir.join("F-menus.txt"), text).unwrap();
    }
}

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

impl Driver {
    /// A point `x` px into the Timeline's clip area on the named track row, below the ruler.
    fn point_on_row(&mut self, row_control: &str, x: f32) -> egui::Pos2 {
        let row = crate::support::egui_rect(self.expect_rect(row_control));
        let panel = crate::support::egui_rect(self.expect_rect("panel.Timeline"));
        let top = self.element_rect("timeline.ruler").map_or(row.min.y, |ruler| row.min.y.max((ruler[1] + ruler[3]) as f32));
        egui::pos2(panel.min.x + self.app().ui.timeline.header_w + x, (top + row.max.y) / 2.0)
    }

    /// Drops `path` at `at` as the OS does: hover first, then one frame carries the file.
    fn drop_file(&mut self, at: egui::Pos2, path: &Path) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.frames(1);
        self.harness.input_mut().dropped_files.push(std::sync::Arc::new(OsFile(path.to_path_buf())));
        self.frames(1);
        self.harness.input_mut().dropped_files.clear();
        self.frames(2);
    }

    /// (start, is a linked composition) of every video clip of the active sequence, by start.
    fn video_clips(&mut self) -> Vec<(i64, bool)> {
        let session = &self.app().session;
        let Some(q) = session.active_sequence() else { return Vec::new() };
        let mut v: Vec<(i64, bool)> =
            q.video_tracks.iter().flat_map(|t| t.items.iter()).map(|c| (c.start.0, filmcraft_engine::craft_link_open::is_link_item(session, c.item))).collect();
        v.sort();
        v
    }
}

/// A `.craftlink` file for the fake helper's composition, beside a fake `.ecproj`, in `dir`.
fn link_file_in(dir: &Path) -> PathBuf {
    let project = dir.join("fake.ecproj");
    std::fs::write(&project, br#"{"fake":"first save"}"#).unwrap();
    let link = dir.join(craft_link::linkfile::file_name_for(&project, "Fake"));
    craft_link::linkfile::LinkFile::new_for(App::Effectcraft, &project, &link, "1", "Fake").write(&link).unwrap();
    link
}

/// A `.craftlink` dropped from the OS on a timeline row is imported and placed at once, where the pointer
/// is: the clip's left edge is under the drop point.
#[test]
fn a_craft_link_file_dropped_on_the_timeline_is_placed_at_the_drop_point() {
    if let Err(why) = fake_helper() {
        let _ = std::io::stderr().write_all(format!("SKIPPED (craft_link_ui drop): {why}\n").as_bytes());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let link = link_file_in(dir.path());
    let still = dir.path().join("still.png");
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 140, 220, 255])).save(&still).unwrap();

    let mut s = Session::default();
    s.execute("file.newSequence", json!({"name": "Seq", "width": 640, "height": 360, "fps": 25})).unwrap();
    let mut d = Driver::open(s, with_shots(builder()));
    d.app().session.prefs.timeline.drop_import_to_timeline = true;

    // an ordinary still first, on V2 near the start: the sequence has content, so the view keeps its scale
    let first = d.point_on_row("timeline.track.V2.target", 20.0);
    d.drop_file(first, &still);
    assert_eq!(d.video_clips().len(), 1, "the still was placed: {}", d.app().ui.status);

    let at = d.point_on_row("timeline.track.V1.target", 400.0);
    d.drop_file(at, &link);
    let status = d.app().ui.status.clone();
    let linked: Vec<(u64, i64)> = {
        let session = &d.app().session;
        let q = session.active_sequence().expect("a sequence");
        q.video_tracks
            .iter()
            .flat_map(|t| t.items.iter())
            .filter(|c| filmcraft_engine::craft_link_open::is_link_item(session, c.item))
            .map(|c| (c.id.0, c.start.0))
            .collect()
    };
    assert_eq!(linked.len(), 1, "one linked clip placed at {at:?}: {status}");
    assert!(linked[0].1 > 0, "placed at the pointer, not at the start of the sequence: {status}");
    d.frames(2);
    let clip = d.expect_rect(&format!("timeline.clip.{}", linked[0].0));
    let left = clip[0] as f32;
    assert!((left - at.x).abs() <= 4.0, "the clip starts under the pointer: clip left {left}, drop x {}", at.x);
    save_settled_shot(&mut d, "F-drop-timeline.png");
}

/// The first thing dropped on a new, empty sequence can be a `.craftlink`: as for any movie whose size differs
/// from the sequence, the Clip Mismatch question comes first; Keep Existing Settings places it.
#[test]
fn a_craft_link_file_is_the_first_clip_of_an_empty_sequence() {
    if let Err(why) = fake_helper() {
        let _ = std::io::stderr().write_all(format!("SKIPPED (craft_link_ui first drop): {why}\n").as_bytes());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let link = link_file_in(dir.path());
    let mut s = Session::default();
    s.execute("file.newSequence", json!({"name": "Seq", "width": 640, "height": 360, "fps": 25})).unwrap();
    let mut d = Driver::open(s, builder());
    d.app().session.prefs.timeline.drop_import_to_timeline = true;
    let at = d.point_on_row("timeline.track.V1.target", 240.0);
    d.drop_file(at, &link);
    let asked = d.ok("ui.inspect", json!({}))["dialogs"].as_array().is_some_and(|all| all.iter().any(|dialog| dialog["key"] == "clipMismatch"));
    assert!(asked, "a 64x36 composition in a 640x360 sequence asks first: {}", d.app().ui.status);
    d.ok("ui.click", json!({"label": "Keep Existing Settings"}));
    d.frames(3);
    let status = d.app().ui.status.clone();
    let items = d.app().session.project.items.len();
    let clips = d.video_clips();
    assert_eq!(clips.len(), 1, "one clip placed ({items} items): {status}");
    assert!(clips[0].0 > 0, "placed at the pointer: {status}");
    assert!(clips[0].1, "the clip is the linked composition: {status}");
}

/// Edit ▸ "Copy as Craft Link" sits right after Copy, is grey with nothing selected and enabled with a sequence
/// selected in the Project panel. Run in the window it writes the sequence's `.craftlink` into `Craft Link/` beside
/// the saved project; this harness has no clipboard hook, so it says the files could not go on the clipboard (and
/// the real clipboard is never touched).
#[test]
fn copy_as_craft_link_is_in_the_edit_menu_and_writes_the_link_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::default();
    let seq = s.execute("file.newSequence", json!({"name": "Seq", "width": 640, "height": 360, "fps": 25})).unwrap();
    let seq = seq["item"].as_u64().or_else(|| s.state.active_sequence.map(|i| i.0)).expect("the sequence item");
    let project = dir.path().join("film.fcproj");
    s.execute("file.saveAs", json!({"path": project.to_string_lossy()})).unwrap();
    let mut d = Driver::open(s, with_shots(builder()));

    let bar = filmcraft_ui_egui::menu_model::shipped();
    let edit: Vec<_> = bar.iter().filter(|it| it.path.first().is_some_and(|top| top == "Edit")).collect();
    let at = edit.iter().position(|it| it.id == "link.copySequence").expect("Copy as Craft Link is in the Edit menu");
    assert_eq!(edit[at].label, "Copy as Craft Link");
    assert!(at > 0 && edit[at - 1].id == "edit.copy", "right after Copy: {:?}", edit.iter().map(|it| it.id.as_str()).collect::<Vec<_>>());

    let row = |d: &mut Driver| {
        let rows = d.ok("ui.menu.list", json!({}));
        rows.as_array().and_then(|all| all.iter().find(|r| r["id"] == "link.copySequence").cloned()).expect("a live Edit row")
    };
    let mut text = String::from("EDIT MENU (live rows):\n");
    let grey = row(&mut d);
    text.push_str(&format!("nothing selected\t{}\tenabled={}\n", grey["label"], grey["enabled"]));
    assert_eq!(grey["enabled"], json!(false), "grey with no sequence selected");
    d.exec("project.select", json!({"items": [seq]}));
    d.ok("ui.set", json!({"focused": "Project"}));
    d.frames(2);
    let live = row(&mut d);
    text.push_str(&format!("sequence selected\t{}\tenabled={}\tshortcut={}\n", live["label"], live["enabled"], live["shortcut"]));
    assert_eq!(live["enabled"], json!(true), "enabled with the sequence selected");
    save_settled_shot(&mut d, "F-copy-selected.png");

    let reply = d.call("ui.menu.invoke", json!({"id": "link.copySequence", "params": {}}));
    assert_ne!(reply["ok"], json!(true), "no clipboard hook here, so the copy cannot finish: {reply}");
    let answer = reply.to_string();
    text.push_str(&format!("invoke without a clipboard hook\t{answer}\n"));
    assert!(answer.contains("clipboard"), "says the clipboard could not take the files: {answer}");
    let folder = dir.path().join("Craft Link");
    let written: Vec<PathBuf> = std::fs::read_dir(&folder).map(|it| it.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default();
    text.push_str(&format!("written\t{:?}\n", written.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect::<Vec<_>>()));
    assert_eq!(written.len(), 1, "one link file beside the saved project");
    let link = craft_link::linkfile::LinkFile::read(&written[0]).expect("a link file");
    assert_eq!(link.app, App::Filmcraft);
    assert_eq!(link.name, "Seq");
    if let Some(dir) = shots_dir() {
        std::fs::write(dir.join("F-copy-menu.txt"), text).unwrap();
    }
}
