//! `filmcraft-cli link-serve`: this program as the Craft Link helper.
//!
//! EffectCraft starts the helper to show a FilmCraft sequence as footage with no render in between
//! (a dynamic link). Requests arrive on standard input and answers leave on standard output, which
//! carries nothing else (`craft_link::proto`, `craft_link::framing`); what goes wrong is said on
//! standard error. So nothing on this path may use `outln!`, `out!` or `print` of main.rs.
//!
//! `main` asks [`wanted`] before the async runtime starts and before the arguments are parsed: the
//! helper opens projects itself, read only, and takes none of the CLI's options (`--project`,
//! `--save`, `--bridge`), no project lock and no data directory.

use std::ffi::{OsStr, OsString};
use std::process::ExitCode;

/// The subcommand of a helper start. The same text as `craft_link::proto::SERVE_SUBCOMMAND`, which
/// the client in EffectCraft passes; written out here so this module needs the host crate alone.
const SERVE_SUBCOMMAND: &str = "link-serve";

/// Whether this start is a helper start: `args` (the arguments after the program name) are
/// `link-serve` and nothing else, which is how the client starts it.
///
/// Any other line with `link-serve` in it (`link-serve --project p.fcproj`, `--compact link-serve`,
/// `link-serve --help`) is not a helper start: it goes on to the CLI's own parsing, which prints
/// the help or refuses it as a usage error instead of serving with options it would ignore.
pub fn wanted(mut args: impl Iterator<Item = OsString>) -> bool {
    let first_is_it = args.next().is_some_and(|first| first.as_os_str() == OsStr::new(SERVE_SUBCOMMAND));
    first_is_it && args.next().is_none()
}

/// Run as the helper until the client says `quit` or closes standard input; the result is the
/// exit status of the process. Call it only when [`wanted`] said so, and before anything is
/// written to standard output.
pub fn run() -> ExitCode {
    // The OS hardware video decoders in front of our own, as every other subcommand has them
    // (`register_hardware_decoders` of main.rs is this call). The helper reads no settings, so
    // Settings ▸ Playback ▸ Hardware decoding = Off in the window is not followed here. It writes
    // nothing to standard output, and calling it again is harmless.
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
    fn only_the_bare_subcommand_is_a_helper_start() {
        assert!(wanted(args(&["link-serve"])), "what the client in EffectCraft passes");
        let own: [&[&str]; 5] = [&[], &["--link-serve"], &["link-serve", "--help"], &["link-serve", "--project", "p.fcproj"], &["--compact", "link-serve"]];
        for line in own {
            assert!(!wanted(args(line)), "{line:?} is the CLI's own business");
        }
    }
}
