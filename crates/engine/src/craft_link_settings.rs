//! **Craft Link** settings and labels (a dynamic link between FilmCraft and EffectCraft: an EffectCraft
//! composition in a FilmCraft timeline with no render in between).
//!
//! - Settings ▸ Craft Link ▸ EffectCraft application (`craftLink.effectcraftPath`): the EffectCraft to
//!   start as the link helper. Empty means FilmCraft looks for it in the usual places
//!   (`craft_link::locate`). [`CraftLinkPrefs::apply`] hands the choice to
//!   `craft_link::locate::set_override`, at startup and when the setting changes.
//! - Settings ▸ Labels ▸ Label Defaults ▸ Craft Link (`labels.defaults.dynamicLink`): the label a newly
//!   imported `.craftlink` item gets ([`label_for_import`]).
//!
//! The setting names a program FilmCraft starts, so [`validate_pref`] accepts only a file that is there
//! and is named like EffectCraft. A preferences file can hold a value that never went through that
//! check (written by hand, by another build, or the file has gone since), so [`CraftLinkPrefs::apply`]
//! hands over only a full path named like EffectCraft ([`CraftLinkPrefs::startable_program`]): anything
//! else is never started. `craft_link::locate` leaves out a program that is not there and goes on
//! looking in the usual places; [`CraftLinkPrefs::problem`] is the sentence that says so.

use std::path::{Path, PathBuf};

use craft_link::App;
use filmcraft_project::{Label, MediaRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::LabelPrefs;

/// The settings category (`app.settings.craftLink`) and the first segment of its keys.
pub const CATEGORY: &str = "craftLink";

/// The preference key of [`CraftLinkPrefs::effectcraft_path`].
pub const EFFECTCRAFT_PATH_KEY: &str = "craftLink.effectcraftPath";

/// Longest path the setting takes, in characters.
const MAX_PATH_CHARS: usize = 4096;

/// What the file name of an EffectCraft binary or application starts with, in lower case
/// (`EffectCraft`, `effectcraft-cli`, `EffectCraft.exe`, `EffectCraft Patched.app`).
const EFFECTCRAFT_NAME: &str = "effectcraft";

/// Where the binary is inside a macOS application bundle.
const BUNDLE_BINARY_DIR: [&str; 2] = ["Contents", "MacOS"];

/// The binary's names inside an application bundle, in the order they are tried.
const BUNDLE_BINARIES: [&str; 2] = ["EffectCraft", "effectcraft"];

/// Settings ▸ Craft Link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CraftLinkPrefs {
    /// "EffectCraft application": the EffectCraft binary, or on macOS its `.app`, to start as the link
    /// helper. Empty = find it automatically.
    pub effectcraft_path: String,
}

impl CraftLinkPrefs {
    /// The program to start as EffectCraft's helper, `None` to find it automatically. An application
    /// bundle (`EffectCraft Patched.app`) gives the binary inside it.
    pub fn effectcraft_program(&self) -> Option<PathBuf> {
        program_of(&self.effectcraft_path)
    }

    /// The program `craft_link::locate` may be told to start: [`Self::effectcraft_program`] when it is a
    /// full path named like EffectCraft, whether the file is there or not (`locate` leaves out a file
    /// that is not there and says so in its own "not found" sentence). `None` for an empty setting and
    /// for a saved value that is not an EffectCraft (a relative path, another program): that one is
    /// never started, whatever the preferences file says.
    pub fn startable_program(&self) -> Option<PathBuf> {
        self.effectcraft_program().filter(|program| program.is_absolute() && named_like_effectcraft(program))
    }

    /// Make the setting take effect for the whole process: the choice wins over the places
    /// `craft_link::locate` looks in itself (only the environment variable `CRAFT_LINK_EFFECTCRAFT`
    /// is stronger). Called at startup and when the setting changes.
    pub fn apply(&self) {
        if let Some(why) = self.effectcraft_program().and_then(|program| check_program(&program).err()) {
            // The reason only: the path holds the person's folder names, which stay out of the log.
            log::warn!("Craft Link: the EffectCraft application set in Settings cannot be used: {why}");
        }
        craft_link::locate::set_override(App::Effectcraft, self.startable_program());
    }

    /// Why the EffectCraft the setting names cannot be used, as a sentence for the person; `None`
    /// when the setting is empty or names a usable program. With a problem FilmCraft looks for
    /// EffectCraft in the usual places, so whoever reports "EffectCraft was not found" adds this.
    pub fn problem(&self) -> Option<String> {
        let shown = self.effectcraft_path.trim();
        let program = self.effectcraft_program()?;
        let why = check_program(&program).err()?;
        Some(format!("Settings ▸ Craft Link ▸ EffectCraft application ({shown}): {why}. FilmCraft looks for EffectCraft in the usual places instead."))
    }
}

/// The program a typed path names: the path itself, or the binary inside an application bundle.
fn program_of(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let path = PathBuf::from(text);
    if is_bundle(&path) {
        let dir = BUNDLE_BINARY_DIR.iter().fold(path.clone(), |dir, part| dir.join(part));
        if let Some(binary) = BUNDLE_BINARIES.iter().map(|name| dir.join(name)).find(|binary| binary.is_file()) {
            return Some(binary);
        }
    }
    Some(path)
}

fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case("app"))
}

/// Whether `program` can be started as EffectCraft's helper: an absolute path to a file that is there
/// and is named like EffectCraft.
fn check_program(program: &Path) -> std::result::Result<(), String> {
    if !program.is_absolute() {
        return Err("the path must be a full path, from the root of the disk".into());
    }
    if is_bundle(program) {
        // `program_of` found no binary inside it
        return Err("there is no EffectCraft inside that application".into());
    }
    if !program.is_file() {
        return Err("there is no file there".into());
    }
    if !named_like_effectcraft(program) {
        return Err("the file is not EffectCraft (its name starts with EffectCraft or effectcraft-cli)".into());
    }
    Ok(())
}

/// Whether the file name of `program` starts like an EffectCraft binary or application, in any case.
fn named_like_effectcraft(program: &Path) -> bool {
    program.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().starts_with(EFFECTCRAFT_NAME))
}

/// Check a value for `craftLink.effectcraftPath` (`prefs.set`, the Settings dialog's OK): text, empty
/// or the full path of an EffectCraft that is there. A path that is refused here would be left out by
/// `craft_link::locate` without a word, and FilmCraft would start another EffectCraft than the one
/// asked for.
pub fn validate_pref(key: &str, v: &Value) -> std::result::Result<(), String> {
    let Some(text) = v.as_str() else {
        return Err(format!("`{key}` must be text: the path of EffectCraft, or empty to find it automatically"));
    };
    if text.chars().count() > MAX_PATH_CHARS || text.chars().any(char::is_control) {
        return Err(format!("`{key}` must be a path of at most {MAX_PATH_CHARS} characters on one line"));
    }
    match program_of(text) {
        None => Ok(()),
        Some(program) => check_program(&program).map_err(|why| format!("`{key}`: {why} ({})", text.trim())),
    }
}

/// Whether `key` is a Craft Link setting (`craftLink` or a key under it). These name a program
/// FilmCraft starts, so a caller that lets agents and scripts set preferences can leave them to the
/// person, as it does the agent settings.
pub fn is_craft_link_key(key: &str) -> bool {
    key.strip_prefix(CATEGORY).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// Whether the media file at `path` is a Craft Link item (a `.craftlink` file, any case).
pub fn is_link_path(path: &str) -> bool {
    craft_link::linkfile::is_link_file(Path::new(path))
}

/// Whether a media reference is a Craft Link item: a file that is a `.craftlink`.
pub fn is_link_media(media: &MediaRef) -> bool {
    matches!(media, MediaRef::File { path } if is_link_path(path))
}

/// Settings ▸ Labels ▸ Label Defaults for a newly imported media file: a Craft Link item gets the
/// Craft Link default (`labels.defaults.dynamicLink`), every other file the default of its kind
/// ([`LabelPrefs::for_media`]).
pub fn label_for_import(labels: &LabelPrefs, path: &str, kind: filmcraft_media::MediaKind, has_video: bool, has_audio: bool) -> Label {
    if is_link_path(path) { labels.defaults.dynamic_link } else { labels.for_media(kind, has_video, has_audio) }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        CATEGORY, CraftLinkPrefs, EFFECTCRAFT_PATH_KEY, Label, LabelPrefs, MediaRef, Path, is_craft_link_key, is_link_media, label_for_import, validate_pref,
    };

    fn prefs(path: &str) -> CraftLinkPrefs {
        CraftLinkPrefs { effectcraft_path: path.into() }
    }

    #[test]
    fn an_empty_setting_finds_effectcraft_automatically() {
        assert_eq!(prefs("").effectcraft_program(), None);
        assert_eq!(prefs("  \t").effectcraft_program(), None);
        assert_eq!(prefs("").problem(), None);
        assert!(validate_pref(EFFECTCRAFT_PATH_KEY, &json!("")).is_ok());
        assert!(validate_pref(EFFECTCRAFT_PATH_KEY, &json!("   ")).is_ok());
    }

    #[test]
    fn an_application_bundle_gives_the_binary_inside_it() {
        let temp = tempfile::tempdir().unwrap();
        let bundle = temp.path().join("EffectCraft Patched.app");
        let inside = bundle.join("Contents").join("MacOS");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("EffectCraft"), b"binary").unwrap();
        let typed = format!("  {}  ", bundle.display());
        assert_eq!(prefs(&typed).effectcraft_program(), Some(inside.join("EffectCraft")));
        assert_eq!(prefs(&typed).problem(), None);
        assert!(validate_pref(EFFECTCRAFT_PATH_KEY, &json!(typed)).is_ok());
        // a bundle with nothing inside is refused, and the person is told
        let empty = temp.path().join("EffectCraft.app");
        std::fs::create_dir_all(&empty).unwrap();
        let typed = empty.to_string_lossy().into_owned();
        assert!(validate_pref(EFFECTCRAFT_PATH_KEY, &json!(typed)).is_err());
        assert!(prefs(&typed).problem().is_some());
    }

    #[test]
    fn only_an_effectcraft_that_is_there_is_accepted() {
        let temp = tempfile::tempdir().unwrap();
        let cli = temp.path().join("effectcraft-cli");
        std::fs::write(&cli, b"binary").unwrap();
        let other = temp.path().join("something-else");
        std::fs::write(&other, b"binary").unwrap();
        let missing = temp.path().join("EffectCraft");
        let ok = |path: &Path| validate_pref(EFFECTCRAFT_PATH_KEY, &json!(path.to_string_lossy()));
        assert!(ok(&cli).is_ok());
        assert_eq!(prefs(&cli.to_string_lossy()).effectcraft_program(), Some(cli.clone()));
        assert!(ok(&other).is_err(), "a file that is not EffectCraft");
        assert!(ok(&missing).is_err(), "no file there");
        assert!(ok(temp.path()).is_err(), "a folder");
        assert!(ok(Path::new("effectcraft-cli")).is_err(), "a path that is not full");
        assert!(validate_pref(EFFECTCRAFT_PATH_KEY, &json!(7)).is_err());
        assert!(validate_pref(EFFECTCRAFT_PATH_KEY, &json!("/a\nb/effectcraft-cli")).is_err());
        // a saved path whose file has gone is still handed over, with the reason to show
        let gone = prefs(&missing.to_string_lossy());
        assert_eq!(gone.startable_program(), Some(missing));
        assert!(gone.problem().is_some());
    }

    #[test]
    fn a_saved_value_that_is_not_effectcraft_is_never_started() {
        // `validate_pref` guards `prefs.set`; a preferences file can still hold anything
        let temp = tempfile::tempdir().unwrap();
        let other = temp.path().join("something-else");
        std::fs::write(&other, b"binary").unwrap();
        let saved = prefs(&other.to_string_lossy());
        assert_eq!(saved.startable_program(), None, "a file that is there but is not EffectCraft");
        assert!(saved.problem().is_some());
        let relative = prefs("effectcraft-cli");
        assert_eq!(relative.startable_program(), None, "a path that is not full is looked up nowhere");
        assert!(relative.problem().is_some());
        let cli = temp.path().join("effectcraft-cli");
        std::fs::write(&cli, b"binary").unwrap();
        assert_eq!(prefs(&cli.to_string_lossy()).startable_program(), Some(cli));
    }

    #[test]
    fn craft_link_keys_are_the_category_and_what_is_under_it() {
        assert!(is_craft_link_key(CATEGORY));
        assert!(is_craft_link_key(EFFECTCRAFT_PATH_KEY));
        assert!(!is_craft_link_key("craftLinkOther.path"));
        assert!(!is_craft_link_key("labels.defaults.dynamicLink"));
    }

    #[test]
    fn a_link_file_gets_the_craft_link_label_and_other_media_its_own() {
        use filmcraft_media::MediaKind as K;
        let mut labels = LabelPrefs::default();
        labels.defaults.dynamic_link = Label::Yellow;
        assert_eq!(label_for_import(&labels, "/shots/Intro - Title.craftlink", K::Movie, true, true), Label::Yellow);
        assert_eq!(label_for_import(&labels, "/shots/INTRO.CRAFTLINK", K::Movie, true, false), Label::Yellow);
        assert_eq!(label_for_import(&labels, "/shots/a.mov", K::Movie, true, true), labels.defaults.movie);
        assert_eq!(label_for_import(&labels, "/shots/a.wav", K::AudioOnly, false, true), labels.defaults.audio);
        assert!(is_link_media(&MediaRef::File { path: "/shots/Intro.craftlink".into() }));
        assert!(!is_link_media(&MediaRef::File { path: "/shots/craftlink.mov".into() }));
    }
}
