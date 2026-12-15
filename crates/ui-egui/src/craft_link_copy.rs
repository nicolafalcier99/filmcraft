//! Craft Link copy, the interface side: Edit ▸ Copy as Craft Link, and ⌘C in the Project panel (or a
//! bin panel) with sequences selected there, put the sequences on the system clipboard as `.craftlink`
//! FILES, the way Finder copies files. EffectCraft pastes them as linked footage (Finder can paste them
//! too). The files are written by the engine command `link.copySequence`; this file only hands them to
//! the clipboard, through the seam in [`crate::craft_link_clipboard`], so tests never touch the real one.
//!
//! What ⌘C did before stays: in a text field it copies text (taken before this route), in the Timeline,
//! Script and Effect Controls it copies what it copied, and in the bin with no sequence selected it is the
//! plain Copy. In the bin with sequences selected, the timeline clips that Copy took before are still put
//! on the internal clip clipboard; the system clipboard then holds the link files.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::FilmcraftApp;
use crate::craft_link_clipboard::FileClipboard;
use crate::dock::PanelKind;

/// The engine command that writes the link files.
pub const COPY: &str = filmcraft_engine::craft_link_copy::COPY;

/// Whether ⌘C (Edit ▸ Copy) now means Copy as Craft Link: the Project panel or a bin panel has the
/// keyboard and holds at least one selected sequence.
pub(crate) fn bin_copy_applies(app: &FilmcraftApp) -> bool {
    cfg!(not(target_arch = "wasm32"))
        && matches!(app.ui.focused, PanelKind::Project | PanelKind::Bin(_))
        && !filmcraft_engine::craft_link_copy::selected_sequences(&app.session).is_empty()
}

/// Write the link files of the sequences `params` names (the selected ones when it names none) and put
/// them on `clipboard`. The answer is the engine command's, with `clipboard: true`.
pub(crate) fn copy_to(app: &mut FilmcraftApp, params: Value, clipboard: &mut dyn FileClipboard) -> Result<Value, String> {
    let mut reply = app.session.execute(COPY, params).map_err(|e| e.to_string())?;
    let files: Vec<PathBuf> = reply["files"].as_array().map(|list| list.iter().filter_map(Value::as_str).map(PathBuf::from).collect()).unwrap_or_default();
    if files.is_empty() {
        return Err(tl!("No Craft Link file was written").into());
    }
    if let Err(e) = clipboard.put_files(&files) {
        return Err(tlf!("The Craft Link files were written but could not be put on the clipboard: {e}", e));
    }
    reply["clipboard"] = json!(true);
    let count = files.len();
    app.ui.status = if count == 1 { tl!("Copied 1 sequence as Craft Link").into() } else { tlf!("Copied {count} sequences as Craft Link", count) };
    Ok(reply)
}

/// The menu route: Edit ▸ Copy as Craft Link from a menu, a shortcut or `ui.menu.invoke`, and Edit ▸ Copy
/// (⌘C) in the bin with sequences selected. An `engine.execute` call is not taken: it runs the engine
/// command alone, which never touches the clipboard.
pub(crate) fn route(app: &mut FilmcraftApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if app.engine_call || !(id == COPY || id == "edit.copy") {
        return None;
    }
    // the host's hook (the desktop app's system clipboard), taken out while the copy borrows the app
    let mut hook = app.hooks.put_files_on_clipboard.take();
    let answer = route_with(app, id, params, &mut crate::craft_link_clipboard::HostFileClipboard(hook.as_deref_mut()));
    app.hooks.put_files_on_clipboard = hook;
    if let Some(Err(e)) = &answer {
        app.ui.status = e.clone();
    }
    answer
}

/// [`route`] with the clipboard given.
pub(crate) fn route_with(app: &mut FilmcraftApp, id: &str, params: &Value, clipboard: &mut dyn FileClipboard) -> Option<Result<Value, String>> {
    if app.engine_call {
        return None;
    }
    if id == COPY {
        return Some(copy_to(app, params.clone(), clipboard));
    }
    let plain = params.is_null() || params.as_object().is_some_and(|map| map.is_empty());
    if id != "edit.copy" || !plain || !bin_copy_applies(app) {
        return None;
    }
    let clips = app.session.is_enabled("edit.copy");
    match copy_to(app, json!({}), clipboard) {
        Ok(reply) => {
            // what ⌘C did here before: the selected timeline clips go on the internal clip clipboard too
            if clips && let Err(e) = app.session.execute("edit.copy", json!({})) {
                app.ui.status = e.to_string();
            }
            Some(Ok(reply))
        }
        // the plain Copy runs exactly as before (the clips, and their names on the system clipboard, so a later Paste
        // pastes them and nothing stale); the status line says why no link was copied
        Err(why) if clips => {
            app.ui.status = why;
            None
        }
        Err(why) => Some(Err(why)),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use filmcraft_engine::Session;
    use filmcraft_project::ItemId;

    use super::*;
    use crate::craft_link_clipboard::FakeFileClipboard;

    /// An app whose project holds one sequence, saved in `dir` when `save` is set; the Project panel
    /// has the keyboard and the sequence is selected there.
    fn app(dir: &Path, save: bool) -> (FilmcraftApp, ItemId) {
        let mut session = Session::default();
        let seq = ItemId(session.execute("file.newSequence", json!({"name": "Main Edit"})).unwrap()["sequence"].as_u64().unwrap());
        if save {
            session.execute("file.saveAs", json!({"path": dir.join("film.fcproj").to_string_lossy()})).unwrap();
        }
        let mut app = FilmcraftApp::new(session, &egui::Context::default());
        app.ui.focused = PanelKind::Project;
        app.session.state.project_selection = vec![seq];
        (app, seq)
    }

    #[test]
    fn copy_in_the_bin_puts_the_link_files_on_the_clipboard() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, seq) = app(dir.path(), true);
        assert!(bin_copy_applies(&app));
        let mut clipboard = FakeFileClipboard::default();
        let reply = route_with(&mut app, "edit.copy", &json!({}), &mut clipboard).expect("taken in the bin").unwrap();
        assert_eq!(clipboard.puts, 1);
        let [file]: [PathBuf; 1] = clipboard.held.clone().try_into().unwrap();
        assert!(file.is_file(), "{}", file.display());
        assert_eq!(craft_link::LinkFile::read(&file).unwrap().target, seq.0.to_string());
        assert_eq!(reply["clipboard"], json!(true));

        // the menu row does the same
        let mut again = FakeFileClipboard::default();
        route_with(&mut app, COPY, &json!({}), &mut again).expect("the menu row").unwrap();
        assert_eq!(again.held, clipboard.held, "the same sequence is the same file");
    }

    #[test]
    fn copy_elsewhere_or_from_an_agent_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = app(dir.path(), true);
        let mut clipboard = FakeFileClipboard::default();
        app.ui.focused = PanelKind::Timeline;
        assert!(route_with(&mut app, "edit.copy", &json!({}), &mut clipboard).is_none(), "⌘C in the Timeline copies clips as before");
        app.ui.focused = PanelKind::Project;
        app.engine_call = true;
        assert!(route_with(&mut app, COPY, &json!({}), &mut clipboard).is_none(), "engine.execute runs the engine command alone");
        app.engine_call = false;
        app.session.state.project_selection.clear();
        assert!(route_with(&mut app, "edit.copy", &json!({}), &mut clipboard).is_none(), "no sequence selected: the plain Copy");
        assert_eq!(clipboard.puts, 0);
    }

    #[test]
    fn an_unsaved_project_or_a_failing_clipboard_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = app(dir.path(), false);
        let mut clipboard = FakeFileClipboard::default();
        let e = route_with(&mut app, COPY, &json!({}), &mut clipboard).unwrap().unwrap_err();
        assert!(e.contains("Save the project first"), "{e}");
        assert_eq!(clipboard.puts, 0);

        let (mut app, _) = self::app(dir.path(), true);
        let mut broken = FakeFileClipboard { fail: Some("no pasteboard".into()), ..FakeFileClipboard::default() };
        let e = route_with(&mut app, COPY, &json!({}), &mut broken).unwrap().unwrap_err();
        assert!(e.contains("no pasteboard"), "{e}");
    }

    /// ⌘C in the bin of an unsaved project with timeline clips selected: the link copy cannot run, so the plain Copy
    /// runs exactly as before (the route steps aside) and nothing goes on the file clipboard.
    #[test]
    fn a_failed_link_copy_leaves_the_plain_copy_as_before() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, seq) = app(dir.path(), false);
        let black = app.session.execute("file.newBlackVideo", json!({})).unwrap();
        let item = black["item"].as_u64().or_else(|| app.session.project.items.keys().map(|i| i.0).max()).unwrap();
        let placed = app.session.execute("timeline.place", json!({"item": item, "track": "V1"})).unwrap();
        let clip = placed["clips"][0].as_u64().unwrap();
        app.session.execute("timeline.select", json!({"clips": [clip]})).unwrap();
        assert!(app.session.is_enabled("edit.copy"), "the premise: a clip to copy");
        app.ui.focused = PanelKind::Project;
        app.session.state.project_selection = vec![seq];
        assert!(bin_copy_applies(&app), "the premise: Cmd+C in the bin with the sequence selected");
        let mut clipboard = FakeFileClipboard::default();
        assert!(route_with(&mut app, "edit.copy", &json!({}), &mut clipboard).is_none(), "the plain Copy runs");
        assert_eq!(clipboard.puts, 0);
        assert!(app.ui.status.contains("Save the project first"), "the status says why: {}", app.ui.status);
    }
}
