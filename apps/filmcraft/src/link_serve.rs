//! `FilmCraft --link-serve`: this program as the Craft Link helper, with no window.
//!
//! EffectCraft starts the helper to show a FilmCraft sequence as footage with no render in between
//! (a dynamic link). Requests arrive on standard input and answers leave on standard output, which
//! carries nothing else (`craft_link::proto`, `craft_link::framing`); what goes wrong is said on
//! standard error.
//!
//! `main` asks [`wanted`] before it does anything else. A helper therefore selects no launch
//! profile, opens no log file and no crash log, reads and writes no settings, starts no auto-save
//! and no recovery journal, tests no graphics mode, checks for no update and opens no window: the
//! user has the same project open in the real FilmCraft at that moment, and the helper only reads
//! it. The one logger is the host's own (`filmcraft_link_host::host::serve`): warnings, on standard
//! error.

use std::ffi::{OsStr, OsString};
use std::process::ExitCode;

/// The option of a helper start. The same text as `craft_link::proto::SERVE_FLAG`, which the
/// client in EffectCraft passes; written out here so this module needs the host crate alone.
const SERVE_FLAG: &str = "--link-serve";

/// Whether this start is a helper start: one of `args` (the arguments after the program name) is
/// exactly `--link-serve`.
///
/// Anywhere in the line, not only first: a Nightly start by the Launcher is
/// `--launch-profile nightly-v1 --profile-root <dir> -- --link-serve`. Only the exact text counts
/// (`--link-serve=1` and `link-serve` are not it), and an argument that is not Unicode is never it.
pub fn wanted(mut args: impl Iterator<Item = OsString>) -> bool {
    let flag = OsStr::new(SERVE_FLAG);
    args.any(|arg| arg.as_os_str() == flag)
}

/// Run as the helper until the client says `quit` or closes standard input; the result is the
/// exit status of the process. Call it only when [`wanted`] said so, and before anything is
/// written to standard output.
pub fn run() -> ExitCode {
    // The OS hardware video decoders in front of our own, as in the window and in the CLI. The
    // helper reads no settings, so it uses them even while Settings ▸ Playback ▸ Hardware decoding
    // is Off in the window (`filmcraft_codecs::hw` starts with them on); streams they do not take
    // still use our decoders. Called directly, not through `register_hardware_decoders` of
    // main.rs: that one logs at info level, which the helper does not show. It writes nothing to
    // standard output, and calling it again is harmless.
    filmcraft_platform::register();
    filmcraft_link_host::host::run()
}

#[cfg(test)]
mod tests {
    use super::wanted;
    use std::ffi::OsString;

    fn args(values: &[&str]) -> std::vec::IntoIter<OsString> {
        values.iter().map(OsString::from).collect::<Vec<_>>().into_iter()
    }

    #[test]
    fn a_helper_start_is_told_from_a_start_that_opens_a_window() {
        assert!(wanted(args(&["--link-serve"])), "what the client in EffectCraft passes");
        let launcher = ["--launch-profile", "nightly-v1", "--profile-root", "/nightly-data/profiles/filmcraft", "--", "--link-serve"];
        assert!(wanted(args(&launcher)), "a Launcher start");
        let window: [&[&str]; 6] = [&[], &["cut.fcproj"], &["--empty", "--no-recover"], &["link-serve"], &["--link-serve=1"], &["--link-server"]];
        for line in window {
            assert!(!wanted(args(line)), "{line:?} opens the window");
        }
    }
}
