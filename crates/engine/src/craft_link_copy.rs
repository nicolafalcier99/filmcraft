//! Craft Link, the sending side (Edit ▸ Copy as Craft Link): FilmCraft sequences handed to
//! EffectCraft as linked footage (a dynamic link the other way round).
//!
//! `link.copySequence` writes one `.craftlink` file per chosen sequence (app `filmcraft`, target =
//! the sequence's project item id, as `filmcraft-link-host` lists it) and answers their paths. The
//! interface puts those files on the system clipboard (⌘C in the Project panel, Edit ▸ Copy as Craft
//! Link) or in a drag out of the window; EffectCraft takes them as footage. This command never
//! touches the clipboard, so it can be run and tested anywhere.
//!
//! Where the files go: the folder [`LINK_FOLDER`](crate::craft_link::LINK_FOLDER) beside this
//! project's file. The project that will hold the link is not known yet when copying, so the files
//! go beside the linked project, which must be saved: EffectCraft opens the saved file, never this
//! session. The same sequence copied twice is the same file; a name taken by anything else (a link
//! to another sequence, a file that is no link) is left alone and the next numbered name is used.

use std::path::{Path, PathBuf};

use ::craft_link::{App, LinkFile};
use filmcraft_project::ItemId;
use serde_json::{Value, json};

use crate::commands::{CommandSpec, bad};
use crate::craft_link::LINK_FOLDER;
use crate::{EngineError, Result, Session};

/// The command's id.
pub const COPY: &str = "link.copySequence";

/// The application whose sequences these link files name: this one.
const APP: App = App::Filmcraft;

/// How many numbered names are tried for a link file whose name is taken by something else.
const MAX_NAMES: u32 = 999;

/// What a Copy as Craft Link of an unsaved project answers.
pub const SAVE_FIRST: &str = "Save the project first: EffectCraft opens the saved file";

/// Craft Link writes files and is read by another application: the desktop app only.
fn available() -> std::result::Result<(), String> {
    if cfg!(target_arch = "wasm32") { Err("Craft Link needs the desktop app".into()) } else { Ok(()) }
}

/// Whether project item `id` is a sequence EffectCraft can link. A merged clip is kept as a
/// sequence but the Project panel shows it as a clip, and the helper does not offer it.
fn is_linkable(s: &Session, id: ItemId) -> bool {
    s.project.sequence(id).is_some_and(|q| q.merged.is_none())
}

/// The sequences of the Project panel's selection that a Copy as Craft Link takes, in the order
/// selected. Other selected items (clips, bins) are not copied and do not stop the copy.
pub fn selected_sequences(s: &Session) -> Vec<ItemId> {
    s.state.project_selection.iter().copied().filter(|id| is_linkable(s, *id)).collect()
}

/// Enabled with at least one sequence selected in the Project panel (or named in `items`).
fn has_selected_sequences(s: &Session) -> std::result::Result<(), String> {
    available()?;
    if selected_sequences(s).is_empty() { Err("select a sequence in the Project panel".into()) } else { Ok(()) }
}

/// The sequences `items` names (each once, in the order given), else the selected ones.
fn chosen(s: &Session, p: &Value) -> Result<Vec<ItemId>> {
    let Some(list) = p.get("items").filter(|v| !v.is_null()) else { return Ok(selected_sequences(s)) };
    let list = list.as_array().ok_or_else(|| bad(COPY, "`items` must be a list of sequence ids"))?;
    let mut out: Vec<ItemId> = Vec::new();
    for v in list {
        let id = v.as_u64().map(ItemId).ok_or_else(|| bad(COPY, format!("`items` holds {v}, which is not an item id")))?;
        if !is_linkable(s, id) {
            return Err(bad(COPY, format!("item {} is not a sequence", id.0)));
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

/// The saved project file the links name, refused when there is none on disk.
fn saved_project(s: &Session) -> Result<PathBuf> {
    let path = s.path.as_deref().map(PathBuf::from).filter(|p| p.is_absolute()).ok_or_else(|| EngineError::Other(SAVE_FIRST.into()))?;
    if !std::fs::metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err(EngineError::Other(SAVE_FIRST.into()));
    }
    Ok(path)
}

/// The folder the link files of `project` go into.
fn link_folder(project: &Path) -> Result<PathBuf> {
    let parent = project
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| EngineError::Other(format!("{}: there is no folder beside it for the link files", project.display())))?;
    Ok(parent.join(LINK_FOLDER))
}

/// Whether two paths name one file: the same text, or the same file once both are resolved.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether the link `there`, read from `at`, says what `want` says: the same sequence of the same
/// project under the same name. Then the file is the copy asked for, and nothing is written.
fn same_link(there: &LinkFile, at: &Path, want: &LinkFile, project: &Path) -> bool {
    there.app == want.app && there.target == want.target && there.name == want.name && same_file(&there.project_path(at), project)
}

/// The link file for sequence `id` named `name`, in `folder`: its path, and whether this call wrote it
/// (false when the very same link was there already).
fn write_link(folder: &Path, project: &Path, id: ItemId, name: &str) -> std::result::Result<(PathBuf, bool), String> {
    let first = ::craft_link::linkfile::file_name_for(project, name);
    let stem = Path::new(&first).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| first.clone());
    let target = id.0.to_string();
    for k in 1..=MAX_NAMES {
        let file = if k == 1 { first.clone() } else { format!("{stem} {k}.{}", ::craft_link::proto::LINK_EXTENSION) };
        let path = folder.join(file);
        let want = LinkFile::new_for(APP, project, &path, &target, name);
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
                want.write(&path).map_err(|e| e.to_string())?;
                return Ok((path, true));
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
            Ok(_) => {
                if LinkFile::read(&path).is_ok_and(|there| same_link(&there, &path, &want, project)) {
                    return Ok((path, false));
                }
            }
        }
    }
    Err(format!("{}: no free file name for the link to \"{name}\"", folder.display()))
}

/// `link.copySequence`: a link file for each chosen sequence; answers their paths.
fn copy_sequence(s: &mut Session, p: &Value) -> Result<Value> {
    available().map_err(EngineError::Other)?;
    let sequences = chosen(s, p)?;
    if sequences.is_empty() {
        return Err(bad(COPY, "no sequence chosen: select one in the Project panel or name it in `items`"));
    }
    let project = saved_project(s)?;
    let folder = link_folder(&project)?;
    let mut files: Vec<String> = Vec::new();
    let mut copied: Vec<u64> = Vec::new();
    let mut written: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for id in &sequences {
        let name = s.project.item(*id).map(|it| it.name.clone()).unwrap_or_default();
        match write_link(&folder, &project, *id, &name) {
            Ok((path, new)) => {
                let text = path.to_string_lossy().into_owned();
                if new {
                    written.push(text.clone());
                }
                files.push(text);
                copied.push(id.0);
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    if files.is_empty() {
        return Err(EngineError::Other(errors.join("; ")));
    }
    // EffectCraft reads the file as last saved: changes since then do not reach it yet.
    let unsaved = s.is_dirty();
    if unsaved {
        s.toast("Craft Link: EffectCraft shows this project as last saved. Save to send your latest changes.");
    }
    Ok(json!({
        "files": files,
        "sequences": copied,
        "written": written,
        "folder": folder.to_string_lossy(),
        "project": project.to_string_lossy(),
        "unsaved": unsaved,
        "errors": errors,
    }))
}

/// Add the command to the registry, in the Edit menu right after Copy (at the end when there is no Copy).
pub(crate) fn register(v: &mut Vec<CommandSpec>) {
    let at = v.iter().position(|c| c.id == "edit.copy").map_or(v.len(), |i| i + 1);
    v.splice(at..at, commands());
}

fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: COPY,
        label: "Copy as Craft Link",
        menu: &["Edit"],
        shortcut: None,
        params: r#"{"items":[id]?}  (sequence item ids, the sequences selected in the Project panel when absent; writes one .craftlink file per sequence into the folder "Craft Link" beside the saved project and answers {"files":[str],"sequences":[id],"written":[str],"folder":str,"project":str,"unsaved":bool,"errors":[str]}; the system clipboard is not touched)"#,
        enabled: has_selected_sequences,
        run: copy_sequence,
        journal: false,
        named: crate::commands::NamedKeys::NONE,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session holding two sequences named alike and a bin, saved as `film.fcproj` in `dir`
    /// when `save` is set: (session, first sequence, second sequence, bin).
    fn session(dir: &Path, save: bool) -> (Session, ItemId, ItemId, ItemId) {
        let mut s = Session::default();
        let seq = |s: &mut Session| ItemId(s.execute("file.newSequence", json!({"name": "Main Edit"})).unwrap()["sequence"].as_u64().unwrap());
        let a = seq(&mut s);
        let b = seq(&mut s);
        let bin = ItemId(s.execute("file.newBin", json!({"name": "Stuff"})).unwrap()["bin"].as_u64().unwrap());
        if save {
            let path = dir.join("Edit").join("film.fcproj");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            s.execute("file.saveAs", json!({"path": path.to_string_lossy()})).unwrap();
        }
        (s, a, b, bin)
    }

    fn files(v: &Value) -> Vec<PathBuf> {
        v["files"].as_array().unwrap().iter().map(|f| PathBuf::from(f.as_str().unwrap())).collect()
    }

    #[test]
    fn an_unsaved_project_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, a, ..) = session(dir.path(), false);
        s.state.project_selection = vec![a];
        let e = s.execute(COPY, json!({})).unwrap_err();
        assert!(matches!(&e, EngineError::Other(msg) if msg == SAVE_FIRST), "{e}");
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none(), "nothing is written anywhere");
    }

    /// The link names this project's file and the sequence's item id, as the helper resolves it.
    #[test]
    fn a_selected_sequence_becomes_a_link_file_beside_the_saved_project() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, a, _, bin) = session(dir.path(), true);
        s.state.project_selection = vec![bin, a];
        assert!(s.is_enabled(COPY), "a selected sequence enables the copy, a selected bin beside it does not stop it");
        let v = s.execute(COPY, json!({})).unwrap();
        let [file]: [PathBuf; 1] = files(&v).try_into().unwrap();
        let project = dir.path().join("Edit").join("film.fcproj");
        assert_eq!(file.parent().unwrap(), dir.path().join("Edit").join(LINK_FOLDER));
        let link = LinkFile::read(&file).unwrap();
        assert_eq!(link.app, App::Filmcraft);
        assert_eq!(link.target, a.0.to_string());
        assert_eq!(link.name, "Main Edit");
        assert!(same_file(&link.project_path(&file), &project), "{}", link.project);
        assert!(!Path::new(&link.project).is_absolute(), "stored relative to the link's folder: {}", link.project);
        assert_eq!(v["sequences"], json!([a.0]));
        assert_eq!(v["unsaved"], json!(false));
    }

    /// Copied twice, one file; another sequence of the same name, and a file that is no link, are
    /// never written over.
    #[test]
    fn the_same_sequence_is_the_same_file_and_others_get_numbered_names() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, a, b, _) = session(dir.path(), true);
        let first = files(&s.execute(COPY, json!({"items": [a.0]})).unwrap());
        let again = s.execute(COPY, json!({"items": [a.0]})).unwrap();
        assert_eq!(files(&again), first);
        assert!(again["written"].as_array().unwrap().is_empty(), "the same link is not written twice");

        let other = files(&s.execute(COPY, json!({"items": [b.0]})).unwrap());
        assert_ne!(other, first, "two sequences named alike get two files");
        assert_eq!(LinkFile::read(&first[0]).unwrap().target, a.0.to_string(), "the first link is as it was");
        assert_eq!(LinkFile::read(&other[0]).unwrap().target, b.0.to_string());

        // a file that is no link holds the name of a renamed sequence's link
        s.execute("clip.rename", json!({"item": a.0, "name": "Cut"})).unwrap();
        let project = dir.path().join("Edit").join("film.fcproj");
        let taken = dir.path().join("Edit").join(LINK_FOLDER).join(::craft_link::linkfile::file_name_for(&project, "Cut"));
        std::fs::write(&taken, b"something else").unwrap();
        let renamed = files(&s.execute(COPY, json!({"items": [a.0]})).unwrap());
        assert_ne!(renamed[0], taken);
        assert_eq!(std::fs::read(&taken).unwrap(), b"something else");
    }

    #[test]
    fn only_sequences_are_copied() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, a, b, bin) = session(dir.path(), true);
        s.state.project_selection = vec![bin];
        assert!(!s.is_enabled(COPY), "a bin alone is nothing to copy");
        assert!(s.execute(COPY, json!({})).is_err());
        let e = s.execute(COPY, json!({"items": [a.0, bin.0]})).unwrap_err();
        assert!(matches!(&e, EngineError::BadParams { msg, .. } if msg.contains("not a sequence")), "{e}");
        // named sequences need no selection, and each is copied once
        s.state.project_selection.clear();
        let v = s.execute(COPY, json!({"items": [b.0, a.0, b.0]})).unwrap();
        assert_eq!(v["sequences"], json!([b.0, a.0]));
        assert_eq!(files(&v).len(), 2);
    }

    /// The copy names what EffectCraft will read: the saved file. Unsaved changes are said, not hidden.
    #[test]
    fn unsaved_changes_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, a, ..) = session(dir.path(), true);
        s.execute("clip.rename", json!({"item": a.0, "name": "Changed"})).unwrap();
        assert!(s.is_dirty(), "the premise: a change since the save");
        let v = s.execute(COPY, json!({"items": [a.0]})).unwrap();
        assert_eq!(v["unsaved"], json!(true));
    }
}
