//! Craft Link coming in (phase 2, the Premiere half of "After Effects into Premiere Pro"): `.craftlink` files and
//! EffectCraft projects pasted from the system clipboard or dropped on the Timeline. The real `FilmcraftApp` under
//! `egui_kittest`, an in-memory desktop clipboard (never the real one) and craft-link's fake helper
//! (`crates/craft-link/examples/fake_helper.rs`: one composition "1" named "Fake"):
//!
//! ```text
//! cargo test -p craft-link --no-run
//! cargo test -p filmcraft-ui-egui --test it craft_link_in
//! ```
//!
//! Without the helper binary, or when a link would start any other program, a test prints a line that starts with
//! SKIPPED and tests nothing: it never starts the real application.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::channel};

use craft::platform::clipboard::{Clipboard, ClipboardBackend, ClipboardError, ClipboardImage, Flavor, MemoryClipboard, URI_LIST};
use craft::window::system::NoWindows;
use craft_link::App;
use filmcraft_engine::Session;
use filmcraft_ui_egui::{
    FilmcraftApp,
    framework::{HostServices, install_headless_with},
};
use serde_json::json;

use crate::support::{Drive, builder, driver, start};

struct SharedClipboard(Arc<Mutex<MemoryClipboard>>);

impl ClipboardBackend for SharedClipboard {
    fn write(&mut self, flavors: &[Flavor]) -> Result<usize, ClipboardError> {
        self.0.lock().unwrap().write(flavors)
    }
    fn read(&mut self, mimes: &[&str], limit: u64) -> Result<Option<Flavor>, ClipboardError> {
        self.0.lock().unwrap().read(mimes, limit)
    }
    fn read_image(&mut self, limit: u64) -> Result<Option<ClipboardImage>, ClipboardError> {
        self.0.lock().unwrap().read_image(limit)
    }
    fn read_files(&mut self, limit: usize) -> Result<Option<Vec<PathBuf>>, ClipboardError> {
        self.0.lock().unwrap().read_files(limit)
    }
    fn has(&mut self, mimes: &[&str]) -> bool {
        self.0.lock().unwrap().has(mimes)
    }
    fn formats(&mut self) -> Vec<String> {
        self.0.lock().unwrap().formats()
    }
}

driver! {
    Driver {
        clipboard: Arc<Mutex<MemoryClipboard>>,
    }
}

/// The fake helper, set as the EffectCraft every link of this process starts; the reason when it cannot be.
fn fake_helper() -> Result<PathBuf, String> {
    let helper = match std::env::var_os("CRAFT_LINK_FAKE_HELPER").filter(|v| !v.is_empty()).map(PathBuf::from) {
        Some(named) => named,
        None => {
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
    let started = craft_link::locate::find(App::Effectcraft).map_err(|e| e.to_string())?;
    let same = |a: &Path, b: &Path| a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if !same(&started.program, &helper) {
        return Err(format!("a link would start {} and not the fake helper (is CRAFT_LINK_EFFECTCRAFT set?)", started.program.display()));
    }
    Ok(helper)
}

/// Whether the fake helper is ready; prints SKIPPED for `test` when it is not.
fn helper_ready(test: &str) -> bool {
    match fake_helper() {
        Ok(_) => true,
        Err(why) => {
            let _ = std::io::stderr().write_all(format!("SKIPPED (craft_link_in {test}): {why}\n").as_bytes());
            false
        }
    }
}

/// A fake `.ecproj` in `dir`, and a `.craftlink` for its composition "1".
fn project_and_link(dir: &Path) -> (PathBuf, PathBuf) {
    let project = dir.join("fake.ecproj");
    std::fs::write(&project, br#"{"fake":"first save"}"#).unwrap();
    let link = dir.join(craft_link::linkfile::file_name_for(&project, "Fake"));
    craft_link::linkfile::LinkFile::new_for(App::Effectcraft, &project, &link, "1", "Fake").write(&link).unwrap();
    (project, link)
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
    /// A window over one empty 640x360 sequence, its clipboard in memory.
    fn new() -> Self {
        Self::new_with(builder())
    }

    /// [`Self::new`] on the harness `b` (with pictures, see `support::with_shots`).
    fn new_with(b: egui_kittest::HarnessBuilder<FilmcraftApp>) -> Self {
        let mut session = Session::default();
        session.execute("file.newSequence", json!({"name": "Seq", "width": 640, "height": 360, "fps": 25})).unwrap();
        Self::on(session, b)
    }

    /// A window over `session`, its clipboard in memory.
    fn on(session: Session, b: egui_kittest::HarnessBuilder<FilmcraftApp>) -> Self {
        let (tx, rx) = channel();
        let clipboard = Arc::new(Mutex::new(MemoryClipboard::default()));
        let services = HostServices { clipboard: Clipboard::new(SharedClipboard(clipboard.clone())), ..HostServices::headless() };
        let harness = b.build_eframe(move |cc| {
            install_headless_with(&cc.egui_ctx, Arc::new(NoWindows), services);
            FilmcraftApp::new(session, &cc.egui_ctx).with_control(rx)
        });
        start(Driver { harness, tx, clipboard })
    }

    /// `path` on the clipboard as a copied file (a `text/uri-list` line, as Finder and Copy as Craft Link write it).
    fn copy_file(&mut self, path: &Path) {
        self.copy_files(&[path]);
    }

    /// [`Self::copy_file`] of several files.
    fn copy_files(&mut self, paths: &[&Path]) {
        let mut uri = String::new();
        for path in paths {
            let text = path.to_string_lossy().replace('\\', "/");
            let text = if text.starts_with('/') { text } else { format!("/{text}") };
            uri.push_str("file://");
            for &byte in text.as_bytes() {
                if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
                    uri.push(char::from(byte));
                } else {
                    uri.push_str(&format!("%{byte:02X}"));
                }
            }
            uri.push_str("\r\n");
        }
        self.clipboard.lock().unwrap().write(&[Flavor::new(URI_LIST, uri.into_bytes())]).unwrap();
    }

    /// Cmd+V as egui-winit delivers it when the clipboard holds files and no text: only the release arrives.
    fn paste(&mut self) {
        let modifiers = egui::Modifiers::COMMAND;
        let key = |pressed| egui::Event::Key { key: egui::Key::V, physical_key: Some(egui::Key::V), pressed, repeat: false, modifiers };
        self.harness.input_mut().events.extend([egui::Event::ModifiersChanged(modifiers), key(false)]);
        self.frames(1);
        self.harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        self.frames(2);
    }

    /// Cmd+V as this tree's egui-winit delivers it on macOS and Windows when the clipboard holds files and no text:
    /// the press becomes an EMPTY `Paste` event (`regular_paste_event`), then the release arrives.
    fn paste_as_winit_sends_it(&mut self) {
        let modifiers = egui::Modifiers::COMMAND;
        let release = egui::Event::Key { key: egui::Key::V, physical_key: Some(egui::Key::V), pressed: false, repeat: false, modifiers };
        self.harness.input_mut().events.extend([egui::Event::ModifiersChanged(modifiers), egui::Event::Paste(String::new()), release]);
        self.frames(1);
        self.harness.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        self.frames(2);
    }

    /// A point `x` px into the Timeline's clip area on the named track row, below the ruler.
    fn point_on_row(&mut self, row_control: &str, x: f32) -> egui::Pos2 {
        let row = crate::support::egui_rect(self.expect_rect(row_control));
        let panel = crate::support::egui_rect(self.expect_rect("panel.Timeline"));
        let top = self.element_rect("timeline.ruler").map_or(row.min.y, |ruler| row.min.y.max((ruler[1] + ruler[3]) as f32));
        egui::pos2(panel.min.x + self.app().ui.timeline.header_w + x, (top + row.max.y) / 2.0)
    }

    /// Drops `path` at `at` as the OS does: hover first, then one frame carries the file.
    fn drop_file(&mut self, at: egui::Pos2, path: &Path) {
        self.drop_files(at, &[path]);
    }

    /// [`Self::drop_file`] of several files.
    fn drop_files(&mut self, at: egui::Pos2, paths: &[&Path]) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.frames(1);
        for path in paths {
            self.harness.input_mut().dropped_files.push(Arc::new(OsFile(path.to_path_buf())));
        }
        self.frames(1);
        self.harness.input_mut().dropped_files.clear();
        self.frames(2);
    }

    /// The start of every linked video clip of the active sequence, in order.
    fn linked_starts(&mut self) -> Vec<i64> {
        let session = &self.app().session;
        let Some(q) = session.active_sequence() else { return Vec::new() };
        let mut v: Vec<i64> = q
            .video_tracks
            .iter()
            .flat_map(|t| t.items.iter())
            .filter(|c| filmcraft_engine::craft_link_open::is_link_item(session, c.item))
            .map(|c| c.start.0)
            .collect();
        v.sort();
        v
    }

    /// How many bin items link a composition.
    fn linked_items(&mut self) -> usize {
        let session = &self.app().session;
        session.project.items.keys().filter(|id| filmcraft_engine::craft_link_open::is_link_item(session, **id)).count()
    }

    /// Ticks the form's only composition (it starts ticked) and presses Import.
    fn import_from_form(&mut self) {
        self.wait_for("craftLinkImport.target.0");
        self.click("craftLinkImport.ok");
        self.frames(3);
        assert!(!self.has("craftLinkImport.ok"), "the form closed: {}", self.app().ui.status);
    }
}

/// Cmd+V in the Timeline with a `.craftlink` on the clipboard imports it and places it at the playhead.
#[test]
fn a_pasted_craft_link_file_is_placed_at_the_playhead_in_the_timeline() {
    if !helper_ready("paste timeline") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_, link) = project_and_link(dir.path());
    let mut d = Driver::new();
    d.ok("ui.set", json!({"focused": "Timeline"}));
    let at = d.app().session.playhead().0;
    d.copy_file(&link);
    d.paste();
    let status = d.app().ui.status.clone();
    assert_eq!(d.linked_starts(), vec![at], "one linked clip at the playhead: {status}");
    assert_eq!(d.linked_items(), 1, "imported once: {status}");
}

/// Cmd+V with ONLY files on the clipboard, as egui-winit sends it (an empty `Paste`, then the release), in the
/// Timeline with the playhead moved off zero: the `.craftlink` is placed once, at the playhead.
#[test]
fn cmd_v_with_only_files_on_the_clipboard_places_the_link_at_the_playhead() {
    if !helper_ready("paste empty event") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_, link) = project_and_link(dir.path());
    let mut d = Driver::new_with(crate::support::with_shots(builder()));
    d.exec("playhead.set", json!({"seconds": 1}));
    d.ok("ui.set", json!({"focused": "Timeline"}));
    let at = d.app().session.playhead().0;
    assert!(at > 0, "the playhead moved");
    d.copy_file(&link);
    d.paste_as_winit_sends_it();
    let status = d.app().ui.status.clone();
    assert_eq!(d.linked_starts(), vec![at], "one linked clip at the playhead, pasted once: {status}");
    assert_eq!(d.linked_items(), 1, "imported once: {status}");
    crate::support::save_settled_shot(&mut d, "F-paste-timeline.png");
}

/// Edit > Paste from the menu (on macOS the native menu's Cmd+V key equivalent comes this way) with only files on the
/// clipboard, in the Timeline: the `.craftlink` is placed at the playhead.
#[test]
fn edit_paste_from_the_menu_places_the_link_at_the_playhead() {
    if !helper_ready("paste menu") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_, link) = project_and_link(dir.path());
    let mut d = Driver::new();
    d.exec("playhead.set", json!({"seconds": 1}));
    d.ok("ui.set", json!({"focused": "Timeline"}));
    let at = d.app().session.playhead().0;
    d.copy_file(&link);
    d.ok("ui.menu.invoke", json!({"id": "edit.paste", "params": {}}));
    d.frames(3);
    let status = d.app().ui.status.clone();
    assert_eq!(d.linked_starts(), vec![at], "one linked clip at the playhead: {status}");
}

/// Cmd+V in the Project panel with a `.craftlink` on the clipboard imports it and leaves the Timeline alone.
#[test]
fn a_pasted_craft_link_file_only_imports_in_the_bin() {
    if !helper_ready("paste bin") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_, link) = project_and_link(dir.path());
    let mut d = Driver::new();
    d.ok("ui.set", json!({"focused": "Project"}));
    d.copy_file(&link);
    d.paste();
    let status = d.app().ui.status.clone();
    assert_eq!(d.linked_items(), 1, "imported: {status}");
    assert!(d.linked_starts().is_empty(), "nothing placed: {status}");
}

/// Cmd+V in the Timeline with an `.ecproj` on the clipboard opens Import EffectCraft Composition; Import places the
/// chosen composition at the playhead.
#[test]
fn a_pasted_effectcraft_project_opens_the_form_and_places_what_it_imports() {
    if !helper_ready("paste project") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (project, _) = project_and_link(dir.path());
    let mut d = Driver::new();
    d.ok("ui.set", json!({"focused": "Timeline"}));
    let at = d.app().session.playhead().0;
    d.copy_file(&project);
    d.paste();
    d.import_from_form();
    let status = d.app().ui.status.clone();
    assert_eq!(d.linked_starts(), vec![at], "the composition placed at the playhead: {status}");
}

/// An `.ecproj` dropped on a Timeline row opens the form; Import places the composition where it was dropped.
#[test]
fn an_effectcraft_project_dropped_on_the_timeline_places_at_the_drop_point() {
    if !helper_ready("drop project") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (project, _) = project_and_link(dir.path());
    let mut d = Driver::new();
    d.app().session.prefs.timeline.drop_import_to_timeline = true;
    let at = d.point_on_row("timeline.track.V1.target", 240.0);
    d.drop_file(at, &project);
    d.import_from_form();
    let status = d.app().ui.status.clone();
    let starts = d.linked_starts();
    assert_eq!(starts.len(), 1, "one linked clip: {status}");
    assert!(starts[0] > 0, "placed at the pointer, not at the start of the sequence: {status}");
}

/// Copy as Craft Link of a FilmCraft sequence leaves only its own `.craftlink` on the clipboard: Cmd+V in FilmCraft
/// leaves that link out (FilmCraft cannot link to itself) and pastes the clip copied before, with no error.
#[test]
fn a_pasted_link_to_a_filmcraft_sequence_falls_through_to_the_copied_clips() {
    let dir = tempfile::tempdir().unwrap();
    let still = dir.path().join("still.png");
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 140, 220, 255])).save(&still).unwrap();
    let project = dir.path().join("film.fcproj");
    let own = dir.path().join("Seq.craftlink");
    craft_link::linkfile::LinkFile::new_for(App::Filmcraft, &project, &own, "8", "Seq").write(&own).unwrap();

    let mut d = Driver::new();
    let item = d.exec("file.import", json!({"path": still.to_string_lossy()}))["items"][0]
        .as_u64()
        .or_else(|| d.app().session.project.items.keys().map(|i| i.0).max())
        .expect("the still");
    let clip = d.exec("timeline.place", json!({"item": item, "track": "V1"}))["clips"][0].as_u64().expect("a clip");
    d.ok("ui.set", json!({"focused": "Timeline"}));
    d.ok("engine.execute", json!({"command": "timeline.select", "params": {"clips": [clip]}}));
    d.ok("ui.menu.invoke", json!({"id": "edit.copy"}));
    d.exec("playhead.set", json!({"seconds": 10}));
    let items = d.app().session.project.items.len();
    let clips = |d: &mut Driver| d.app().session.active_sequence().map_or(0, |q| q.video_tracks.iter().map(|t| t.items.len()).sum::<usize>());
    let before = clips(&mut d);

    d.copy_file(&own);
    d.paste();
    let status = d.app().ui.status.clone();
    assert_eq!(clips(&mut d), before + 1, "the copied clip is pasted: {status}");
    assert_eq!(d.app().session.project.items.len(), items, "the own link is not imported: {status}");
    assert!(!status.to_lowercase().contains("craftlink") && !status.to_lowercase().contains("link"), "no error about the link: {status}");
}

/// An `.ecproj` dropped on the EMPTY Timeline (no sequence open) opens the form; Import makes a new sequence with the
/// composition's size and rate, holding the composition.
#[test]
fn an_effectcraft_project_dropped_on_the_empty_timeline_makes_a_sequence() {
    if !helper_ready("drop project empty") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (project, _) = project_and_link(dir.path());
    let mut d = Driver::on(Session::default(), builder());
    assert!(d.app().session.active_sequence().is_none(), "the premise: no sequence");
    let at = crate::support::egui_rect(d.expect_rect("panel.Timeline")).center();
    d.drop_file(at, &project);
    d.import_from_form();
    let status = d.app().ui.status.clone();
    let (width, height) = {
        let q = d.app().session.active_sequence().unwrap_or_else(|| panic!("a sequence was made: {status}"));
        (q.settings.width, q.settings.height)
    };
    assert_eq!((width, height), (64, 36), "the sequence takes the composition's size: {status}");
    assert_eq!(d.linked_starts(), vec![0], "the composition is in it: {status}");
}

/// Of several EffectCraft projects dropped on a row, on the empty Timeline or pasted, one opens the form and the status
/// line says how many were left out.
#[test]
fn further_effectcraft_projects_are_said_to_be_left_out() {
    if !helper_ready("several projects") {
        return;
    }
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let projects = [project_and_link(first.path()).0, project_and_link(second.path()).0];
    let projects = [projects[0].as_path(), projects[1].as_path()];
    for way in ["row", "empty", "paste"] {
        let mut d = if way == "empty" { Driver::on(Session::default(), builder()) } else { Driver::new() };
        match way {
            "row" => {
                d.app().session.prefs.timeline.drop_import_to_timeline = true;
                let at = d.point_on_row("timeline.track.V1.target", 240.0);
                d.drop_files(at, &projects);
            }
            "empty" => {
                let at = crate::support::egui_rect(d.expect_rect("panel.Timeline")).center();
                d.drop_files(at, &projects);
            }
            _ => {
                d.ok("ui.set", json!({"focused": "Timeline"}));
                d.copy_files(&projects);
                d.paste();
            }
        }
        let status = d.app().ui.status.clone();
        assert!(status.contains("1 more left out"), "{way}: {status}");
    }
}
