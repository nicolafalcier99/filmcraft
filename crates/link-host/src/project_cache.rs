//! The projects a Craft Link helper has open, each read only.
//!
//! The other application asks for frames and sound of a FilmCraft project (dynamic link). The
//! user has that project open in the real FilmCraft at the same time, so the helper only reads:
//! it takes no project lock, starts no auto-save and no recovery journal, loads and saves no
//! preferences, and its file services refuse every write (`ReadOnlyServices` below).
//!
//! [`ProjectCache::get`] compares the project file's stamp (size and modification time) on every
//! call and reads the file again when it changed, so a save in FilmCraft shows without the client
//! asking for `open`. A file that cannot be read at that moment (it is being written) is retried
//! for up to two seconds; after that the last good load is used, with its old stamp.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use craft_link::linkfile::stamp_of;
use craft_link::{LinkError, Stamp};
use filmcraft_engine::{FsServices, Services, Session, media_browser};
use serde_json::json;

/// Most projects kept loaded; the one used longest ago goes first.
pub const MAX_PROJECTS: usize = 4;
/// How long a file that cannot be read is tried again before the last good load is used.
const RETRY_FOR: Duration = Duration::from_secs(2);
/// The pause between two tries.
const RETRY_EVERY: Duration = Duration::from_millis(50);
/// A file that stayed unreadable is tried again after this long even when it looks the same (a
/// failure that was not the file's content: a volume that went away, a permission).
const RETRY_AGAIN_AFTER: Duration = Duration::from_secs(5);

/// A project as it was read from its file.
pub struct Loaded {
    /// The project file when it was read. Every answer made from `session` carries it.
    pub stamp: Stamp,
    /// The headless session holding the project (what `filmcraft-cli` opens a project in). Its
    /// file services refuse writes; nothing in it is saved.
    pub session: Session,
}

/// File services of a helper's session: every read of [`FsServices`], no write.
struct ReadOnlyServices(FsServices);

fn write_refused(path: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{path}: a project opened over Craft Link is read only"))
}

impl Services for ReadOnlyServices {
    fn read_file(&self, path: &str) -> std::io::Result<Vec<u8>> {
        self.0.read_file(path)
    }
    fn read_file_bounded(&self, path: &str, max: u64) -> std::io::Result<Vec<u8>> {
        self.0.read_file_bounded(path, max)
    }
    fn write_file(&self, path: &str, _data: &[u8]) -> std::io::Result<()> {
        Err(write_refused(path))
    }
    fn write_file_new(&self, path: &str, _data: &[u8]) -> std::io::Result<()> {
        Err(write_refused(path))
    }
    fn write_file_new_in_folder(&self, path: &str, _data: &[u8]) -> std::io::Result<()> {
        Err(write_refused(path))
    }
    fn file_size(&self, path: &str) -> std::io::Result<u64> {
        self.0.file_size(path)
    }
    fn read_range(&self, path: &str, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        self.0.read_range(path, offset, len)
    }
    fn reader(&self, path: &str) -> Option<std::io::Result<filmcraft_media::SharedReader>> {
        self.0.reader(path)
    }
    fn list_dir(&self, dir: &str) -> Option<std::io::Result<Vec<String>>> {
        self.0.list_dir(dir)
    }
    fn file_loader(&self) -> Option<filmcraft_media::sequence::FrameLoader> {
        self.0.file_loader()
    }
    fn file_entry(&self, path: &str) -> Option<std::io::Result<media_browser::DirEntry>> {
        self.0.file_entry(path)
    }
    fn list_entries(&self, dir: &str) -> Option<std::io::Result<Vec<media_browser::DirEntry>>> {
        self.0.list_entries(dir)
    }
    fn volumes(&self) -> Vec<media_browser::Volume> {
        self.0.volumes()
    }
    fn home_dir(&self) -> Option<String> {
        self.0.home_dir()
    }
    fn documents_dir(&self) -> Option<String> {
        self.0.documents_dir()
    }
}

/// The project file at `project` (an absolute path) in a new session that writes nothing.
///
/// The session is the plain one `filmcraft-cli` makes, never given `start_autosave`: so it has no
/// auto-save, no recovery journal and no preferences file (the recent-projects list `file.open`
/// keeps stays in memory), and the preferences are the built-in ones (proxies off: the picture is
/// made from the original media). `file.open` gets the project's own path, so the media paths the
/// file stores relative to itself are taken from the project's folder, not from the helper's
/// working directory (`filmcraft_engine::doc_path`).
fn open_read_only(project: &Path) -> Result<Session, String> {
    let path = project.to_str().ok_or_else(|| format!("{}: the path is not valid Unicode", project.display()))?;
    let mut session = Session::new(Arc::new(ReadOnlyServices(FsServices)));
    session.execute("file.open", json!({"path": path})).map_err(|e| e.to_string())?;
    Ok(session)
}

/// The path a project is kept under and opened by: absolute, symbolic links kept, as FilmCraft
/// itself stores the path of a project it opens.
fn key_of(project: &Path) -> PathBuf {
    std::path::absolute(project).unwrap_or_else(|_| project.to_path_buf())
}

/// A load that did not work, and what the file looked like at the last try (None: missing).
struct Failed {
    seen: Option<Stamp>,
    error: LinkError,
}

/// Read the project at `key`, trying again for up to `retry_for` while it cannot be read. A
/// missing file is tried again only with `had_earlier`, a load from before: a save that removes
/// the file and writes it anew leaves it missing for a moment, while a file that was never there
/// is an answer at once.
fn load(key: &Path, retry_for: Duration, had_earlier: bool) -> Result<Loaded, Failed> {
    let deadline = Instant::now() + retry_for;
    loop {
        let seen = stamp_of(key);
        let error = match seen {
            None => {
                let error = LinkError::NotFound(format!("the project {} was not found", key.display()));
                if !had_earlier {
                    return Err(Failed { seen, error });
                }
                error
            }
            // A folder, a pipe, a device under that name: waiting does not make it a project, and
            // it is not opened at all.
            Some(_) if !had_earlier && !key.is_file() => {
                return Err(Failed { seen, error: LinkError::Io(format!("{} is not a project file", key.display())) });
            }
            Some(stamp) => match open_read_only(key) {
                // The same stamp after the read as before it: what was read is that file.
                Ok(session) if stamp_of(key) == Some(stamp) => return Ok(Loaded { stamp, session }),
                // A save landed during the read: what was read may be neither file.
                Ok(_) => LinkError::Io(format!("{} was saved while it was read", key.display())),
                Err(why) => LinkError::Io(why),
            },
        };
        if Instant::now() >= deadline {
            return Err(Failed { seen, error });
        }
        std::thread::sleep(RETRY_EVERY);
    }
}

struct Entry {
    key: PathBuf,
    loaded: Loaded,
    /// What the file looked like when reading it again was last given up (None: missing), and
    /// when that was. While it still looks like that, the last good load is used without trying
    /// again, so a file that stays unreadable costs the two seconds once, not on every frame.
    gave_up_on: Option<(Option<Stamp>, Instant)>,
}

/// Whether giving up on a file that looked like `seen` at `at` still holds for one that looks
/// like `now`.
fn still_given_up(seen: Option<Stamp>, at: Instant, now: Option<Stamp>) -> bool {
    seen == now && at.elapsed() < RETRY_AGAIN_AFTER
}

/// The projects a helper has open, at most [`MAX_PROJECTS`], the one used last at the end.
pub struct ProjectCache {
    entries: Vec<Entry>,
    /// The last project that could not be loaded at all, what its file looked like then, when,
    /// and the error: asked for again while the file is unchanged, it gets the same answer at once.
    refused: Option<(PathBuf, Option<Stamp>, Instant, LinkError)>,
    retry_for: Duration,
}

impl Default for ProjectCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectCache {
    pub fn new() -> Self {
        Self::with_retry(RETRY_FOR)
    }

    /// A cache that tries an unreadable file again for `retry_for` (tests use a short one).
    fn with_retry(retry_for: Duration) -> Self {
        Self { entries: Vec::new(), refused: None, retry_for }
    }

    /// The project at `project`, read from its file as the file is now.
    ///
    /// The file's stamp is taken on every call. The same stamp as the load's: that load. Another
    /// one: the file is read again into a new session (the old one is dropped only once the new
    /// one is there). A file that cannot be read now is tried again for up to two seconds, then
    /// the last good load is given back with its old stamp. With no earlier load, a missing file
    /// is [`LinkError::NotFound`] and an unreadable one [`LinkError::Io`] with the reason.
    pub fn get(&mut self, project: &Path) -> Result<&mut Loaded, LinkError> {
        let key = key_of(project);
        let now = stamp_of(&key);
        let earlier = self.entries.iter().position(|e| e.key == key).map(|at| self.entries.remove(at));
        let entry = match earlier {
            Some(entry) if now == Some(entry.loaded.stamp) || entry.gave_up_on.is_some_and(|(seen, at)| still_given_up(seen, at, now)) => entry,
            Some(mut entry) => {
                // A state given up on was waited for once: looked at again later, it gets one try,
                // so a project file that is gone for good does not stall the pipe again and again.
                let wait = if entry.gave_up_on.is_some_and(|(seen, _)| seen == now) { Duration::ZERO } else { self.retry_for };
                match load(&key, wait, true) {
                    Ok(loaded) => {
                        entry.loaded = loaded;
                        entry.gave_up_on = None;
                    }
                    // the last good project goes on being served, under its old stamp
                    Err(failed) => entry.gave_up_on = Some((failed.seen, Instant::now())),
                }
                entry
            }
            None => {
                let mut wait = self.retry_for;
                if let Some((path, seen, at, error)) = &self.refused
                    && *path == key
                    && *seen == now
                {
                    if now.is_some() && still_given_up(*seen, *at, now) {
                        return Err(error.clone());
                    }
                    // the same unreadable file as before, waited for once already: one try
                    wait = Duration::ZERO;
                }
                match load(&key, wait, false) {
                    Ok(loaded) => {
                        self.refused = None;
                        Entry { key, loaded, gave_up_on: None }
                    }
                    Err(failed) => {
                        self.refused = Some((key, failed.seen, Instant::now(), failed.error.clone()));
                        return Err(failed.error);
                    }
                }
            }
        };
        self.entries.push(entry);
        let extra = self.entries.len().saturating_sub(MAX_PROJECTS);
        self.entries.drain(..extra);
        self.entries.last_mut().map(|e| &mut e.loaded).ok_or_else(|| LinkError::Io("the project that was just loaded is not kept".into()))
    }

    /// Whether `project` is loaded now.
    pub fn is_open(&self, project: &Path) -> bool {
        let key = key_of(project);
        self.entries.iter().any(|e| e.key == key)
    }

    /// Forget `project`: its session, with the media it had open, is dropped. A project that is
    /// not loaded is not an error.
    pub fn close(&mut self, project: &Path) {
        let key = key_of(project);
        self.entries.retain(|e| e.key != key);
        if self.refused.as_ref().is_some_and(|(path, _, _, _)| *path == key) {
            self.refused = None;
        }
    }

    /// Forget every project (the helper is ending).
    pub fn close_all(&mut self) {
        self.entries.clear();
        self.refused = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// A project file named `name` in `dir`, holding an empty project called `project_name`.
    fn write_project(dir: &Path, name: &str, project_name: &str) -> PathBuf {
        let path = dir.join(name);
        let bytes = filmcraft_format::encode(&filmcraft_project::Project::new(project_name), false);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn quick() -> ProjectCache {
        ProjectCache::with_retry(Duration::from_millis(250))
    }

    fn names_in(dir: &Path) -> BTreeSet<String> {
        std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn a_missing_project_with_no_earlier_load_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = quick();
        let r = cache.get(&dir.path().join("nothing.fcproj")).map(|_| ());
        assert!(matches!(r, Err(LinkError::NotFound(_))), "{r:?}");
        assert!(cache.entries.is_empty());
    }

    #[test]
    fn opening_writes_nothing_beside_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_project(dir.path(), "cut.fcproj", "Cut");
        let before = (names_in(dir.path()), std::fs::read(&path).unwrap());
        let mut cache = quick();
        let loaded = cache.get(&path).unwrap();
        assert_eq!(loaded.session.project.name, "Cut");
        assert_eq!(Some(loaded.stamp), stamp_of(&path));
        // no lock file, no auto-save folder, no backup, and the project file as it was
        assert_eq!(before, (names_in(dir.path()), std::fs::read(&path).unwrap()));
    }

    #[test]
    fn the_session_refuses_to_save_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_project(dir.path(), "cut.fcproj", "Cut");
        let bytes = std::fs::read(&path).unwrap();
        let mut cache = quick();
        let loaded = cache.get(&path).unwrap();
        assert!(loaded.session.execute("file.save", json!({})).is_err());
        assert_eq!(bytes, std::fs::read(&path).unwrap());
    }

    #[test]
    fn an_unchanged_file_is_not_read_again_and_a_saved_one_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_project(dir.path(), "cut.fcproj", "First");
        let mut cache = quick();
        let (stamp, instance) = {
            let loaded = cache.get(&path).unwrap();
            (loaded.stamp, loaded.session.project_instance.clone())
        };
        let again = cache.get(&path).unwrap();
        assert!(Arc::ptr_eq(&instance, &again.session.project_instance));
        // a save: another length, so another stamp whatever the clock's step is
        write_project(dir.path(), "cut.fcproj", "Second, with a longer name");
        let saved = cache.get(&path).unwrap();
        assert_ne!(saved.stamp, stamp);
        assert_eq!(saved.session.project.name, "Second, with a longer name");
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn an_unreadable_save_keeps_the_last_good_project_and_its_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_project(dir.path(), "cut.fcproj", "Good");
        let mut cache = quick();
        let stamp = cache.get(&path).unwrap().stamp;
        std::fs::write(&path, b"half a proj").unwrap();
        let kept = cache.get(&path).unwrap();
        assert_eq!(kept.stamp, stamp);
        assert_eq!(kept.session.project.name, "Good");
        // gone altogether: still the last good one
        std::fs::remove_file(&path).unwrap();
        let kept = cache.get(&path).unwrap();
        assert_eq!((kept.stamp, kept.session.project.name.as_str()), (stamp, "Good"));
        // and the next good save is picked up
        write_project(dir.path(), "cut.fcproj", "Good again, and longer");
        assert_eq!(cache.get(&path).unwrap().session.project.name, "Good again, and longer");
    }

    #[test]
    fn a_project_that_never_loaded_is_an_error_until_its_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cut.fcproj");
        std::fs::write(&path, b"not a project").unwrap();
        let mut cache = quick();
        let first = cache.get(&path).map(|_| ());
        assert!(matches!(first, Err(LinkError::Io(_))), "{first:?}");
        assert_eq!(cache.get(&path).map(|_| ()), first);
        write_project(dir.path(), "cut.fcproj", "Now a project");
        assert_eq!(cache.get(&path).unwrap().session.project.name, "Now a project");
    }

    #[test]
    fn the_project_used_longest_ago_makes_room_and_close_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = (0..=MAX_PROJECTS).map(|i| write_project(dir.path(), &format!("p{i}.fcproj"), &format!("P{i}"))).collect();
        let mut cache = quick();
        for path in paths.iter().take(MAX_PROJECTS) {
            cache.get(path).unwrap();
        }
        // the first one is used again, so the second is now the one used longest ago
        cache.get(&paths[0]).unwrap();
        cache.get(&paths[MAX_PROJECTS]).unwrap();
        assert_eq!(cache.entries.len(), MAX_PROJECTS);
        assert!(cache.is_open(&paths[0]));
        assert!(!cache.is_open(&paths[1]));
        cache.close(&paths[0]);
        assert!(!cache.is_open(&paths[0]));
        cache.close_all();
        assert!(cache.entries.is_empty());
    }
}
