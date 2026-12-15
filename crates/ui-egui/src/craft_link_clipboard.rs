//! Craft Link on the system clipboard: FILES (`.craftlink`, `.ecproj`, media) put and read as a file list,
//! the way Finder copies files. One small seam so tests never touch the real clipboard.
//!
//! - [`FileClipboard`]: the seam. [`SystemFileClipboard`] is the real one (arboard, desktop only);
//!   [`FakeFileClipboard`] is the test one (and what the web build gets: an empty clipboard).
//! - [`link_file_kind`]: which dropped or pasted files are Craft Link files and EffectCraft projects.

use std::path::{Path, PathBuf};

/// The system clipboard seen as a list of files.
pub trait FileClipboard {
    /// Replaces the clipboard with these files (as Finder's Copy does).
    fn put_files(&mut self, paths: &[PathBuf]) -> Result<(), String>;
    /// The files on the clipboard; empty when it holds no files (text, an image, nothing).
    fn files(&mut self) -> Result<Vec<PathBuf>, String>;
}

/// The real system clipboard (macOS pasteboard `public.file-url`, Windows `CF_HDROP`, X11/Wayland
/// `text/uri-list`), through arboard.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemFileClipboard;

#[cfg(not(target_arch = "wasm32"))]
impl FileClipboard for SystemFileClipboard {
    fn put_files(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
        clipboard.set().file_list(paths).map_err(|error| error.to_string())
    }

    fn files(&mut self) -> Result<Vec<PathBuf>, String> {
        let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
        match clipboard.get().file_list() {
            Ok(files) => Ok(files),
            // Text, an image or nothing on the clipboard: no files, not an error.
            Err(arboard::Error::ContentNotAvailable) => Ok(Vec::new()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// An in-memory clipboard for tests (and the web build, where there is no file clipboard).
#[derive(Debug, Default, Clone)]
pub struct FakeFileClipboard {
    /// What the clipboard holds.
    pub held: Vec<PathBuf>,
    /// When set, every call fails with this message.
    pub fail: Option<String>,
    /// How many times `put_files` was called.
    pub puts: usize,
}

impl FakeFileClipboard {
    /// A fake clipboard already holding these files.
    pub fn holding(paths: &[PathBuf]) -> Self {
        Self { held: paths.to_vec(), ..Self::default() }
    }
}

impl FileClipboard for FakeFileClipboard {
    fn put_files(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        if let Some(error) = &self.fail {
            return Err(error.clone());
        }
        self.puts += 1;
        self.held = paths.to_vec();
        Ok(())
    }

    fn files(&mut self) -> Result<Vec<PathBuf>, String> {
        if let Some(error) = &self.fail {
            return Err(error.clone());
        }
        Ok(self.held.clone())
    }
}

/// The clipboard the app uses: the system one on the desktop, an empty fake on the web.
pub fn system() -> Box<dyn FileClipboard> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Box::new(SystemFileClipboard)
    }
    #[cfg(target_arch = "wasm32")]
    {
        Box::new(FakeFileClipboard::default())
    }
}

/// The host's clipboard hook ([`crate::hooks::HostHooks::put_files_on_clipboard`]) as a [`FileClipboard`] that can only
/// put files; without a hook every put fails with a sentence for the status line.
pub struct HostFileClipboard<'a>(pub Option<&'a mut (dyn FnMut(&[PathBuf]) -> Result<(), String> + 'static)>);

impl FileClipboard for HostFileClipboard<'_> {
    fn put_files(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        match self.0.as_mut() {
            Some(put) => put(paths),
            None => Err("this build has no system clipboard for files".to_string()),
        }
    }

    fn files(&mut self) -> Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }
}

/// What kind of file a clipboard or dropped path is, for Craft Link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFileKind {
    /// A `.craftlink` file: one EffectCraft composition, imported as media.
    CraftLink,
    /// An `.ecproj` EffectCraft project: opens the Import EffectCraft Composition form.
    EffectCraftProject,
    /// Any other file: ordinary media (the importer decides whether it can read it).
    Other,
}

/// The kind of `path`, by its extension (case ignored).
pub fn link_file_kind(path: &Path) -> LinkFileKind {
    let extension = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("craftlink") => LinkFileKind::CraftLink,
        Some("ecproj") => LinkFileKind::EffectCraftProject,
        _ => LinkFileKind::Other,
    }
}

/// Whether any of `paths` is a Craft Link file or an EffectCraft project.
pub fn has_link_files(paths: &[PathBuf]) -> bool {
    paths.iter().any(|p| link_file_kind(p) != LinkFileKind::Other)
}

/// Splits dropped or pasted `paths` into the EffectCraft projects (they open Import EffectCraft Composition) and the
/// rest (`.craftlink` files and media, imported as usual), each in its order.
pub fn split_projects(paths: Vec<String>) -> (Vec<String>, Vec<String>) {
    paths.into_iter().partition(|path| link_file_kind(Path::new(path)) == LinkFileKind::EffectCraftProject)
}

/// The pasted `paths` without the Craft Link files that link a FilmCraft sequence (`"app": "filmcraft"`): those are
/// this app's own sequences, just copied with Copy as Craft Link for EffectCraft; FilmCraft cannot link to itself, so
/// Paste here leaves them out and does what it did before Craft Link (the copied clips). A `.craftlink` that cannot be
/// read stays in: the import says what is wrong with it.
pub fn without_own_links(paths: Vec<String>) -> Vec<String> {
    paths
        .into_iter()
        .filter(|path| {
            let path = Path::new(path);
            link_file_kind(path) != LinkFileKind::CraftLink
                || !craft_link::linkfile::LinkFile::read(path).is_ok_and(|link| link.app == craft_link::App::Filmcraft)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn fake_clipboard_round_trips_files() {
        let mut clip = FakeFileClipboard::default();
        assert_eq!(clip.files(), Ok(Vec::new()));
        clip.put_files(&[p("/a/Comp 1.craftlink")]).ok();
        assert_eq!(clip.files(), Ok(vec![p("/a/Comp 1.craftlink")]));
        assert_eq!(clip.puts, 1);
        clip.fail = Some("no clipboard".into());
        assert!(clip.files().is_err());
        assert!(clip.put_files(&[]).is_err());
    }

    #[test]
    fn kinds_by_extension_ignore_case() {
        assert_eq!(link_file_kind(Path::new("/x/A.CraftLink")), LinkFileKind::CraftLink);
        assert_eq!(link_file_kind(Path::new("/x/Show.ECPROJ")), LinkFileKind::EffectCraftProject);
        assert_eq!(link_file_kind(Path::new("/x/clip.mov")), LinkFileKind::Other);
        assert_eq!(link_file_kind(Path::new("/x/noext")), LinkFileKind::Other);
    }

    #[test]
    fn projects_leave_the_media_and_links_in_order() {
        let paths = vec!["/a/x.mov".to_string(), "/a/Show.ecproj".to_string(), "/a/C.craftlink".to_string()];
        let (projects, rest) = split_projects(paths);
        assert_eq!(projects, vec!["/a/Show.ecproj".to_string()]);
        assert_eq!(rest, vec!["/a/x.mov".to_string(), "/a/C.craftlink".to_string()]);
    }

    #[test]
    fn own_sequence_links_are_left_out_of_a_paste() {
        let dir = tempfile::tempdir().unwrap();
        let link = |app: craft_link::App, project: &str, name: &str| {
            let project = dir.path().join(project);
            let file = dir.path().join(format!("{name}.craftlink"));
            craft_link::linkfile::LinkFile::new_for(app, &project, &file, "1", name).write(&file).unwrap();
            file.to_string_lossy().into_owned()
        };
        let own = link(craft_link::App::Filmcraft, "film.fcproj", "Seq");
        let comp = link(craft_link::App::Effectcraft, "show.ecproj", "Comp");
        let broken = dir.path().join("Broken.craftlink").to_string_lossy().into_owned();
        std::fs::write(&broken, b"not a link").unwrap();
        let paths = vec![own, comp.clone(), "/a/x.mov".to_string(), broken.clone()];
        assert_eq!(without_own_links(paths), vec![comp, "/a/x.mov".to_string(), broken]);
    }
}
