//! Craft Link ▸ Edit Original: open the project a linked clip comes from in the application that
//! made it (an EffectCraft composition placed in a FilmCraft timeline opens in EffectCraft).
//!
//! | Id | Menu |
//! |---|---|
//! | `link.editOriginal` | File ▸ Craft Link ▸ Edit Original; the clip and bin item context menus |
//!
//! A linked item is a media item whose file is a `.craftlink` (`craft_link::linkfile`). The command
//! reads that file, checks that the project it names is still there, finds the other application
//! (`craft_link::locate`) and starts it with the project. Nothing in the FilmCraft project changes:
//! a save in the other application shows here through the link itself.
//!
//! Unlike `edit.editOriginal` (which answers paths for the frontend to hand to the system's default
//! application), this command starts the application itself, so it also works from the command
//! line and the control channel. The system's default-application route cannot be used: on macOS
//! `open -a <App> <file>` does not reach these applications, `open -n -a <App> --args <file>` does.
//! No UI crate is involved; [`start`] is plain `std::process`. With `dryRun` the command only
//! answers what it would open, for a frontend that starts it itself ([`start`]) and for tests.

use std::path::{Path, PathBuf};

use ::craft_link::error::LinkError;
use ::craft_link::linkfile::{LinkFile, is_link_file};
use ::craft_link::proto::App;
use filmcraft_project::{ItemId, MediaRef};
use serde_json::{Value, json};

use crate::commands::{CommandSpec, bad, bool_p, clip_p, item_p};
use crate::{EngineError, Result, Session};

/// The command's id.
pub const ID: &str = "link.editOriginal";

/// The application this engine belongs to: the links it shows are the other application's.
const HERE: App = App::Filmcraft;

/// Why the command is greyed out when the selection holds no linked clip.
const NOT_A_LINK: &str = "select a Craft Link clip";

/// How the other application is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launcher {
    /// A macOS application bundle (`…/EffectCraft Patched.app`): `open -n -a <bundle> --args <project>`.
    Bundle(PathBuf),
    /// The application's own executable: `<program> <project>`.
    Program(PathBuf),
}

impl Launcher {
    /// The bundle or the executable.
    pub fn path(&self) -> &Path {
        match self {
            Self::Bundle(path) | Self::Program(path) => path,
        }
    }
}

/// What Edit Original opens for one linked item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Original {
    /// The media item the link file was imported as.
    pub item: ItemId,
    /// The `.craftlink` file, as media access resolves it.
    pub link_file: PathBuf,
    /// The application the project belongs to.
    pub app: App,
    /// The project file, absolute.
    pub project: PathBuf,
    /// The composition (or sequence) in that project, by id.
    pub target: String,
    /// Its name when the link was made.
    pub name: String,
}

/// Where an application is ([`launcher`], or a test's stand-in).
pub(crate) type Find<'a> = &'a dyn Fn(App) -> std::result::Result<Launcher, String>;
/// Starts an application with a project and the composition to show ([`start`], or a test's stand-in).
pub(crate) type Start<'a> = &'a dyn Fn(&Launcher, &Path, &str) -> std::result::Result<(), String>;

/// The link file `item` plays, as the project stores it: `None` for anything but a media item (or a
/// subclip of one) whose file is a `.craftlink`.
pub fn link_path(s: &Session, item: ItemId) -> Option<&str> {
    let (_, media, _) = s.project.resolve_media(item)?;
    match &media.media {
        MediaRef::File { path } if is_link_file(Path::new(path)) => Some(path.as_str()),
        _ => None,
    }
}

/// Whether `item` is a linked item (what the menus ask before offering Edit Original).
pub fn is_link_item(s: &Session, item: ItemId) -> bool {
    link_path(s, item).is_some()
}

/// The selection as project items: the Project panel's, then the items of the clips selected in the
/// active sequence, each once.
fn selected(s: &Session) -> Vec<ItemId> {
    let mut out = s.state.project_selection.clone();
    if let Some(q) = s.active_sequence() {
        for clip in &s.state.selection {
            if let Some((_, it)) = q.find_item(*clip)
                && !out.contains(&it.item)
            {
                out.push(it.item);
            }
        }
    }
    out
}

/// The items a call is about: the timeline clip it names (`clip`), else the project item (`item`),
/// else the selection. The flag says whether the caller named one.
fn targets(s: &Session, p: &Value) -> Result<(Vec<ItemId>, bool)> {
    if let Some(clip) = clip_p(p, "clip") {
        let found = s.active_sequence().and_then(|q| q.find_item(clip)).map(|(_, it)| it.item);
        let item = found.ok_or_else(|| bad(ID, format!("no clip {} in the active sequence", clip.0)))?;
        return Ok((vec![item], true));
    }
    if let Some(item) = item_p(p, "item") {
        if s.project.item(item).is_none() {
            return Err(bad(ID, format!("no item {} in the project", item.0)));
        }
        return Ok((vec![item], true));
    }
    Ok((selected(s), false))
}

/// Enabled only while the selection holds a linked item (and never on the web, which cannot start
/// another application).
fn enabled(s: &Session) -> std::result::Result<(), String> {
    if cfg!(target_arch = "wasm32") {
        return Err("Craft Link needs the desktop application".into());
    }
    if selected(s).iter().any(|item| is_link_item(s, *item)) { Ok(()) } else { Err(NOT_A_LINK.into()) }
}

/// A link error in words for the person reading it, without the crate's own prefix.
fn reason(e: &LinkError) -> String {
    match e {
        LinkError::Io(m) | LinkError::Protocol(m) | LinkError::Remote(m) | LinkError::NotFound(m) => m.clone(),
        LinkError::Timeout => "the other application did not answer in time".into(),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Whether `project` is named as a project file of `app` (`.ecproj`, EffectCraft's packaged
/// `.ecprojx`, `.fcproj`; any case).
fn is_project_of(app: App, project: &Path) -> bool {
    let extension = project.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    extension == app.project_extension() || (app == App::Effectcraft && extension == "ecprojx")
}

/// Read the link file of `item` and check that its project is there.
fn original(s: &Session, item: ItemId) -> Result<Original> {
    let stored = link_path(s, item).ok_or_else(|| EngineError::Other(NOT_A_LINK.into()))?;
    // the file as media access resolves it: a stored path it refuses is not read
    let followed = s.media.follow(stored).map_err(|why| bad(ID, format!("{stored} is not opened: {why}")))?;
    // A full path, so the project a relative link names is taken from the link file's own folder
    // and the path that is checked below is the path that is opened.
    let followed = PathBuf::from(followed);
    let link_file = std::path::absolute(&followed).unwrap_or(followed);
    let link = LinkFile::read(&link_file)
        .map_err(|e| EngineError::Other(format!("Edit Original can't read the link file “{}”: {}", file_name(&link_file), reason(&e))))?;
    // FilmCraft links the other application's compositions. A link file that names FilmCraft itself
    // is not one FilmCraft writes, and opening it would start a second FilmCraft, maybe on the
    // project that is open here.
    if link.app != HERE.other() {
        return Err(EngineError::Other(format!(
            "The link file “{file}” names a {app} {noun}. Edit Original opens {other} projects only.",
            file = file_name(&link_file),
            app = link.app.display_name(),
            noun = link.app.target_noun(),
            other = HERE.other().display_name(),
        )));
    }
    let project = link.project_path(&link_file);
    // Only a project of that application is handed to it: anything else a link file names (another
    // program, a script, any other file) is refused, whoever wrote the link file.
    if !is_project_of(link.app, &project) {
        return Err(EngineError::Other(format!(
            "The link file “{file}” names “{name}”, which is not a project of {app}.",
            file = file_name(&link_file),
            name = file_name(&project),
            app = link.app.display_name(),
        )));
    }
    if !project.is_file() {
        return Err(EngineError::Other(format!(
            "The {app} project “{name}” was not found at {path}. It was moved, renamed or deleted: put it back, or import the composition again.",
            app = link.app.display_name(),
            name = file_name(&project),
            path = project.display(),
        )));
    }
    Ok(Original { item, link_file, app: link.app, project, target: link.target, name: link.name })
}

/// The linked items of a call, one per project file (three clips of one project open it once).
fn originals(s: &Session, p: &Value) -> Result<Vec<Original>> {
    let (items, named) = targets(s, p)?;
    let links: Vec<ItemId> = items.into_iter().filter(|item| is_link_item(s, *item)).collect();
    if links.is_empty() {
        let why = if named { "that clip is not a Craft Link clip: Edit Original here opens linked compositions only" } else { NOT_A_LINK };
        return Err(EngineError::Other(why.into()));
    }
    let mut out: Vec<Original> = Vec::new();
    for item in links {
        let found = original(s, item)?;
        if !out.iter().any(|o| o.project == found.project) {
            out.push(found);
        }
    }
    Ok(out)
}

/// Where `app` is on this computer: its bundle on macOS, else its own executable (never the
/// command line tool, which has no window). The error is a sentence the user can act on.
pub fn launcher(app: App) -> std::result::Result<Launcher, String> {
    if let Some(bundle) = ::craft_link::locate::app_bundle(app) {
        return Ok(Launcher::Bundle(bundle));
    }
    let cli = format!("{}-cli", app.display_name().to_ascii_lowercase());
    let is_cli = |program: &Path| program.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().starts_with(&cli));
    let program = ::craft_link::locate::candidates(app).into_iter().map(|helper| helper.program).find(|program| !is_cli(program.as_path()));
    program.map(Launcher::Program).ok_or_else(|| {
        let name = app.display_name();
        format!(
            "{name} was not found on this computer. Install {name} Patched (on macOS in the Applications folder), or set {variable} to the path of its program.",
            variable = ::craft_link::locate::env_var(app),
        )
    })
}

/// Start the other application with `project`, never through a shell. On macOS with a bundle this is
/// `open -n -a <bundle> --args <project>` (a new instance: `--args` does not reach one that is
/// already running), waiting at most two seconds for the system to refuse; with an executable it
/// runs `<program> <project>` without waiting. The ended process is reaped on its own thread.
/// `target` (the link file's composition) goes in [`::craft_link::proto::OPEN_TARGET_ENV`], which the started
/// application inherits (`open` passes its environment on), so it shows that composition.
#[cfg(not(target_arch = "wasm32"))]
pub fn start(launcher: &Launcher, project: &Path, target: &str) -> std::result::Result<(), String> {
    use std::process::{Command, Stdio};
    // absolute: the other application has its own working folder, and a leading `-` must not read as an option
    let project = std::path::absolute(project).map_err(|e| e.to_string())?;
    // checked again here: the command checks it too, but a frontend may call this later, by itself
    if !project.is_file() {
        return Err(format!("{} is not there any more", project.display()));
    }
    match launcher {
        Launcher::Bundle(bundle) => {
            if !bundle.is_dir() {
                return Err(format!("{} is not an application", bundle.display()));
            }
            let mut command = Command::new("open");
            command.arg("-n").arg("-a").arg(bundle).arg("--args").arg(&project).env(::craft_link::proto::OPEN_TARGET_ENV, target);
            command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
            wait_for_refusal(command)
        }
        Launcher::Program(program) => {
            let mut command = Command::new(program);
            command.arg(&project).env(::craft_link::proto::OPEN_TARGET_ENV, target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            let child = command.spawn().map_err(|e| e.to_string())?;
            reap(child);
            Ok(())
        }
    }
}

/// The web build cannot start another application.
#[cfg(target_arch = "wasm32")]
pub fn start(_launcher: &Launcher, _project: &Path, _target: &str) -> std::result::Result<(), String> {
    Err("Craft Link needs the desktop application".into())
}

/// `open` returns once the system has the request, so a short wait reports an application it cannot
/// start. The wait is capped so a stalled `open` never holds the window: past it the launch is left
/// to run.
#[cfg(not(target_arch = "wasm32"))]
fn wait_for_refusal(mut command: std::process::Command) -> std::result::Result<(), String> {
    use std::time::Duration;
    use web_time::Instant;
    const WAIT: Duration = Duration::from_secs(2);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => {
                let mut why = String::new();
                if let Some(mut err) = child.stderr.take() {
                    // Best effort: without its message the exit status says why.
                    let _ = std::io::Read::read_to_string(&mut err, &mut why);
                }
                let why = why.trim();
                return Err(if why.is_empty() { status.to_string() } else { why.to_owned() });
            }
            None if started.elapsed() < WAIT => std::thread::sleep(Duration::from_millis(20)),
            None => {
                reap(child);
                return Ok(());
            }
        }
    }
}

/// Wait for the process on its own thread, so it does not stay a zombie until FilmCraft exits. When
/// the thread cannot start the child is dropped unwaited, which leaves it running.
#[cfg(not(target_arch = "wasm32"))]
fn reap(mut child: std::process::Child) {
    let spawned = std::thread::Builder::new().name("filmcraft-link-open".into()).spawn(move || {
        let _ = child.wait();
    });
    if let Err(e) = spawned {
        log::warn!("Craft Link: the started application is not waited for: {e}");
    }
}

/// The command with its two outside steps given by the caller: `find` says where an application
/// is, `start` starts it with a project. Every linked item is checked (link file, project file,
/// application) before anything starts; with `dry_run` nothing starts at all.
pub(crate) fn edit_original(s: &Session, p: &Value, dry_run: bool, find: Find<'_>, start: Start<'_>) -> Result<Value> {
    let originals = originals(s, p)?;
    let mut launches = Vec::new();
    for o in originals {
        let launcher = find(o.app).map_err(EngineError::Other)?;
        launches.push((o, launcher));
    }
    let mut opened = Vec::new();
    for (o, launcher) in &launches {
        if !dry_run {
            start(launcher, &o.project, &o.target).map_err(|why| EngineError::Other(format!("{} could not be started: {why}", o.app.display_name())))?;
        }
        opened.push(json!({
            "item": o.item.0,
            "linkFile": o.link_file.to_string_lossy(),
            "app": o.app,
            "appName": o.app.display_name(),
            "project": o.project.to_string_lossy(),
            "target": o.target,
            "name": o.name,
            "with": launcher.path().to_string_lossy(),
        }));
    }
    Ok(json!({"opened": opened, "launched": !dry_run}))
}

/// `link.editOriginal`. A test build of the engine never starts an application: it answers as a dry
/// run does.
fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let dry_run = cfg!(test) || bool_p(p, "dryRun") == Some(true);
    let answer = edit_original(s, p, dry_run, &launcher, &start)?;
    if !dry_run {
        for o in answer["opened"].as_array().into_iter().flatten() {
            let name = o["name"].as_str().unwrap_or_default();
            let app = o["appName"].as_str().unwrap_or_default();
            s.events.push(crate::Event::Toast { message: format!("Opening “{name}” in {app}…"), error: false });
        }
    }
    Ok(answer)
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: ID,
        label: "Edit Original",
        menu: &["File", "Craft Link"],
        shortcut: None,
        params: r#"{"item":id?,"clip":id?,"dryRun":bool?}  (the linked bin item or timeline clip, else the selection; starts the other application with the project the link names; with `dryRun` it starts nothing; answers {"opened":[{"item":id,"linkFile":str,"app":"effectcraft|filmcraft","appName":str,"project":str,"target":str,"name":str,"with":str}],"launched":bool})"#,
        enabled,
        run,
        journal: false,
        named: crate::commands::NamedKeys::NONE,
    }]
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    use ::craft_link::proto::App;
    use filmcraft_project::{ItemId, ItemKind, MediaRef};
    use serde_json::json;

    use super::{Launcher, edit_original, enabled};
    use crate::Session;

    /// The demo project plus one media item whose file is a link file in `dir`, pointing at
    /// `intro.ecproj` beside it (written only when `with_project`). Nothing is selected.
    fn linked(dir: &Path, with_project: bool) -> (Session, ItemId) {
        if with_project {
            std::fs::write(dir.join("intro.ecproj"), b"{}").unwrap();
        }
        let link = dir.join("intro - Intro.craftlink");
        std::fs::write(&link, r#"{"craftLink":1,"app":"effectcraft","project":"intro.ecproj","target":"12","name":"Intro"}"#).unwrap();
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let r = s.execute("file.newOfflineFile", json!({"name": "Intro", "seconds": 4.0})).unwrap();
        let id = ItemId(r["item"].as_u64().unwrap());
        let path = link.to_string_lossy().into_owned();
        s.edit("link", |pr, _| {
            if let Some(ItemKind::Media(m)) = pr.item_mut(id).map(|it| &mut it.kind) {
                m.media = MediaRef::File { path };
            }
            Ok(())
        })
        .unwrap();
        s.state.selection.clear();
        s.state.project_selection.clear();
        (s, id)
    }

    fn found(_: App) -> Result<Launcher, String> {
        Ok(Launcher::Bundle(PathBuf::from("/Applications/Somewhere.app")))
    }

    #[test]
    fn enabled_only_while_a_linked_item_is_selected() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, id) = linked(dir.path(), true);
        assert!(enabled(&s).is_err(), "nothing selected");
        let other = s.project.items.keys().copied().find(|i| *i != id && s.project.resolve_media(*i).is_some()).unwrap();
        s.state.project_selection = vec![other];
        assert!(enabled(&s).is_err(), "a clip that is not a link");
        s.state.project_selection = vec![id];
        assert!(enabled(&s).is_ok());
    }

    #[test]
    fn starts_the_application_with_the_project_the_link_names() {
        let dir = tempfile::tempdir().unwrap();
        let (mut s, id) = linked(dir.path(), true);
        let started: RefCell<Vec<(Launcher, PathBuf, String)>> = RefCell::new(Vec::new());
        let start = |l: &Launcher, p: &Path, t: &str| -> Result<(), String> {
            started.borrow_mut().push((l.clone(), p.to_path_buf(), t.to_string()));
            Ok(())
        };
        // by name
        let r = edit_original(&s, &json!({"item": id.0}), false, &found, &start).unwrap();
        assert_eq!(r["launched"], json!(true));
        assert_eq!(r["opened"][0]["app"], json!("effectcraft"));
        assert_eq!(r["opened"][0]["target"], json!("12"));
        // by selection: the same project again
        s.state.project_selection = vec![id];
        edit_original(&s, &json!({}), false, &found, &start).unwrap();
        let started = started.borrow();
        assert_eq!(started.len(), 2);
        for (launcher, project, target) in started.iter() {
            assert!(matches!(launcher, Launcher::Bundle(_)));
            assert_eq!(target, "12", "the started application is told which composition to show");
            assert!(project.is_file() && project.ends_with("intro.ecproj"), "{}", project.display());
        }
    }

    #[test]
    fn a_dry_run_starts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (s, id) = linked(dir.path(), true);
        let start = |_: &Launcher, _: &Path, _: &str| -> Result<(), String> { Err("started".into()) };
        let r = edit_original(&s, &json!({"item": id.0}), true, &found, &start).unwrap();
        assert_eq!(r["launched"], json!(false));
        assert_eq!(r["opened"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn a_missing_project_or_application_is_said_and_nothing_starts() {
        let start = |_: &Launcher, _: &Path, _: &str| -> Result<(), String> { Err("started".into()) };
        // the project file is gone
        let dir = tempfile::tempdir().unwrap();
        let (s, id) = linked(dir.path(), false);
        let e = edit_original(&s, &json!({"item": id.0}), false, &found, &start).unwrap_err().to_string();
        assert!(e.contains("intro.ecproj") && e.contains("not found"), "{e}");
        // the application is not installed
        let dir = tempfile::tempdir().unwrap();
        let (s, id) = linked(dir.path(), true);
        let missing = |app: App| -> Result<Launcher, String> { Err(format!("{} was not found on this computer", app.display_name())) };
        let e = edit_original(&s, &json!({"item": id.0}), false, &missing, &start).unwrap_err().to_string();
        assert!(e.contains("EffectCraft was not found"), "{e}");
        // the application refuses to start
        let e = edit_original(&s, &json!({"item": id.0}), false, &found, &start).unwrap_err().to_string();
        assert!(e.contains("could not be started"), "{e}");
    }

    #[test]
    fn a_link_that_names_anything_but_a_project_of_the_other_application_starts_nothing() {
        let start = |_: &Launcher, _: &Path, _: &str| -> Result<(), String> { Err("started".into()) };
        let dir = tempfile::tempdir().unwrap();
        let (s, id) = linked(dir.path(), true);
        let link = dir.path().join("intro - Intro.craftlink");
        // a file that is there, but is no project
        std::fs::write(dir.path().join("run.command"), b"#!/bin/sh\n").unwrap();
        std::fs::write(&link, r#"{"craftLink":1,"app":"effectcraft","project":"run.command","target":"12","name":"Intro"}"#).unwrap();
        let e = edit_original(&s, &json!({"item": id.0}), false, &found, &start).unwrap_err().to_string();
        assert!(e.contains("run.command") && !e.contains("started"), "{e}");
        // FilmCraft's own project: a second FilmCraft is never started from here
        std::fs::write(dir.path().join("cut.fcproj"), b"{}").unwrap();
        std::fs::write(&link, r#"{"craftLink":1,"app":"filmcraft","project":"cut.fcproj","target":"1","name":"Cut"}"#).unwrap();
        let e = edit_original(&s, &json!({"item": id.0}), false, &found, &start).unwrap_err().to_string();
        assert!(e.contains("FilmCraft") && !e.contains("started"), "{e}");
    }

    #[test]
    fn a_named_clip_that_is_not_a_link_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (s, id) = linked(dir.path(), true);
        let start = |_: &Launcher, _: &Path, _: &str| -> Result<(), String> { Err("started".into()) };
        let other = s.project.items.keys().copied().find(|i| *i != id && s.project.resolve_media(*i).is_some()).unwrap();
        let e = edit_original(&s, &json!({"item": other.0}), false, &found, &start).unwrap_err().to_string();
        assert!(e.contains("not a Craft Link clip"), "{e}");
        let clip = s.active_sequence().and_then(|q| q.video_tracks.first()?.items.first().map(|i| i.id)).unwrap();
        let e = edit_original(&s, &json!({"clip": clip.0}), false, &found, &start).unwrap_err().to_string();
        assert!(e.contains("not a Craft Link clip"), "{e}");
    }
}
