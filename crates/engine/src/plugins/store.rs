//! The `Plug-ins` folder in the data folder, and `plugins.json` beside it (on/off and the last
//! control values of each plug-in). Links are not followed: a plug-in cannot point out of the folder.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::manifest::{MAX_MANIFEST_BYTES, Manifest};

pub const FOLDER: &str = "Plug-ins";
pub const MANIFEST_FILE: &str = "plugin.json";
pub const STATE_FILE: &str = "plugins.json";
/// Folders read from the `Plug-ins` folder; more are left out and the list says so.
pub const MAX_PLUGINS: usize = 200;
const MAX_STATE_BYTES: u64 = 1024 * 1024;
/// Remembered plug-ins kept in `plugins.json` once their folders are gone.
const MAX_REMEMBERED: usize = 400;
const STATE_VERSION: u32 = 1;

/// One folder of the `Plug-ins` folder: its manifest, or why it cannot be loaded.
pub struct Found {
    pub folder: String,
    pub manifest: Result<Manifest, String>,
}

/// What is remembered about one plug-in between starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub values: Map<String, Value>,
}

impl Default for Saved {
    fn default() -> Self {
        Saved { enabled: true, values: Map::new() }
    }
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    #[serde(default)]
    plugins: BTreeMap<String, Saved>,
}

/// What [`scan`] found.
#[derive(Default)]
pub struct Scan {
    /// The folders of the root in name order.
    pub found: Vec<Found>,
    /// Some were left out (over [`MAX_PLUGINS`]).
    pub truncated: bool,
    /// Why the root itself was not read, when it is there and was not: an empty list alone would read as "no
    /// plug-ins yet".
    pub error: Option<String>,
}

/// The plug-in folders of `root`. A root that is not there yet is an empty list, with no reason.
pub fn scan(root: &Path) -> Scan {
    let unread = |why: String| Scan { error: Some(why), ..Scan::default() };
    // the Plug-ins folder itself must be a real folder too
    match std::fs::symlink_metadata(root) {
        Err(_) => return Scan::default(),
        Ok(m) if m.file_type().is_symlink() => return unread(format!("the {FOLDER} folder is a link, and links are not followed: make it a real folder")),
        Ok(m) if !m.is_dir() => return unread(format!("{FOLDER} is not a folder")),
        Ok(_) => {}
    }
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) => return unread(format!("the {FOLDER} folder cannot be read ({})", e.kind())),
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    let truncated = names.len() > MAX_PLUGINS;
    names.truncate(MAX_PLUGINS);
    Scan { found: names.into_iter().map(|folder| Found { manifest: read_manifest(&root.join(&folder)), folder }).collect(), truncated, error: None }
}

fn read_manifest(dir: &Path) -> Result<Manifest, String> {
    let is_link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    if is_link(dir) {
        return Err("this folder is a link, and links are not followed".into());
    }
    let path = dir.join(MANIFEST_FILE);
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return Err(format!("there is no {MANIFEST_FILE} in this folder"));
    };
    if meta.file_type().is_symlink() || has_other_names(&meta) {
        return Err(format!("{MANIFEST_FILE} is a link, and links are not followed"));
    }
    if !meta.is_file() {
        return Err(format!("{MANIFEST_FILE} is not a file"));
    }
    // read one byte past the limit: a file that grew since it was measured is still refused
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .and_then(|f| f.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{MANIFEST_FILE} cannot be read ({})", e.kind()))?;
    Manifest::parse(&bytes)
}

/// A file with more than one name (a hard link) may also live outside the folder, so it counts as a link.
/// Where the count of names cannot be read (not unix), only symbolic links are found.
fn has_other_names(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.nlink() > 1
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// The remembered plug-ins. A missing, linked, oversized or garbled file means none.
pub fn load_state(data_dir: &Path) -> BTreeMap<String, Saved> {
    let path = data_dir.join(STATE_FILE);
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return BTreeMap::new();
    };
    if !meta.is_file() || meta.len() > MAX_STATE_BYTES {
        log::warn!("{}: not read (not a plain file, or too large)", path.display());
        return BTreeMap::new();
    }
    let parsed = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<StateFile>(&b).map_err(|e| e.to_string()));
    match parsed {
        Ok(file) if file.version == STATE_VERSION => file.plugins,
        Ok(file) => {
            log::warn!("{}: version {} is not read by this FilmCraft", path.display(), file.version);
            BTreeMap::new()
        }
        Err(e) => {
            log::warn!("{}: {e}", path.display());
            BTreeMap::new()
        }
    }
}

/// Write the remembered plug-ins. Those in `loaded` are always kept; others only while the file
/// stays small.
pub fn save_state(data_dir: &Path, saved: &BTreeMap<String, Saved>, loaded: &[&str]) -> std::io::Result<()> {
    /// [`StateFile`] for writing: it borrows the map, so a save copies nothing.
    #[derive(Serialize)]
    struct Written<'a> {
        version: u32,
        plugins: BTreeMap<&'a str, &'a Saved>,
    }
    let keep_all = saved.len() <= MAX_REMEMBERED;
    let plugins = saved.iter().filter(|(id, _)| keep_all || loaded.contains(&id.as_str())).map(|(id, s)| (id.as_str(), s)).collect();
    let text = serde_json::to_vec_pretty(&Written { version: STATE_VERSION, plugins }).map_err(std::io::Error::other)?;
    let path = data_dir.join(STATE_FILE);
    let tmp = data_dir.join(format!("{STATE_FILE}.tmp"));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)
}

/// Make the `Plug-ins` folder with the example and the guide in it, the first time only: once
/// the folder exists nothing is written, so an example the user deleted stays deleted.
pub fn seed(data_dir: &Path, example_folder: &str, example: &str, guide_name: &str, guide: &str) {
    let root = data_dir.join(FOLDER);
    if std::fs::symlink_metadata(&root).is_ok() {
        return;
    }
    let dir = root.join(example_folder);
    let made = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(MANIFEST_FILE), example))
        .and_then(|()| std::fs::write(root.join(guide_name), guide));
    if let Err(e) = made {
        log::warn!("{}: {e}", root.display());
    }
}
