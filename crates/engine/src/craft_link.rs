//! Craft Link, the engine side (File ▸ Craft Link): an EffectCraft composition as a bin item, with no
//! render in between (a dynamic link). The pictures come live from EffectCraft, run as a helper
//! process with no window (the `craft-link` crate); the bin item is a small `.craftlink` file that
//! names the project and the composition, imported like any media file.
//!
//! - `link.listTargets`: the compositions of an EffectCraft project.
//! - `link.importComposition`: one `.craftlink` file per chosen composition, written into the folder
//!   [`LINK_FOLDER`] beside the open project (beside the EffectCraft project while this one has no
//!   file yet), then imported into the bin as one undo step. A link file that is there already is
//!   used again when it names the same composition, and is never written over when it names another.
//!   A composition the project links already gets no second item.
//! - `link.refresh`: open every linked item again now, so its pictures, size and length are those of
//!   the EffectCraft project as it was last saved.
//! - `link.status`: whether EffectCraft was found, where, and which protocol and version it answers
//!   with; the sentence to show when it was not.
//!
//! The link files are written with `std::fs`, and the helper is a process: the web build has
//! neither, so there the commands that need them are disabled and say why.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::craft_link::{App, LinkError, LinkFile, Stamp, TargetInfo};
use filmcraft_project::{BinId, ItemId, MediaRef};
use serde_json::{Value, json};

use crate::commands::{CommandSpec, always, bad, bool_p, str_p};
use crate::media_pool::Identify;
use crate::{EngineError, Result, Session};

/// The application whose compositions FilmCraft links.
const APP: App = App::Effectcraft;

/// The folder link files are written into, beside the project file.
pub const LINK_FOLDER: &str = "Craft Link";

/// How many numbered names are tried for a link file whose name is taken by another link.
const MAX_NAMES: u32 = 999;

fn link_error(e: LinkError) -> EngineError {
    EngineError::Other(e.to_string())
}

/// Craft Link starts another application and writes files: the desktop app only.
fn available(_: &Session) -> std::result::Result<(), String> {
    if cfg!(target_arch = "wasm32") { Err("Craft Link needs the desktop app".into()) } else { Ok(()) }
}

fn has_link_items(s: &Session) -> std::result::Result<(), String> {
    available(s)?;
    let any = s.project.items.values().any(|it| it.as_media().is_some_and(|m| matches!(&m.media, MediaRef::File { path } if is_link_path(path))));
    if any { Ok(()) } else { Err("the project has no Craft Link items".into()) }
}

fn is_link_path(path: &str) -> bool {
    ::craft_link::linkfile::is_link_file(Path::new(path))
}

/// The name a Craft Link item shows in the bin and on its clips: the composition's name, as the
/// opened link reports it (`shown`, the source's name), not the `.craftlink` file's name, which
/// stays in the item's details. `None` for every other file, and when the link names nothing.
pub(crate) fn item_name(path: &str, shown: &str) -> Option<String> {
    let shown = shown.trim();
    (is_link_path(path) && !shown.is_empty()).then(|| shown.to_string())
}

/// A linked item's new name after its link was opened again: the composition's name now, when the
/// item still shows the name it had from the link before (`old`) or its file's name. A name the
/// user gave the item is kept.
pub(crate) fn renamed(item: &str, path: &str, old: &str, now: &str) -> Option<String> {
    let now = item_name(path, now)?;
    let file = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    (now != item && (item == old.trim() || item == file)).then_some(now)
}

/// The clips of `item` that still show its old name `was` take its new `name`, as a relink renames them: the bin item
/// and its clips keep showing the composition.
pub(crate) fn rename_clips(project: &mut filmcraft_project::Project, item: ItemId, was: &str, name: &str) {
    let named = |clip: &filmcraft_project::TrackItem| clip.item == item && clip.name == was;
    // only the sequences that show such a clip: taking a sequence to change it copies it for the undo step
    let shows = |q: &&filmcraft_project::ProjectItem| q.as_sequence().is_some_and(|sequence| sequence.all_tracks().flat_map(|track| &track.items).any(named));
    let sequences: Vec<ItemId> = project.sequences().filter(shows).map(|q| q.id).collect();
    for id in sequences {
        let Some(sequence) = project.sequence_mut(id) else { continue };
        for clip in sequence.all_tracks_mut().flat_map(|track| &mut track.items) {
            if named(clip) {
                clip.name = name.to_string();
            }
        }
    }
}

/// `project`: the full path of an EffectCraft project file.
fn project_p(p: &Value, cmd: &str) -> Result<PathBuf> {
    let text = str_p(p, "project").filter(|t| !t.is_empty()).ok_or_else(|| bad(cmd, "need `project`, the path of an EffectCraft project"))?;
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return Err(bad(cmd, format!("`project` must be a full path, got {text}")));
    }
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(APP.project_extension())) {
        return Err(bad(cmd, format!("{text} is not an EffectCraft project (.{})", APP.project_extension())));
    }
    Ok(path)
}

/// The optional `bin` the new items land in (the project's root when absent or null). A bin that
/// does not exist is an error, as for the `file.new…` commands.
fn bin_p(s: &Session, p: &Value, cmd: &str) -> Result<Option<BinId>> {
    let Some(v) = p.get("bin").filter(|v| !v.is_null()) else { return Ok(None) };
    let id = v.as_u64().map(BinId).ok_or_else(|| bad(cmd, "`bin` must be a bin id"))?;
    if s.project.root.find_bin(id).is_none() {
        return Err(bad(cmd, format!("no bin {}", id.0)));
    }
    Ok(Some(id))
}

/// Ask EffectCraft (the helper, started now if it is not running) to read `project` and list its
/// compositions. This waits for the answer.
fn open_project(project: &Path) -> Result<(Stamp, Vec<TargetInfo>)> {
    // a folder, a pipe or nothing at all named like a project is refused here: EffectCraft is not
    // started for it
    if !std::fs::metadata(project).is_ok_and(|m| m.is_file()) {
        return Err(EngineError::Other(format!("{}: there is no EffectCraft project file at this path", project.display())));
    }
    let client = ::craft_link::client::shared(APP).map_err(link_error)?;
    client.open(project).map_err(link_error)
}

/// The compositions `targets` names (ids as text or numbers; a name where no id matches, as the
/// helper itself accepts), in the order asked for and each once; `target` names a single one.
/// Without either, all of them.
fn chosen(p: &Value, cmd: &str, all: &[TargetInfo]) -> Result<Vec<TargetInfo>> {
    let one = p.get("target").filter(|v| !v.is_null()).map(std::slice::from_ref);
    let asked = match p.get("targets").filter(|v| !v.is_null()) {
        Some(v) => v.as_array().map(Vec::as_slice).ok_or_else(|| bad(cmd, "`targets` must be a list of composition ids"))?,
        None => match one {
            Some(one) => one,
            None => return Ok(all.to_vec()),
        },
    };
    let mut out: Vec<TargetInfo> = Vec::new();
    for a in asked {
        let want = match a {
            Value::String(text) => text.clone(),
            Value::Number(n) => n.to_string(),
            other => return Err(bad(cmd, format!("`targets` holds {other}, which is not a composition id"))),
        };
        let found = all
            .iter()
            .find(|t| t.id == want)
            .or_else(|| all.iter().find(|t| t.name == want))
            .ok_or_else(|| bad(cmd, format!("the project has no composition {want}")))?;
        if !out.iter().any(|t| t.id == found.id) {
            out.push(found.clone());
        }
    }
    Ok(out)
}

/// Where the link files of `project` go: [`LINK_FOLDER`] beside the open FilmCraft project, or
/// beside the EffectCraft project while this one has not been saved.
fn link_folder(document: Option<&str>, project: &Path) -> Result<PathBuf> {
    let beside = document.map(Path::new).filter(|d| d.is_absolute()).unwrap_or(project);
    let parent = beside
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| EngineError::Other(format!("{}: there is no folder beside it for the link files", beside.display())))?;
    Ok(parent.join(LINK_FOLDER))
}

/// Whether two paths name one file: the same text, or the same file once both are resolved.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether the link file `link`, read from `at`, is the link to `target` of `project`.
fn same_link(link: &LinkFile, at: &Path, project: &Path, target: &str) -> bool {
    link.app == APP && link.target == target && same_file(&link.project_path(at), project)
}

/// The path of the link file for `target` in `folder`, and the link to write there; no link when a
/// file with that name is there already and is this very link. A name taken by anything else (a
/// link to another composition, a file that is no link) is left alone and the next numbered name
/// is tried: "intro - Title.craftlink", "intro - Title 2.craftlink", …
fn place_for(folder: &Path, project: &Path, target: &TargetInfo) -> Result<(PathBuf, Option<LinkFile>)> {
    let first = ::craft_link::linkfile::file_name_for(project, &target.name);
    let stem = Path::new(&first).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| first.clone());
    for k in 1..=MAX_NAMES {
        let name = if k == 1 { first.clone() } else { format!("{stem} {k}.{}", ::craft_link::proto::LINK_EXTENSION) };
        let path = folder.join(name);
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let link = LinkFile::new_for(APP, project, &path, &target.id, &target.name);
                return Ok((path, Some(link)));
            }
            Err(e) => return Err(EngineError::Other(format!("{}: {e}", path.display()))),
            Ok(_) => {
                if LinkFile::read(&path).is_ok_and(|there| same_link(&there, &path, project, &target.id)) {
                    return Ok((path, None));
                }
            }
        }
    }
    Err(EngineError::Other(format!("{}: no free file name for the link to \"{}\"", folder.display(), target.name)))
}

/// The project's items that are link files and not made offline, with the path each names.
fn link_items(s: &Session) -> Vec<(ItemId, String)> {
    s.project
        .items
        .values()
        .filter_map(|it| {
            let m = it.as_media()?;
            let MediaRef::File { path } = &m.media else { return None };
            (!m.offline && is_link_path(path)).then(|| (it.id, path.clone()))
        })
        .collect()
}

/// The link each link item of the open project holds, wherever its link file is: (item, the file
/// read, the link in it). Each file is read once here, however many compositions are then chosen.
fn links_held(s: &Session) -> Vec<(ItemId, PathBuf, LinkFile)> {
    link_items(s)
        .into_iter()
        .filter_map(|(id, path)| {
            let at = PathBuf::from(s.media.follow(&path).ok()?);
            let link = LinkFile::read(&at).ok()?;
            Some((id, at, link))
        })
        .collect()
}

/// A link file ready to import.
struct Ready {
    name: String,
    path: PathBuf,
    /// Written by this run (not found on disk): removed again when its import fails.
    written: bool,
}

/// What [`write_links`] did for the chosen compositions.
struct Written {
    /// Link files to import, in the order chosen.
    ready: Vec<Ready>,
    /// Items of the project that link a chosen composition already.
    existing: Vec<u64>,
    errors: Vec<String>,
}

/// A link file in `folder` for each of `targets` that the project does not link yet. The folder is
/// made when the first link file is written into it, so an import that links nothing new leaves no
/// empty folder behind.
fn write_links(s: &Session, folder: &Path, project: &Path, targets: &[TargetInfo]) -> Written {
    let mut out = Written { ready: Vec::new(), existing: Vec::new(), errors: Vec::new() };
    let held = links_held(s);
    for t in targets {
        if let Some((id, ..)) = held.iter().find(|(_, at, link)| same_link(link, at, project, &t.id)) {
            out.existing.push(id.0);
            continue;
        }
        match place_for(folder, project, t) {
            Ok((path, None)) => out.ready.push(Ready { name: t.name.clone(), path, written: false }),
            Ok((path, Some(link))) => {
                let written = std::fs::create_dir_all(folder)
                    .map_err(|e| format!("{}: {e}", folder.display()))
                    .and_then(|()| link.write(&path).map_err(|e| e.to_string()));
                match written {
                    Ok(()) => out.ready.push(Ready { name: t.name.clone(), path, written: true }),
                    Err(e) => out.errors.push(e),
                }
            }
            Err(e) => out.errors.push(e.to_string()),
        }
    }
    out
}

/// `link.listTargets`: the compositions of an EffectCraft project.
fn list_targets(_: &mut Session, p: &Value) -> Result<Value> {
    let project = project_p(p, "link.listTargets")?;
    let (stamp, targets) = open_project(&project)?;
    Ok(json!({"app": APP, "project": project.to_string_lossy(), "stamp": stamp, "targets": targets}))
}

/// `link.importComposition`: write a link file for each chosen composition and import them.
fn import_composition(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "link.importComposition";
    let project = project_p(p, cmd)?;
    let bin = bin_p(s, p, cmd)?;
    let (stamp, all) = open_project(&project)?;
    if all.is_empty() {
        return Err(EngineError::Other(format!("{} has no compositions", project.display())));
    }
    let targets = chosen(p, cmd, &all)?;
    if targets.is_empty() {
        return Err(bad(cmd, "no composition chosen"));
    }
    let folder = link_folder(s.path.as_deref(), &project)?;

    // The link files first: nothing of the project changes until they are all on disk.
    let Written { ready, existing, mut errors } = write_links(s, &folder, &project, &targets);

    // Then the import, as File ▸ Import opens a file the host can read in place: through the pool,
    // by the file's path, so the item opens later exactly as it opened now.
    let label = match ready.as_slice() {
        [one] => format!("Import {}", one.name),
        _ => "Import EffectCraft Compositions".to_string(),
    };
    let (items, failed) = s.one_undo_step(&label, |s| {
        let (mut items, mut failed) = (Vec::new(), Vec::new());
        for (n, link) in ready.iter().enumerate() {
            let path = link.path.to_string_lossy().into_owned();
            match crate::commands::import_streamed(s, &path, bin) {
                Ok(id) => items.push((n, id.0)),
                Err(e) => failed.push((n, e.to_string())),
            }
        }
        (items, failed)
    });
    for (n, why) in failed {
        let Some(link) = ready.get(n) else { continue };
        if link.written {
            // a link file nothing uses: this run made it, so this run takes it away again
            let _ = std::fs::remove_file(&link.path);
        }
        errors.push(format!("{}: {why}", link.name));
    }
    if items.is_empty() && existing.is_empty() {
        return Err(EngineError::Other(if errors.is_empty() { "no composition was imported".to_string() } else { errors.join("; ") }));
    }
    crate::relink::refresh(s);
    let files: Vec<String> = items.iter().filter_map(|(n, _)| ready.get(*n)).map(|link| link.path.to_string_lossy().into_owned()).collect();
    let ids: Vec<u64> = items.iter().map(|(_, id)| *id).collect();
    Ok(json!({
        "items": ids,
        "existing": existing,
        "files": files,
        "folder": folder.to_string_lossy(),
        "project": project.to_string_lossy(),
        "stamp": stamp,
        "errors": errors,
    }))
}

/// `link.refresh`: open every linked item again now. Each one gets the source opened now in place
/// of the one the pool held (so no picture cached from the old one stands in for a new one), and
/// the size, rate and length EffectCraft answers with now. Like a look of the media watcher's, it
/// is what was read of a file, not an edit: no undo step.
fn refresh(s: &mut Session, _: &Value) -> Result<Value> {
    let links = link_items(s);
    let mut fresh = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for (id, path) in &links {
        let Some(it) = s.project.item(*id) else { continue };
        let Some(m) = it.as_media() else { continue };
        let opened = match s.media.follow(path) {
            Ok(file) => s
                .media
                .open_recorded(m, &file, &it.name, &*s.services, Identify::IfReadable)
                .map(|(src, mut record)| {
                    // recorded as the media watcher records a link file, with the project's stamp
                    // folded in, so its next look finds this read and does not open the link again
                    if let Some(seen) = crate::media_watch::stamp(&*s.services, &file) {
                        record.stamp = Some(seen);
                    }
                    (src, record)
                })
                .map_err(|e| e.to_string()),
            Err(why) => Err(format!("{path} is not opened: {why}")),
        };
        match opened {
            Ok((src, record)) => fresh.push((*id, path.clone(), src, record)),
            Err(e) => {
                // let go of the old source: the item shows what it is now (the slate) until it opens
                s.media.remove(*id);
                errors.push(format!("{}: {e}", it.name));
            }
        }
    }
    let mut refreshed: Vec<ItemId> = Vec::new();
    let mut renames: Vec<(ItemId, String, String)> = Vec::new();
    if !fresh.is_empty() {
        let project = Arc::make_mut(&mut s.project);
        for (id, path, src, record) in fresh {
            let Some(it) = project.item_mut(id) else { continue };
            // the composition renamed in EffectCraft: the item follows, unless the user named it
            let new_name = it.as_media().and_then(|m| renamed(&it.name, &path, &m.info.name, &src.info().name));
            let Some(m) = it.as_media_mut() else { continue };
            m.info = src.info().clone();
            m.last_read = Some(record);
            if let Some(name) = new_name {
                renames.push((id, std::mem::replace(&mut it.name, name.clone()), name));
            }
            s.media.insert_reopened_file(id, &path, src, None);
            refreshed.push(id);
        }
        for (id, was, name) in &renames {
            rename_clips(project, *id, was, name);
        }
        s.note_reads(&refreshed);
    }
    if !renames.is_empty() {
        // a name Nick sees and saves: the project changed
        s.bump();
    }
    s.bump_view();
    if refreshed.is_empty() && !errors.is_empty() {
        return Err(EngineError::Other(errors.join("; ")));
    }
    if !errors.is_empty() {
        s.toast(format!("{} linked item(s) could not be refreshed: {}", errors.len(), errors.join("; ")));
    }
    Ok(json!({"refreshed": refreshed.iter().map(|i| i.0).collect::<Vec<_>>(), "errors": errors}))
}

/// `link.status`: where EffectCraft is and what it answers. `found` says a binary was found;
/// `ready` that it answered `hello` with this protocol. With `hello: false` nothing is started.
fn status(_: &mut Session, p: &Value) -> Result<Value> {
    let mut out = json!({
        "app": APP,
        "name": APP.display_name(),
        "found": false,
        "ready": false,
        "expectedProtocol": ::craft_link::proto::PROTOCOL,
    });
    let helper = match ::craft_link::locate::find(APP) {
        Ok(helper) => helper,
        Err(e) => {
            out["error"] = json!(e.to_string());
            return Ok(out);
        }
    };
    out["found"] = json!(true);
    out["program"] = json!(helper.program.to_string_lossy());
    out["args"] = json!(helper.args);
    if bool_p(p, "hello") == Some(false) {
        return Ok(out);
    }
    match ::craft_link::client::shared(APP).and_then(|client| client.hello()) {
        Ok((protocol, version)) => {
            out["protocol"] = json!(protocol);
            out["version"] = json!(version);
            out["ready"] = json!(true);
        }
        Err(e) => out["error"] = json!(e.to_string()),
    }
    Ok(out)
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "link.importComposition",
            label: "Import EffectCraft Composition…",
            menu: &["File", "Craft Link"],
            shortcut: None,
            params: r#"{"project":str,"targets":[str]?,"target":str?,"bin":binId?}  (`project`: full path of an .ecproj; `targets`: composition ids from link.listTargets, or `target` for one, all of them when both are absent; answers {"items":[new item ids],"existing":[items that link a chosen composition already],"files":[str],"folder":str,"errors":[str]})"#,
            enabled: available,
            run: import_composition,
            journal: true,
            named: crate::commands::NamedKeys::NONE,
        },
        CommandSpec {
            id: "link.refresh",
            label: "Refresh Linked Compositions",
            menu: &["File", "Craft Link"],
            shortcut: None,
            params: "{}  (open every Craft Link item again now, as the EffectCraft project was last saved)",
            enabled: has_link_items,
            run: refresh,
            journal: true,
            named: crate::commands::NamedKeys::NONE,
        },
        CommandSpec {
            id: "link.listTargets",
            label: "List EffectCraft Compositions",
            menu: &[],
            shortcut: None,
            params: r#"{"project":str}  (answers {"targets":[{"id":str,"name":str,"width":int,"height":int,"frameRate":{"num":int,"den":int},"frames":int,"hasAlpha":bool,"audio":{"sampleRate":int,"channels":int}?}],"stamp":{"size":int,"mtimeNs":int}})"#,
            enabled: available,
            run: list_targets,
            journal: false,
            named: crate::commands::NamedKeys::NONE,
        },
        CommandSpec {
            id: "link.status",
            label: "Craft Link Status",
            menu: &[],
            shortcut: None,
            params: r#"{"hello":bool=true}  (answers {"found":bool,"ready":bool,"program":str?,"args":[str]?,"protocol":int?,"version":str?,"error":str?}; with `hello` false EffectCraft is only looked for, not started)"#,
            enabled: always,
            run: status,
            journal: false,
            named: crate::commands::NamedKeys::NONE,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str, name: &str) -> TargetInfo {
        TargetInfo {
            id: id.to_string(),
            name: name.to_string(),
            width: 1920,
            height: 1080,
            frame_rate: ::craft_link::Rate { num: 25, den: 1 },
            frames: 100,
            has_alpha: true,
            audio: None,
        }
    }

    /// The refusals that need no EffectCraft: they come before the helper is asked anything.
    #[test]
    fn a_project_that_is_no_full_ecproj_path_is_refused_before_the_helper_starts() {
        let mut s = Session::default();
        let dir = tempfile::tempdir().unwrap();
        let movie = dir.path().join("intro.mov").to_string_lossy().into_owned();
        for (params, word) in [
            (json!({}), "need `project`"),
            (json!({"project": ""}), "need `project`"),
            (json!({"project": "intro.ecproj"}), "full path"),
            (json!({"project": movie}), "not an EffectCraft project"),
        ] {
            for cmd in ["link.listTargets", "link.importComposition"] {
                let e = s.execute(cmd, params.clone()).unwrap_err();
                assert!(matches!(&e, EngineError::BadParams { msg, .. } if msg.contains(word)), "{cmd} {params}: {e}");
            }
        }
        // a project file that is not there (or is a folder) is refused without asking EffectCraft
        let folder = dir.path().join("folder.ecproj");
        std::fs::create_dir_all(&folder).unwrap();
        for missing in [dir.path().join("gone.ecproj"), folder] {
            let e = s.execute("link.importComposition", json!({"project": missing.to_string_lossy()})).unwrap_err();
            assert!(matches!(&e, EngineError::Other(msg) if msg.contains("no EffectCraft project file")), "{}: {e}", missing.display());
        }
        assert!(s.history.undo.is_empty(), "a refused import adds no undo step");
        assert!(!dir.path().join(LINK_FOLDER).exists(), "and writes nothing");
    }

    #[test]
    fn targets_are_chosen_by_id_then_by_name_each_once() {
        let all = [target("3", "Intro"), target("7", "Lower Third"), target("9", "3")];
        let ids = |p: Value| chosen(&p, "link.importComposition", &all).map(|v| v.into_iter().map(|t| t.id).collect::<Vec<_>>());
        assert_eq!(ids(json!({})).unwrap(), ["3", "7", "9"], "all of them without `targets`");
        assert_eq!(ids(json!({"targets": null})).unwrap(), ["3", "7", "9"]);
        assert_eq!(ids(json!({"targets": ["7", 3, "7"]})).unwrap(), ["7", "3"], "in the order asked, each once, a number as its text");
        assert_eq!(ids(json!({"targets": ["3"]})).unwrap(), ["3"], "an id wins over a composition named like it");
        assert_eq!(ids(json!({"targets": ["Lower Third"]})).unwrap(), ["7"], "a name where no id matches");
        assert_eq!(ids(json!({"target": "7"})).unwrap(), ["7"], "`target` names one");
        assert_eq!(ids(json!({"target": "7", "targets": ["9"]})).unwrap(), ["9"], "`targets` wins");
        assert!(ids(json!({"targets": []})).unwrap().is_empty());
        assert!(matches!(ids(json!({"targets": ["12"]})), Err(EngineError::BadParams { msg, .. }) if msg.contains("no composition 12")));
        assert!(matches!(ids(json!({"targets": "7"})), Err(EngineError::BadParams { msg, .. }) if msg.contains("must be a list")));
        assert!(matches!(ids(json!({"targets": [true]})), Err(EngineError::BadParams { .. })));
    }

    #[test]
    fn link_files_go_beside_the_saved_project_else_beside_the_effectcraft_project() {
        let dir = tempfile::tempdir().unwrap();
        let ecproj = dir.path().join("Graphics").join("intro.ecproj");
        let fcproj = dir.path().join("Edit").join("film.fcproj");
        let saved = fcproj.to_string_lossy().into_owned();
        assert_eq!(link_folder(Some(&saved), &ecproj).unwrap(), dir.path().join("Edit").join(LINK_FOLDER));
        assert_eq!(link_folder(None, &ecproj).unwrap(), dir.path().join("Graphics").join(LINK_FOLDER));
        assert_eq!(link_folder(Some("film.fcproj"), &ecproj).unwrap(), dir.path().join("Graphics").join(LINK_FOLDER), "a path with no folder is no place");
    }

    /// A link file is used again for the same composition, and another composition (or any other
    /// file) holding its name is never written over: the next numbered name is taken.
    #[test]
    fn a_link_file_is_reused_for_its_composition_and_never_written_over_for_another() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("intro.ecproj");
        std::fs::write(&project, b"not read here").unwrap();
        let folder = dir.path().join(LINK_FOLDER);
        std::fs::create_dir_all(&folder).unwrap();

        let (first, link) = place_for(&folder, &project, &target("3", "Title")).unwrap();
        assert_eq!(first, folder.join(::craft_link::linkfile::file_name_for(&project, "Title")));
        link.expect("a new link").write(&first).unwrap();

        let (again, link) = place_for(&folder, &project, &target("3", "Title")).unwrap();
        assert_eq!(again, first);
        assert!(link.is_none(), "the same link is not written twice");

        // another composition with the same name in the same project
        let (second, link) = place_for(&folder, &project, &target("8", "Title")).unwrap();
        assert_ne!(second, first);
        assert!(second.file_name().is_some_and(|n| n.to_string_lossy().ends_with(" 2.craftlink")), "{}", second.display());
        link.expect("a new link").write(&second).unwrap();
        assert_eq!(LinkFile::read(&first).unwrap().target, "3", "the first link is as it was");
        assert_eq!(LinkFile::read(&second).unwrap().target, "8");

        // a file that is no link holds the name
        let other = folder.join(::craft_link::linkfile::file_name_for(&project, "Logo"));
        std::fs::write(&other, b"something else").unwrap();
        let (third, link) = place_for(&folder, &project, &target("9", "Logo")).unwrap();
        assert_ne!(third, other);
        assert!(link.is_some());
        assert_eq!(std::fs::read(&other).unwrap(), b"something else");
    }

    /// A linked item shows its composition, and follows it when it is renamed in EffectCraft,
    /// unless the user named the item: ordinary media keeps its file's name.
    #[test]
    fn a_linked_item_is_named_after_its_composition_and_follows_a_rename() {
        let link = "/cut/Craft Link/intro - Title.craftlink";
        assert_eq!(item_name(link, "Title").as_deref(), Some("Title"));
        assert_eq!(item_name(link, "  "), None, "no name from the link: the file's name stays");
        assert_eq!(item_name("/cut/Title.mov", "Title"), None, "ordinary media is not renamed");

        assert_eq!(renamed("Title", link, "Title", "Main Title").as_deref(), Some("Main Title"), "renamed in EffectCraft");
        assert_eq!(renamed("intro - Title.craftlink", link, "Title", "Title").as_deref(), Some("Title"), "an item of an older import");
        assert_eq!(renamed("My Opener", link, "Title", "Main Title"), None, "a name the user gave is kept");
        assert_eq!(renamed("Title", link, "Title", "Title"), None, "nothing new");
    }
}
