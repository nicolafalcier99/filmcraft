//! Everything else: graphics and templates, captions and transcripts, markers, history, export, sequence settings,
//! Settings, the Plug-ins panel, the shortcuts window, agents, voice-over and the dialogs.

use super::Explain;

/// The explanation of the button keyed or commanded `key`.
pub(super) fn explain(key: &str) -> Option<Explain> {
    Some(match key {
        "settings.general.showRichToolTips" => {
            Explain::new(tl!("Shows these longer explanations when you rest the pointer on a button.")).needs(tl!("Turn on Show Tool Tips first."))
        }
        _ => return None,
    })
}
