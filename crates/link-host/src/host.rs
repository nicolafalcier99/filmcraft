//! FilmCraft as the server of a link: the helper EffectCraft starts to show a FilmCraft sequence.
//!
//! [`FilmCraftHost`] answers the requests of [`craft_link::server`] from the projects
//! [`ProjectCache`] holds. The cache opens a project read only and reads it again when its file
//! changed, so a save in the FilmCraft window shows in the next frame; every answer carries the
//! stamp of the file it was made from.
//!
//! [`serve`] is the whole helper. `FilmCraft --link-serve` and `filmcraft-cli link-serve` call
//! [`run`] or [`run_and_exit`], which turn its result into the exit status of the process.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use craft_link::{App, AudioData, FrameData, LinkError, LinkHost, Stamp, TargetInfo};

use crate::project_cache::ProjectCache;

/// A project file larger than this is not read: no FilmCraft project comes near it.
const MAX_PROJECT_BYTES: u64 = 1 << 30;

/// The path of a request, refused before the cache reads anything when it cannot be a project
/// file: a relative path (it would be read from whatever folder the helper was started in),
/// something that is not a regular file (a folder, a device, a pipe that never ends), or a file
/// too large to be a project. A file that is not there at this moment is the cache's to answer:
/// a save can take the file away for an instant, and the cache then serves the last good load.
fn checked(project: &Path) -> Result<&Path, LinkError> {
    if !project.is_absolute() {
        return Err(LinkError::Remote(format!("the project path is not absolute: {}", project.display())));
    }
    if let Ok(found) = std::fs::metadata(project) {
        if !found.is_file() {
            return Err(LinkError::Io(format!("{} is not a file", project.display())));
        }
        if found.len() > MAX_PROJECT_BYTES {
            return Err(LinkError::Io(format!("{} is too large to be a FilmCraft project", project.display())));
        }
    }
    Ok(project)
}

/// The sequences of FilmCraft projects, served over a link. Projects are named by absolute paths
/// ([`craft_link::server::serve`] passes no other, and a relative one is refused here too).
pub struct FilmCraftHost {
    cache: ProjectCache,
}

impl FilmCraftHost {
    /// A host with no project loaded: each is read at its first request.
    pub fn new() -> Self {
        Self { cache: ProjectCache::new() }
    }
}

impl Default for FilmCraftHost {
    fn default() -> Self {
        Self::new()
    }
}

impl LinkHost for FilmCraftHost {
    fn app(&self) -> App {
        App::Filmcraft
    }

    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    fn open(&mut self, project: &Path) -> Result<(Stamp, Vec<TargetInfo>), LinkError> {
        let loaded = self.cache.get(checked(project)?)?;
        let targets = crate::targets::targets(&loaded.session);
        Ok((loaded.stamp, targets))
    }

    fn frame(&mut self, project: &Path, target: &str, frame: i64, max_side: u32, transparent: bool) -> Result<FrameData, LinkError> {
        let loaded = self.cache.get(checked(project)?)?;
        crate::frame::frame(loaded, target, frame, max_side, transparent)
    }

    fn audio(&mut self, project: &Path, target: &str, start: i64, frames: u32, sample_rate: u32) -> Result<AudioData, LinkError> {
        let loaded = self.cache.get(checked(project)?)?;
        crate::audio::audio(loaded, target, start, frames, sample_rate)
    }

    // `create` keeps the trait's answer: FilmCraft does not write a project over a link.

    fn close(&mut self, project: &Path) {
        self.cache.close(project);
    }
}

/// Warnings and errors of the `log` macros, one line each on standard error. Without it they are
/// lost: the helper runs before the application installs its own logger.
struct StderrLog;

static STDERR_LOG: StderrLog = StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            // Never `eprintln!`: it panics when the reader of standard error is gone.
            let _ = writeln!(std::io::stderr(), "FilmCraft link-serve: {}: {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

/// Serves link requests on standard input and output until the client says `quit` or closes the
/// input. Nothing but answers goes to standard output; warnings go to standard error. An error is
/// a standard input or output that failed, never a request that failed (that is answered and the
/// helper goes on).
pub fn serve() -> std::io::Result<()> {
    // A logger the binary already installed is left alone (it must not write to standard output).
    if log::set_logger(&STDERR_LOG).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    let mut host = FilmCraftHost::new();
    let served = craft_link::server::serve_stdio(&mut host);
    drop(host);
    // A sequence can hold linked EffectCraft compositions: the helpers started for them must
    // not outlive this one.
    craft_link::client::shutdown_all();
    match served {
        // The client went away without `quit` (it was closed, or it stopped this helper): the
        // ordinary end of a helper, with nobody left to read a message.
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}

/// One line on standard error for a [`serve`] that failed; true when it did not fail.
fn served_well(served: std::io::Result<()>) -> bool {
    match served {
        Ok(()) => true,
        Err(error) => {
            // `eprintln!` panics when the reader of standard error is gone; a helper whose
            // client died must still end quietly.
            let _ = writeln!(std::io::stderr(), "FilmCraft link-serve: {error}");
            false
        }
    }
}

/// [`serve`] for a `main` that returns an [`ExitCode`]: a failure is one line on standard error
/// and a failing exit code.
pub fn run() -> ExitCode {
    if served_well(serve()) { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// [`serve`] for a `main` that does not return an [`ExitCode`]: ends the process with status 0,
/// or with 1 and one line on standard error when the pipes failed.
pub fn run_and_exit() -> ! {
    std::process::exit(i32::from(!served_well(serve())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_that_is_not_there_is_an_error_each_time() {
        let mut host = FilmCraftHost::new();
        let missing = std::env::temp_dir().join("filmcraft-link-host-no-such-folder").join("missing.fcproj");
        assert!(host.open(&missing).is_err());
        assert!(host.frame(&missing, "1", 0, 0, false).is_err());
        assert!(host.audio(&missing, "1", 0, 16, 48_000).is_err());
        // Closing what was never loaded is harmless, and the host still answers afterwards.
        host.close(&missing);
        assert!(host.open(&missing).is_err());
    }

    #[test]
    fn a_path_that_cannot_be_a_project_file_is_refused() {
        let mut host = FilmCraftHost::new();
        // Relative: it would be read from the helper's working folder.
        assert!(matches!(host.open(Path::new("relative.fcproj")), Err(LinkError::Remote(_))));
        assert!(matches!(host.frame(Path::new("relative.fcproj"), "1", 0, 0, false), Err(LinkError::Remote(_))));
        // There, but not a file.
        assert!(matches!(host.open(&std::env::temp_dir()), Err(LinkError::Io(_))));
    }
}
