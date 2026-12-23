//! The Timeline with its toolbar, ruler and track headers, the audio meters, the Audio Track Mixer and the Audio Clip
//! Mixer.

use super::{Explain, like};

/// The explanation of the button keyed or commanded `key`.
pub(super) fn explain(key: &str) -> Option<Explain> {
    Some(match key {
        key if like("timeline.track.*.locked", key) => Explain::new(tl!("Locks this track, so edits leave its clips as they are. Click again to unlock it.")),
        _ => return None,
    })
}
