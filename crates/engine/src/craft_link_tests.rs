//! Craft Link through the command interface (`link.*`, `crate::craft_link`): an EffectCraft
//! composition listed, imported as a `.craftlink` bin item beside the saved project, taken back by
//! undo, and read again by the media watch when its project file is saved.
//!
//! The other application is played by craft-link's fake helper (`crates/craft-link/examples/
//! fake_helper.rs`): every project it opens holds one target, id "1" named "Fake", 64x36 at 25/1,
//! 50 frames, stereo. Build it first: `cargo build -p craft-link --examples`. A test that needs it
//! says so on stderr and passes when it is not built.
//!
//! Each test runs its body in a process of its own (this test binary again, asked for that one
//! test), whose environment names the helper in `CRAFT_LINK_EFFECTCRAFT`. Which EffectCraft is
//! started is one answer for a whole process, and the setting is not safe to use here: every
//! session that starts auto-save applies its own (empty) setting over it
//! (`craft_link_settings::apply`), other tests of this binary do so on other threads, and with
//! no helper named the search goes on to the applications installed on the machine. A test must
//! never start those. The environment variable wins over the setting, and the child's is its own.

use std::path::{Path, PathBuf};

use craft_link::{App, LinkFile};
use filmcraft_project::{ItemId, MediaRef};
use filmcraft_testkit::with_deadline;
use filmcraft_time::FrameRate;
use serde_json::{Value, json};

use crate::Session;
use crate::media_test_util::tmp_dir;
use crate::transcript_cache_tests::{Counting, entries};

const FAKE_HELPER: &str = "fake_helper";

/// The environment variable that names EffectCraft's binary (`craft_link::locate`).
const HELPER_VARIABLE: &str = "CRAFT_LINK_EFFECTCRAFT";

/// Set in the process that runs a test's body.
const CHILD_VARIABLE: &str = "CRAFT_LINK_TEST_CHILD";

/// A test waits on other processes: one that never answers fails the test instead of holding the
/// build line. Far above what a run takes, so a slow machine fails nothing.
const DEADLINE_SECS: u64 = 300;

/// Ends the helper when a test's body is over.
struct EndHelper;

impl Drop for EndHelper {
    fn drop(&mut self) {
        craft_link::client::shutdown_all();
    }
}

/// What `CRAFT_LINK_EFFECTCRAFT` names in this process.
fn environment_helper() -> Option<PathBuf> {
    std::env::var_os(HELPER_VARIABLE).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Where a built fake helper is: the test's own profile first, in this workspace's target folder
/// (or `CARGO_TARGET_DIR`), then EffectCraft's, which builds the same source.
fn fake_helper_path() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("CRAFT_LINK_FAKE_HELPER").filter(|v| !v.is_empty()).map(PathBuf::from) {
        return named.is_file().then_some(named);
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut targets: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()) {
        targets.push(PathBuf::from(dir));
    }
    targets.push(manifest.join("../../target"));
    targets.push(manifest.join("../../../../../EffectCraft/link/src/target"));
    let profiles = if cfg!(debug_assertions) { ["debug", "release"] } else { ["release", "debug"] };
    let file = format!("{FAKE_HELPER}{}", std::env::consts::EXE_SUFFIX);
    for target in &targets {
        for profile in profiles {
            let p = target.join(profile).join("examples").join(file.as_str());
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Run the test `name` of this file again in a process of its own, with `helper` as EffectCraft,
/// and fail with what it printed when it failed there. `name` is the test function's own name.
fn run_in_child(name: &str, helper: &Path) {
    let exact = format!("craft_link_tests::{name}");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", exact.as_str(), "--nocapture"])
        .env(CHILD_VARIABLE, "1")
        .env(HELPER_VARIABLE, helper)
        .output()
        .unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{name} failed in its own process:\n{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"), "the process ran no test, is {exact} still its name?\n{stdout}\n{stderr}");
}

/// True in the process whose EffectCraft is the fake helper: the caller runs its body. False in
/// the process the test run started: the body ran in a child and passed, or the fake helper is
/// not built and the test is skipped with a note.
fn with_fake_helper(name: &str) -> bool {
    if std::env::var_os(CHILD_VARIABLE).is_some() {
        return true;
    }
    match fake_helper_path() {
        Some(helper) => run_in_child(name, &helper),
        None => eprintln!("craft link: {name} skipped: the fake helper is not built (cargo build -p craft-link --examples)"),
    }
    false
}

/// [`with_fake_helper`] with a program that is no helper as EffectCraft.
fn with_no_helper(name: &str) -> bool {
    if std::env::var_os(CHILD_VARIABLE).is_some() {
        return true;
    }
    match silent_program() {
        Some(program) => run_in_child(name, &program),
        None => eprintln!("craft link: {name} skipped: no program that ends at once on this system"),
    }
    false
}

/// [`with_fake_helper`] with a fake helper that dies when it is asked for a frame after `answered` of them and
/// never starts again: a script that passes the requests on until then.
#[cfg(unix)]
fn with_dying_helper(name: &str, answered: u32) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if std::env::var_os(CHILD_VARIABLE).is_some() {
        return true;
    }
    let Some(real) = fake_helper_path() else {
        eprintln!("craft link: {name} skipped: the fake helper is not built (cargo build -p craft-link --examples)");
        return false;
    };
    let dir = tmp_dir("link-dying-helper");
    let (script, dead) = (dir.join("dying_helper.sh"), dir.join("dead"));
    let _ = std::fs::remove_file(&dead);
    let text = format!(
        r#"#!/bin/sh
dead='{dead}'
[ -e "$dead" ] && exit 1
n=0
while IFS= read -r line; do
  case "$line" in
    *'"op":"frame"'*) n=$((n+1)); [ "$n" -gt {answered} ] && {{ : > "$dead"; exit 1; }} ;;
  esac
  printf '%s\n' "$line"
done | '{real}' "$@"
"#,
        dead = dead.display(),
        real = real.display(),
    );
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    run_in_child(name, &script);
    false
}

/// A program that exists and ends at once without a word: an application with no Craft Link.
fn silent_program() -> Option<PathBuf> {
    ["/usr/bin/false", "/bin/false"].into_iter().map(PathBuf::from).find(|p| p.is_file())
}

/// A saved FilmCraft project in a new folder, and an EffectCraft project file in a folder of its
/// own inside it (the fake helper serves a file that holds no specification as its target "Fake"):
/// (session, project folder, the `.ecproj`).
fn saved_session(name: &str) -> (Session, PathBuf, PathBuf) {
    let root = tmp_dir(name);
    let graphics = root.join("Graphics");
    std::fs::create_dir_all(&graphics).unwrap();
    let ecproj = graphics.join("fake.ecproj");
    std::fs::write(&ecproj, b"{\"fake\":1}").unwrap();
    let mut s = Session::default();
    s.execute("file.saveAs", json!({"path": root.join("p.fcproj").to_string_lossy()})).unwrap();
    (s, root, ecproj)
}

/// `link.importComposition` for target "1" of `ecproj`.
fn import(s: &mut Session, ecproj: &Path) -> crate::Result<Value> {
    s.execute("link.importComposition", json!({"project": ecproj.to_string_lossy(), "targets": ["1"]}))
}

/// Every link file in `dir` and the folders below it.
fn link_files_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if craft_link::linkfile::is_link_file(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn item_ids(s: &Session) -> Vec<ItemId> {
    s.project.items.keys().copied().collect()
}

/// Import target "1" of `ecproj`: the one item the command added.
fn import_fake(s: &mut Session, ecproj: &Path) -> ItemId {
    let before = item_ids(s);
    let r = import(s, ecproj).unwrap();
    let added: Vec<ItemId> = item_ids(s).into_iter().filter(|i| !before.contains(i)).collect();
    assert_eq!(added.len(), 1, "one composition, one item: {r}");
    added[0]
}

/// The first object anywhere in `v` that `is` accepts.
fn find_object<'a>(v: &'a Value, is: &dyn Fn(&serde_json::Map<String, Value>) -> bool) -> Option<&'a Value> {
    match v {
        Value::Object(m) if is(m) => Some(v),
        Value::Object(m) => m.values().find_map(|c| find_object(c, is)),
        Value::Array(a) => a.iter().find_map(|c| find_object(c, is)),
        _ => None,
    }
}

/// Whether any text anywhere in `v` holds `part`.
fn says(v: &Value, part: &str) -> bool {
    match v {
        Value::String(s) => s.contains(part),
        Value::Object(m) => m.values().any(|c| says(c, part)),
        Value::Array(a) => a.iter().any(|c| says(c, part)),
        _ => false,
    }
}

fn refresh(s: &mut Session) -> Value {
    s.execute("media.refreshChanged", json!({})).unwrap()
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[test]
fn the_compositions_of_a_project_are_listed() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("the_compositions_of_a_project_are_listed") {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-list");
        let before = s.project.clone();
        let r = s.execute("link.listTargets", json!({"project": ecproj.to_string_lossy()})).unwrap();
        let text = |m: &serde_json::Map<String, Value>, key: &str| m.get(key).and_then(Value::as_str).map(str::to_string);
        let is_fake = |m: &serde_json::Map<String, Value>| text(m, "id").as_deref() == Some("1") && text(m, "name").as_deref() == Some("Fake");
        let target = find_object(&r, &is_fake).unwrap_or_else(|| panic!("target 1 \"Fake\" is not in the answer: {r}"));
        assert_eq!(target["width"], 64, "{target}");
        assert_eq!(target["height"], 36, "{target}");
        assert_eq!(target["frames"], 50, "{target}");
        assert_eq!(target["frameRate"], json!({"num": 25, "den": 1}), "{target}");
        assert_eq!(target["audio"]["channels"], 2, "stereo: {target}");
        assert_eq!(*s.project, *before, "listing changes nothing");
        assert!(!s.is_dirty());
        assert!(link_files_under(&root).is_empty(), "and writes nothing");
    });
}

#[test]
fn an_imported_composition_is_a_link_file_beside_the_project_and_a_bin_item_and_undo_takes_it_back() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("an_imported_composition_is_a_link_file_beside_the_project_and_a_bin_item_and_undo_takes_it_back") {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-import");
        let undo = s.history.undo.len();
        let item = import_fake(&mut s, &ecproj);

        // The link file: beside the saved project (or in a folder beside it), not beside the
        // EffectCraft project.
        let files = link_files_under(&root);
        assert_eq!(files.len(), 1, "one link file for one composition: {files:?}");
        let folder = files[0].parent().unwrap();
        assert!(folder == root || folder.parent() == Some(root.as_path()), "beside the saved project: {}", files[0].display());
        assert!(folder != ecproj.parent().unwrap(), "not beside the EffectCraft project: {}", files[0].display());
        let link = LinkFile::read(&files[0]).unwrap();
        assert_eq!(link.craft_link, 1);
        assert_eq!(link.app, App::Effectcraft);
        assert_eq!(link.target, "1");
        assert_eq!(link.name, "Fake");
        assert!(same_file(&link.project_path(&files[0]), &ecproj), "the link names the EffectCraft project: {}", link.project);

        // The bin item: media on the link file, with the composition's size, rate, length and sound.
        let mut in_bins = Vec::new();
        s.project.root.all_items(&mut in_bins);
        assert!(in_bins.contains(&item), "the item is in the bin");
        let m = s.project.item(item).unwrap().as_media().expect("a linked composition is media").clone();
        let MediaRef::File { path } = &m.media else { panic!("the item is not on a file") };
        assert!(same_file(Path::new(path), &files[0]), "the item's file is the link file: {path}");
        let v = m.info.video.as_ref().expect("the composition has a picture");
        assert_eq!((v.width, v.height), (64, 36));
        assert_eq!(v.frame_rate, FrameRate::FPS_25);
        assert_eq!(m.info.duration, FrameRate::FPS_25.tick_of(50), "50 frames at 25 fps");
        assert_eq!(s.project.item(item).unwrap().duration(), FrameRate::FPS_25.tick_of(50));
        assert_eq!(m.info.audio_streams.first().map(|a| a.channels), Some(2), "stereo");
        assert!(!m.offline);

        // One undo step, and undo takes the item back.
        assert_eq!(s.history.undo.len(), undo + 1, "the import is one undo step");
        assert!(s.undo().is_some());
        assert!(s.project.item(item).is_none(), "undo removes the item");
        let mut in_bins = Vec::new();
        s.project.root.all_items(&mut in_bins);
        assert!(!in_bins.contains(&item));
        assert!(s.redo().is_some());
        assert!(s.project.item(item).is_some(), "redo brings it back");
    });
}

#[test]
fn status_reports_the_helper() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("status_reports_the_helper") {
            return;
        }
        let _end = EndHelper;
        let helper = environment_helper().expect("the child's environment names the helper");
        let mut s = Session::default();
        let r = s.execute("link.status", json!({})).unwrap();
        assert_eq!(r["found"].as_bool(), Some(true), "{r}");
        assert_eq!(r["ready"].as_bool(), Some(true), "the helper answered: {r}");
        assert!(says(&r, &helper.to_string_lossy()) || says(&r, FAKE_HELPER), "the answer names the helper {}: {r}", helper.display());
        assert!(!s.is_dirty(), "asking changes nothing");
    });
}

#[test]
fn importing_with_no_helper_says_why_and_changes_nothing() {
    with_deadline(DEADLINE_SECS, || {
        if !with_no_helper("importing_with_no_helper_says_why_and_changes_nothing") {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-no-helper");
        let before = s.project.clone();
        let (undo, revision) = (s.history.undo.len(), s.revision);
        let e = import(&mut s, &ecproj).unwrap_err().to_string();
        assert!(e.contains("EffectCraft"), "the sentence names the application to install: {e}");
        assert!(!e.contains("unknown command") && !e.contains("invalid parameters"), "it is the link that failed, not the call: {e}");
        assert_eq!(*s.project, *before, "the project is as it was");
        assert_eq!(s.history.undo.len(), undo, "no undo step");
        assert_eq!(s.revision, revision);
        assert!(!s.is_dirty());
        assert!(link_files_under(&root).is_empty(), "no link file is left behind");
        let status = s.execute("link.status", json!({})).unwrap();
        assert_eq!(status["ready"].as_bool(), Some(false), "and the status does not call it ready: {status}");
    });
}

/// An import is not a change on disk: the look that follows it must not read the link again (and
/// tell the user that a media item changed on disk in place of what was imported).
#[test]
fn the_first_look_after_an_import_finds_nothing_new() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("the_first_look_after_an_import_finds_nothing_new") {
            return;
        }
        let _end = EndHelper;
        let (mut s, _, ecproj) = saved_session("link-first-look");
        import_fake(&mut s, &ecproj);
        assert_eq!(refresh(&mut s), json!({"refreshed": []}), "nothing was saved since the import");
    });
}

#[test]
fn the_media_watch_reads_a_linked_item_again_when_its_project_is_saved() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("the_media_watch_reads_a_linked_item_again_when_its_project_is_saved") {
            return;
        }
        let _end = EndHelper;
        let (mut s, _, ecproj) = saved_session("link-watch");
        let item = import_fake(&mut s, &ecproj);
        assert!(crate::media_watch::has_media_files(&s.project), "a linked item is watched like a file");
        // A look finds nothing until the project is saved (the first one after an import too:
        // `the_first_look_after_an_import_finds_nothing_new`).
        refresh(&mut s);
        assert_eq!(refresh(&mut s), json!({"refreshed": []}), "nothing changed yet");
        let undo = s.history.undo.len();
        // EffectCraft saves: another size and a later time, so the stamp moves on any file system.
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&ecproj, b"{\"fake\":2,\"saved\":\"again\"}").unwrap();
        let r = refresh(&mut s);
        let refreshed: Vec<u64> = r["refreshed"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
        assert!(refreshed.contains(&item.0), "the linked item is read again: {r}");
        assert_eq!(s.history.undo.len(), undo, "the file changed, not the edit");
        let m = s.project.item(item).unwrap().as_media().unwrap().clone();
        assert_eq!(m.info.video.as_ref().map(|v| (v.width, v.height)), Some((64, 36)), "still the composition");
        assert_eq!(m.info.duration, FrameRate::FPS_25.tick_of(50));
        assert_eq!(refresh(&mut s), json!({"refreshed": []}), "acted on once");
    });
}

/// A new sequence with the linked item of `ecproj` placed at its start: (item, the clips placed).
fn placed_fake(s: &mut Session, ecproj: &Path) -> (ItemId, Vec<filmcraft_project::ClipId>) {
    let item = import_fake(s, ecproj);
    s.execute("file.newSequence", json!({"name": "Cut"})).unwrap();
    let r = s.execute("timeline.place", json!({"item": item.0, "time": 0})).unwrap();
    let clips: Vec<filmcraft_project::ClipId> = r["clips"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(filmcraft_project::ClipId).collect();
    assert!(!clips.is_empty(), "the linked item is placed: {r}");
    (item, clips)
}

/// Like a dynamic link anywhere: the bin item and its clips carry the composition's name; the
/// `.craftlink` file is only the item's file, in its details.
#[test]
fn a_linked_item_and_its_clips_are_named_after_the_composition() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("a_linked_item_and_its_clips_are_named_after_the_composition") {
            return;
        }
        let _end = EndHelper;
        let (mut s, _, ecproj) = saved_session("link-names");
        let (item, clips) = placed_fake(&mut s, &ecproj);
        let it = s.project.item(item).unwrap();
        assert_eq!(it.name, "Fake", "the bin item shows the composition");
        let MediaRef::File { path } = &it.as_media().unwrap().media else { panic!("the item is not on a file") };
        assert!(craft_link::linkfile::is_link_file(Path::new(path)), "its file is still the link file: {path}");
        let seq = s.active_sequence().unwrap();
        let all = seq.video_tracks.iter().chain(seq.audio_tracks.iter()).flat_map(|t| t.items.iter());
        let names: Vec<&str> = all.filter(|c| clips.contains(&c.id)).map(|c| c.name.as_str()).collect();
        assert!(!names.is_empty(), "the clips are on the tracks");
        assert!(names.iter().all(|n| *n == it.name && !n.contains(".craftlink")), "every clip shows the composition: {names:?}");
    });
}

/// A clip that IS a linked composition is changed with Edit Original: the replace row is grey for
/// it, and the command, asked anyway, refuses with that sentence before anything is written.
#[test]
fn a_linked_clip_is_not_replaced_with_a_new_composition() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("a_linked_clip_is_not_replaced_with_a_new_composition") {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-no-replace");
        let (_, clips) = placed_fake(&mut s, &ecproj);
        s.execute("timeline.select", json!({"clips": clips.iter().map(|c| c.0).collect::<Vec<_>>()})).unwrap();
        assert!(!s.state.selection.is_empty(), "the linked clip is selected");
        let id = crate::craft_link_replace::COMMAND;
        assert!(!s.is_enabled(id), "the replace row is disabled on a linked composition");
        let links_before = link_files_under(&root);
        let (undo, before) = (s.history.undo.len(), s.project.clone());
        let e = s.execute(id, json!({})).unwrap_err().to_string();
        assert!(e.contains("linked composition already") && e.contains("Edit Original"), "a plain sentence: {e}");
        assert_eq!(*s.project, *before, "nothing changed");
        assert_eq!(s.history.undo.len(), undo);
        assert_eq!(link_files_under(&root), links_before, "no file written");
    });
}

/// A composition renamed in EffectCraft and saved: the media watch's look (what the window does when it comes back to
/// the front) renames the bin item and its clips that still show the old name, and the project counts as changed.
#[test]
fn a_composition_renamed_in_effectcraft_renames_its_item_and_clips() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("a_composition_renamed_in_effectcraft_renames_its_item_and_clips") {
            return;
        }
        let _end = EndHelper;
        let (mut s, _, ecproj) = saved_session("link-rename");
        let (item, clips) = placed_fake(&mut s, &ecproj);
        s.execute("file.save", json!({})).unwrap();
        refresh(&mut s);
        assert!(!s.is_dirty(), "the premise: saved");
        let mark = s.undo_mark();
        s.execute("markers.add", json!({"time": 0})).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let spec = craft_link::CreateSpec {
            name: "Main Title".into(),
            width: 64,
            height: 36,
            frame_rate: craft_link::Rate { num: 25, den: 1 },
            frames: 50,
            layers: Vec::new(),
        };
        std::fs::write(&ecproj, serde_json::to_vec(&spec).unwrap()).unwrap();
        let r = refresh(&mut s);
        assert!(r["refreshed"].as_array().is_some_and(|a| a.contains(&json!(item.0))), "read again: {r}");
        let follows = |s: &Session| {
            assert_eq!(s.project.item(item).unwrap().name, "Main Title", "the bin item follows the composition");
            let seq = s.active_sequence().unwrap();
            let names: Vec<&str> = seq.all_tracks().flat_map(|t| t.items.iter()).filter(|c| clips.contains(&c.id)).map(|c| c.name.as_str()).collect();
            assert!(!names.is_empty() && names.iter().all(|n| *n == "Main Title"), "the clips follow: {names:?}");
            assert!(s.is_dirty(), "the new names are a change to save");
        };
        follows(&s);
        assert_eq!(s.revert_to(mark), 1);
        follows(&s);
    });
}

/// The renderer draws nothing for a frame it can't read: an export must not report a file with the
/// linked composition missing as made.
#[cfg(unix)]
#[test]
fn an_export_fails_when_the_helper_of_a_linked_composition_dies_on_the_way() {
    with_deadline(DEADLINE_SECS, || {
        if !with_dying_helper("an_export_fails_when_the_helper_of_a_linked_composition_dies_on_the_way", 3) {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-export-dies");
        placed_fake(&mut s, &ecproj);
        let out = root.join("out.mp4");
        let params = json!({"path": out.to_string_lossy(), "format": "h264", "range": "custom", "startSeconds": 0, "endSeconds": 1, "wait": true});
        let e = s.execute("file.exportMedia", params).unwrap_err().to_string();
        assert!(e.contains("linked composition Fake"), "the item and the reason: {e}");
        let job = s.jobs.last().unwrap();
        assert!(!job.progress.cancel.load(std::sync::atomic::Ordering::Relaxed), "it failed, nobody cancelled it: {e}");
    });
}

/// The same for a single exported frame: no picture with the composition missing is written.
#[cfg(unix)]
#[test]
fn an_exported_frame_is_not_written_when_the_helper_of_a_linked_composition_dies() {
    with_deadline(DEADLINE_SECS, || {
        if !with_dying_helper("an_exported_frame_is_not_written_when_the_helper_of_a_linked_composition_dies", 0) {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-frame-dies");
        placed_fake(&mut s, &ecproj);
        let out = root.join("frame.png");
        let e = s.execute("file.exportFrame", json!({"path": out.to_string_lossy()})).unwrap_err().to_string();
        assert!(e.contains("linked composition Fake"), "the item and the reason: {e}");
        assert!(!out.exists(), "nothing written");
    });
}

/// The same for a render preview: the segment stays unrendered.
#[cfg(unix)]
#[test]
fn a_preview_is_not_kept_when_the_helper_of_a_linked_composition_dies() {
    with_deadline(DEADLINE_SECS, || {
        if !with_dying_helper("a_preview_is_not_kept_when_the_helper_of_a_linked_composition_dies", 0) {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-preview-dies");
        placed_fake(&mut s, &ecproj);
        let dir = root.join("previews");
        s.previews.set_dir(Some(dir.clone()));
        s.execute("sequence.renderInToOut", json!({"wait": true})).unwrap();
        let job = s.jobs.last().unwrap().to_json();
        assert!(job["result"]["error"].as_str().is_some_and(|e| e.contains("linked composition Fake")), "{job}");
        assert!(!s.jobs.last().unwrap().progress.cancel.load(std::sync::atomic::Ordering::Relaxed), "{job}");
        assert_eq!(s.previews.count(), 0);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "no part file");
    });
}

/// The same for the video mixdown of an AAF export.
#[cfg(unix)]
#[test]
fn an_aaf_mixdown_fails_when_the_helper_of_a_linked_composition_dies() {
    with_deadline(DEADLINE_SECS, || {
        if !with_dying_helper("an_aaf_mixdown_fails_when_the_helper_of_a_linked_composition_dies", 0) {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-mixdown-dies");
        placed_fake(&mut s, &ecproj);
        let out = root.join("mix.aaf");
        let e = s.execute("file.exportAaf", json!({"path": out.to_string_lossy(), "mixdownVideo": true, "audio": "linked"})).unwrap_err().to_string();
        assert!(e.contains("linked composition Fake"), "{e}");
        assert!(!out.exists());
        assert!(!root.join("mix Media").join("mix Video Mixdown.mov").exists());
    });
}

/// The same for a proxy.
#[cfg(unix)]
#[test]
fn a_proxy_is_not_made_when_the_helper_of_a_linked_composition_dies() {
    with_deadline(DEADLINE_SECS, || {
        if !with_dying_helper("a_proxy_is_not_made_when_the_helper_of_a_linked_composition_dies", 0) {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-proxy-dies");
        let item = import_fake(&mut s, &ecproj);
        let dest = root.join("proxies");
        s.execute("media.createProxies", json!({"items": [item.0], "destination": dest.to_string_lossy(), "wait": true})).unwrap();
        let job = s.jobs.last().unwrap().to_json();
        assert!(job["result"]["error"].as_str().is_some_and(|e| e.contains("linked composition Fake")), "{job}");
        assert!(!s.jobs.last().unwrap().progress.cancel.load(std::sync::atomic::Ordering::Relaxed), "{job}");
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0, "no movie left");
    });
}

/// The helper may be busy for a long while: the look's worker opens the changed link, and the
/// interface's thread only takes what it opened.
#[test]
fn a_look_on_a_worker_thread_opens_a_changed_link_there() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("a_look_on_a_worker_thread_opens_a_changed_link_there") {
            return;
        }
        let _end = EndHelper;
        let (mut s, _, ecproj) = saved_session("link-worker-open");
        let item = import_fake(&mut s, &ecproj);
        refresh(&mut s);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let spec = craft_link::CreateSpec {
            name: "Main Title".into(),
            width: 64,
            height: 36,
            frame_rate: craft_link::Rate { num: 25, den: 1 },
            frames: 50,
            layers: Vec::new(),
        };
        std::fs::write(&ecproj, serde_json::to_vec(&spec).unwrap()).unwrap();
        s.start_link_scan();
        let slot = s.media_scan.clone().expect("a look began");
        while slot.lock().unwrap().is_none() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // an open made from here on would find no project
        std::fs::remove_file(&ecproj).unwrap();
        s.poll_media_scan().expect("the look is over").unwrap();
        assert_eq!(s.project.item(item).unwrap().name, "Main Title", "what the worker opened");
    });
}

#[test]
fn refreshing_a_linked_composition_keeps_a_start_set_by_hand() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("refreshing_a_linked_composition_keeps_a_start_set_by_hand") {
            return;
        }
        let _end = EndHelper;
        let (mut s, _, ecproj) = saved_session("link-timecode");
        let item = import_fake(&mut s, &ecproj);
        let start = |s: &Session| s.project.item(item).unwrap().as_media().unwrap().info.start_timecode;
        let own = start(&s);
        s.execute("clip.modifyTimecode", json!({"item": item.0, "timecode": "00:00:10:00"})).unwrap();
        let by_hand = start(&s);
        assert_ne!(by_hand, own, "premise");
        let revision = s.media_revisions.get(&item).copied().unwrap_or(0);
        s.execute("link.refresh", json!({})).unwrap();
        assert_eq!(start(&s), by_hand);
        assert!(s.media_revisions.get(&item).copied().unwrap_or(0) > revision, "a transcription under way is told");
        s.execute("clip.modifyTimecode", json!({"item": item.0, "reset": true})).unwrap();
        assert_eq!(start(&s), own, "Reset gives the composition's own");
    });
}

/// The link file stays as it is when the composition is saved, so nothing kept on disk by the
/// file could be told from what it was before the save.
#[test]
fn a_linked_composition_has_no_waveform_or_transcript_on_disk() {
    with_deadline(DEADLINE_SECS, || {
        if !with_fake_helper("a_linked_composition_has_no_waveform_or_transcript_on_disk") {
            return;
        }
        let _end = EndHelper;
        let (mut s, root, ecproj) = saved_session("link-no-disk-cache");
        let cache = root.join("cache");
        s.execute("prefs.set", json!({"key": "mediaCache.location", "value": cache.to_string_lossy()})).unwrap();
        let item = import_fake(&mut s, &ecproj);
        let source = s.media.source_for(&s.project, item, &*s.services).unwrap();
        assert!(s.media_cache_dir().is_some(), "premise: there is a cache");
        assert_eq!(s.peak_request(item, 0, &source), None);
        let heard = std::sync::Arc::new(Counting { id: "whisper-base".into(), runs: Default::default() });
        s.transcriber = Some(heard.clone());
        s.execute("transcript.generate", json!({"items": [item.0]})).unwrap();
        assert_eq!(heard.runs.load(std::sync::atomic::Ordering::SeqCst), 1, "premise: it was transcribed");
        assert_eq!(entries(&cache), Vec::<PathBuf>::new());
    });
}
