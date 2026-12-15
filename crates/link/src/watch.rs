//! Which project file a link file follows, so a save there refreshes the item.
//!
//! A `.craftlink` file is a few lines that never change, while the pictures of its item come from
//! the project it names: FilmCraft's media watcher compares an item's file by size and modification
//! time, and would never see EffectCraft save. So a link file's stamp is taken here with the
//! project's folded in ([`combined_stamp`]): every comparison of two such stamps (the watcher's
//! "did this file change") also sees a save, a replacement, a removal or a return of the project.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use craft_link::LinkFile;

/// Whether `path` is named as a link file (by its extension, any case). Nothing is read.
pub fn is_link_file(path: &Path) -> bool {
    craft_link::linkfile::is_link_file(path)
}

/// The project file `link_file` names, as an absolute path where the link file's own path is one.
/// None when `link_file` is not named as a link file, or can't be read as one (missing, too large,
/// not a link file inside). The project itself is not looked at: it may not be there.
pub fn linked_project(link_file: &Path) -> Option<PathBuf> {
    if !is_link_file(link_file) {
        return None;
    }
    Some(LinkFile::read(link_file).ok()?.project_path(link_file))
}

/// The size and modification time to compare a link file by: its own, with those of the project
/// it names folded in, so the pair moves when either file does. The two sizes are added, and so
/// are the two times, each as its distance from 1970: the result is for comparing with another one
/// of the same link file, not a size or a time of any file.
///
/// None when `link_file` is not named as a link file, or is not there (or the host keeps no
/// modification time). A link file that can't be read as one, or whose project is not a file that
/// is there right now, gives its own size and time alone: the pair still moves once the link file
/// is written properly or the project comes back.
pub fn combined_stamp(link_file: &Path) -> Option<(u64, SystemTime)> {
    if !is_link_file(link_file) {
        return None;
    }
    let own = size_and_time(link_file)?;
    let project = linked_project(link_file).and_then(|project| size_and_time(&project));
    Some(fold(own, project))
}

/// Have the other application's helper read the project `link_file` names as it is now, and wait
/// for it: call this on a worker thread, never on the interface's. The media watcher calls it for
/// a link file whose stamp moved before the refresh opens the link on the interface's thread, so
/// that open is answered from a project the helper holds already, where the helper's reading of a
/// large project anew (seconds) would hold the window. Nothing is returned and nothing fails here:
/// a link file that can't be read, an application that isn't found and a project that won't open
/// are told by the open that follows.
pub fn warm(link_file: &Path) {
    if !is_link_file(link_file) {
        return;
    }
    let Ok(link) = LinkFile::read(link_file) else { return };
    let project = link.project_path(link_file);
    if let Ok(client) = craft_link::client::shared(link.app) {
        // the answer (the project's targets) is the refresh's to take; an error is its to tell
        let _ = client.open(&project);
    }
}

/// The size and modification time of the regular file at `path`.
fn size_and_time(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some((meta.len(), meta.modified().ok()?))
}

/// `own` with `project` folded in ([`combined_stamp`]). A sum too large to be a time (no file
/// system keeps such times) leaves the link file's own time.
fn fold(own: (u64, SystemTime), project: Option<(u64, SystemTime)>) -> (u64, SystemTime) {
    let Some(project) = project else { return own };
    let size = own.0.wrapping_add(project.0);
    let time = from_epoch(own.1).checked_add(from_epoch(project.1)).and_then(|sum| UNIX_EPOCH.checked_add(sum)).unwrap_or(own.1);
    (size, time)
}

/// How far `time` is from 1970, either way.
fn from_epoch(time: SystemTime) -> Duration {
    time.duration_since(UNIX_EPOCH).unwrap_or_else(|before| before.duration())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link file at `link` naming `project` (as written: relative to the link file's folder, or absolute).
    fn write_link(link: &Path, project: &str) {
        let text = serde_json::json!({"craftLink": 1, "app": "effectcraft", "project": project, "target": "12", "name": "Intro"});
        std::fs::write(link, serde_json::to_vec_pretty(&text).unwrap()).unwrap();
    }

    #[test]
    fn a_link_file_names_its_project_from_its_own_folder() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("Links")).unwrap();
        std::fs::create_dir_all(root.path().join("Graphics")).unwrap();
        let link = root.path().join("Links").join("intro.craftlink");
        write_link(&link, "../Graphics/intro.ecproj");
        let project = linked_project(&link).expect("a link file names a project");
        assert!(project.is_absolute(), "{project:?}");
        assert!(project.ends_with("Graphics/intro.ecproj"), "{project:?}");
        // the project need not be there, and a file that is not a link file names none
        let movie = root.path().join("Links").join("intro.mov");
        std::fs::copy(&link, &movie).unwrap();
        assert_eq!(linked_project(&movie), None);
        assert_eq!(combined_stamp(&movie), None);
        assert_eq!(linked_project(&root.path().join("Links").join("none.craftlink")), None);
        assert_eq!(combined_stamp(&root.path().join("Links").join("none.craftlink")), None);
    }

    #[test]
    fn a_save_of_the_project_moves_the_stamp_of_its_link_file() {
        let root = tempfile::tempdir().unwrap();
        let link = root.path().join("intro.craftlink");
        let project = root.path().join("intro.ecproj");
        write_link(&link, "intro.ecproj");
        // no project yet: the link file's own size and time
        let own = size_and_time(&link).unwrap();
        assert_eq!(combined_stamp(&link), Some(own));
        std::fs::write(&project, b"first save").unwrap();
        let first = combined_stamp(&link).unwrap();
        assert_ne!(first, own, "the project is there now");
        assert_eq!(combined_stamp(&link), Some(first), "nothing changed, nothing moves");
        // a save of another length moves it whatever the clock's step, and the link file is as it was
        std::fs::write(&project, b"second save, longer").unwrap();
        let second = combined_stamp(&link).unwrap();
        assert_ne!(second, first);
        assert_eq!(size_and_time(&link), Some(own));
        // the project gone: back to the link file alone
        std::fs::remove_file(&project).unwrap();
        assert_eq!(combined_stamp(&link), Some(own));
    }

    #[test]
    fn a_later_time_alone_moves_the_stamp() {
        let at = |secs| UNIX_EPOCH + Duration::from_secs(secs);
        let own = (120, at(1_000));
        assert_ne!(fold(own, Some((4_000, at(2_000)))), fold(own, Some((4_000, at(2_001)))), "the project saved at the same length");
        assert_ne!(fold(own, Some((4_000, at(2_000)))), fold((120, at(1_001)), Some((4_000, at(2_000)))), "the link file written again");
        assert_eq!(fold(own, None), own);
    }

    #[test]
    fn a_broken_link_file_keeps_its_own_stamp() {
        let root = tempfile::tempdir().unwrap();
        let link = root.path().join("broken.craftlink");
        std::fs::write(&link, b"not a link file").unwrap();
        assert_eq!(linked_project(&link), None);
        assert_eq!(combined_stamp(&link), size_and_time(&link));
        assert!(combined_stamp(&link).is_some());
    }
}
