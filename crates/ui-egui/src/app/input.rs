use craft::platform::open::{Intake, same_file};
use craft::ui::runtime::windows::{WindowAction, WindowHost};
use filmcraft_engine::project::{BinId, ItemId};

use super::{FilmcraftApp, json, panels, state::Mode};

impl FilmcraftApp {
    /// Act on what the OS asked of the app since the last pass: files to open (a Finder double-click, Open With, a drop
    /// on the Dock icon) and Quit (from the Dock, or logging out), which asks about unsaved changes as Cmd+Q does.
    pub(super) fn logic_os_requests(&mut self, ctx: &egui::Context) {
        // an open file dialog answers for the project it was opened over: what the OS asks waits for it
        if self.pending_pick() {
            return;
        }
        let Some(requests) = self.os_requests.as_ref().map(|intake| intake.take()) else { return };
        let windows = WindowHost::of(ctx);
        // A frame can run this more than once, and only the first run sees what came: the frame tells the others.
        let frame = ctx.cumulative_frame_nr();
        if ctx.input(|i| i.viewport().close_requested()) {
            self.quit_frame = self.quit_frame.max(Some(frame));
        }
        for request in requests {
            match request {
                // a window that takes control input only takes no files from outside either
                Intake::Open(_) if self.control_input_only => {}
                Intake::Open(paths) => {
                    // bring the window forward: another app asked
                    if ctx.input(|i| i.viewport().minimized) == Some(true) {
                        windows.act(egui::ViewportId::ROOT, WindowAction::Restore);
                    }
                    windows.act(egui::ViewportId::ROOT, WindowAction::Focus);
                    self.os_files.push_back(paths);
                }
                Intake::Quit => {
                    windows.act(egui::ViewportId::ROOT, WindowAction::Close);
                    self.quit_frame = Some(frame + 1); // the window's close request comes with the next frame
                }
                // nothing feeds these to the desktop app: its drops go to `handle_drops`
                Intake::Dropped { .. } | Intake::OpenFor { .. } | Intake::Bytes { .. } => {}
            }
        }
        // A new save prompt replaces the one that is open, and what that one was for: files wait for its answer, and
        // for the one Quit asks for. An app that is quitting opens none.
        let quitting = self.quit_confirmed || self.quit_frame.is_some_and(|last| frame <= last);
        if quitting && !self.os_files.is_empty() {
            ctx.request_repaint(); // they open once it's over, if the app stays
        }
        while !quitting
            && self.save_prompt.is_none()
            && let Some(paths) = self.os_files.pop_front()
        {
            self.open_from_os(ctx, &paths);
        }
    }

    /// Open the first project in `paths` as Home's Recent list does, and import the media beside it. A project that
    /// can't be opened leaves the open one as it was, with nothing imported.
    fn open_from_os(&mut self, ctx: &egui::Context, paths: &[std::path::PathBuf]) {
        let (projects, media): (Vec<String>, Vec<String>) =
            paths.iter().map(|path| path.to_string_lossy().into_owned()).partition(|path| is_project_file(path));
        // the project that is open shows as it stands, not as its file last saved it
        let other = projects.first().filter(|path| !self.is_open(path));
        if let Some(path) = other {
            if panels::save_prompts::ask_before_open(self, ctx, path, true, media.clone()).is_some() {
                return;
            }
            if let Err(e) = crate::menus::invoke(self, ctx, "file.open", json!({"path": path})) {
                self.status(e);
                return;
            }
        }
        let imported = !media.is_empty() && !self.import_paths(ctx, media).is_empty();
        if other.is_some() || self.ui.mode == Mode::Home && (!projects.is_empty() || imported) {
            self.ui.mode = Mode::Edit;
        }
    }

    /// Whether the project at `path` is the one open.
    fn is_open(&self, path: &str) -> bool {
        let path = std::path::Path::new(path);
        self.session.path.as_deref().is_some_and(|open| same_file(std::path::Path::new(open), path, std::fs::canonicalize(path).ok().as_deref()))
    }

    /// Import the files the window took: those the dock's windows and the window's drop veil
    /// reported last frame (`window_files`), which no panel's own target took. Files with a path
    /// import into the bin; a by-reference page drop (a handle, no path and no bytes) goes to the
    /// window intake as a dropped file, and the platform resolves the handle there.
    pub(super) fn handle_drops(&mut self, ctx: &egui::Context) {
        let (by_reference, with_path): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.window_files).into_iter().partition(|file| file.path.is_none() && file.bytes.is_none() && file.handle.is_some());
        let paths: Vec<String> = with_path.into_iter().filter_map(|file| file.path).map(|path| path.to_string_lossy().to_string()).collect();
        if !paths.is_empty() {
            self.import_paths(ctx, paths);
        }
        if let Some(intake) = &self.intake {
            intake.dropped(
                by_reference
                    .into_iter()
                    .map(|file| craft::platform::open::DroppedFile { path: None, name: file.name, bytes: None, handle: file.handle })
                    .collect(),
            );
        }
    }

    /// Import the files and folders at `paths` that exist (a folder as a bin of its media, each
    /// sub-folder a bin within it, as in Premiere) and return the items made. A project file
    /// opens instead, as File ▸ Open would (asking first about unsaved changes, #3843), and makes
    /// no items.
    pub(crate) fn import_paths(&mut self, ctx: &egui::Context, paths: Vec<String>) -> Vec<ItemId> {
        // a project opened since the last pass shows its top
        self.ui.project_panel.sync_project(&self.session.project_instance);
        let bin = self.import_bin();
        self.import_into(ctx, paths, bin)
    }

    /// [`Self::import_paths`] into `bin`: files dropped on a folder of the Project panel.
    pub(crate) fn import_into(&mut self, ctx: &egui::Context, paths: Vec<String>, bin: BinId) -> Vec<ItemId> {
        let paths: Vec<String> = paths.into_iter().filter(|p| std::path::Path::new(p).exists()).collect();
        if let Some(project) = paths.iter().find(|p| is_project_file(p)) {
            // one project is open at a time: the rest of the drop is not imported into either
            let _ = crate::menus::invoke(self, ctx, "file.open", json!({"path": project}));
            return Vec::new();
        }
        // an EffectCraft project among them goes to Craft Link; the media beside it imports as usual
        let paths = self.link_effectcraft_projects(ctx, paths, bin);
        if paths.is_empty() {
            return Vec::new();
        }
        // A dropped folder becomes a bin named after it, with its sub-folders as bins inside it
        // (Premiere's behaviour): `mediaBrowser.import` walks it with the Media Browser's depth and
        // folder budgets. Plain files import exactly as before: `imageSequence: false` keeps
        // `file.import`'s single-file behaviour.
        // a file the project holds already is not imported again: the Project panel shows where it is
        let imported = self.session.execute("mediaBrowser.import", json!({"paths": paths, "bin": bin.0, "imageSequence": false, "skipImported": true}));
        // Say why a drop did not fully import (a folder without media, an unsupported file), as the
        // Import dialog does.
        match imported {
            Ok(v) => {
                crate::panels::project::show_held(self, &v);
                if let Some(errs) = v["errors"].as_array().filter(|e| !e.is_empty()) {
                    self.ui.status = errs.iter().filter_map(|e| e.as_str()).collect::<Vec<_>>().join("; ");
                } else if let Some(presets) = v["presets"].as_array().filter(|p| !p.is_empty()) {
                    // dropped preset files land in the Presets bin: open it and say how many
                    if !self.ui.expanded_fx.iter().any(|k| k == "Presets") {
                        self.ui.expanded_fx.push("Presets".to_string());
                    }
                    self.ui.status = tlf!("Imported {n} preset(s)", n = presets.len());
                }
                v["items"].as_array().map(|a| a.iter().filter_map(|i| i.as_u64()).map(ItemId).collect()).unwrap_or_default()
            }
            Err(e) => {
                self.ui.status = e.to_string();
                Vec::new()
            }
        }
    }

    /// Takes the EffectCraft projects out of `paths` (dropped or picked files) and gives the first
    /// to Craft Link, which lists its compositions to link into `bin`, as File ▸ Craft Link ▸ Import
    /// EffectCraft Composition… does for a project it asks for. The other paths come back, to be
    /// imported as before. One list is open at a time: further projects are counted in the status
    /// line, and so is a Craft Link that can't take the project.
    pub(crate) fn link_effectcraft_projects(&mut self, ctx: &egui::Context, paths: Vec<String>, bin: BinId) -> Vec<String> {
        let (projects, rest): (Vec<String>, Vec<String>) = paths.into_iter().partition(|path| is_effectcraft_project(path));
        let Some(project) = projects.first() else { return rest };
        match crate::menus::invoke(self, ctx, CRAFT_LINK_IMPORT, json!({"project": project, "bin": bin.0})) {
            Ok(_) => self.say_projects_left_out(projects.len()),
            Err(e) => self.ui.status = e,
        }
        rest
    }

    /// Craft Link takes one EffectCraft project at a time: of `projects` dropped, picked or pasted together, the status
    /// line says how many were left out.
    pub(crate) fn say_projects_left_out(&mut self, projects: usize) {
        if projects > 1 {
            self.ui.status = tlf!("Craft Link takes one EffectCraft project at a time: {n} more left out", n = projects.saturating_sub(1));
        }
    }
}

/// The command a dropped or picked EffectCraft project is handed to, with `project` (its path) and
/// `bin`, and without `targets`: the Craft Link dialog lists the project's compositions.
const CRAFT_LINK_IMPORT: &str = "link.importComposition";

/// Whether a dropped file is a FilmCraft project (opened, not imported).
fn is_project_file(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("fcproj"))
}

/// Whether a dropped or picked file is an EffectCraft project (its compositions are linked, the
/// file itself is not imported).
fn is_effectcraft_project(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("ecproj"))
}
