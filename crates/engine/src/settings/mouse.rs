//! What the mouse does with held keys, set in Keyboard and Mouse Shortcuts and kept in the preferences.

use serde::{Deserialize, Serialize};

/// Something for each of the held keys Shift, Alt (Option) and Cmd.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldKeys<T> {
    pub shift: T,
    pub alt: T,
    pub cmd: T,
}

/// A held key's job in a drag of a clip's end with the Selection tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndJob {
    /// The same trim as with no key.
    Same,
    /// The clip keeps its start and no other clip moves.
    InPlace,
    /// Later clips follow the end.
    Ripple,
    /// Only the picture or only the sound of a link.
    OneSide,
}

/// A held key's job in a drag of a clip's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BodyJob {
    Move,
    /// To another track, keeping the time.
    TrackOnly,
    Copy,
    Insert,
}

/// A held key's job in a click on a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClickJob {
    Select,
    /// Adds the clip to the selection, or takes it out.
    Toggle,
    OneSide,
    ToggleOneSide,
}

/// The mouse part of Keyboard and Mouse Shortcuts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MousePrefs {
    /// Dragging a clip's end.
    pub end: HeldKeys<EndJob>,
    /// Dragging a clip's body.
    pub body: HeldKeys<BodyJob>,
    /// Clicking a clip.
    pub click: HeldKeys<ClickJob>,
    /// Keys with which the Razor cuts every track.
    pub razor_all_tracks: HeldKeys<bool>,
    /// Keys with which the Zoom tool zooms out.
    pub zoom_out: HeldKeys<bool>,
    /// Keys with which a Rate Stretch drag of a selected clip stretches the whole selection as a block.
    pub stretch_selection: HeldKeys<bool>,
    /// The command of the mouse's Back button; empty walks back through the folders under the pointer.
    pub back: String,
    /// The same for the Forward button.
    pub forward: String,
}

impl Default for MousePrefs {
    fn default() -> Self {
        Self {
            end: HeldKeys { shift: EndJob::Ripple, alt: EndJob::OneSide, cmd: EndJob::InPlace },
            body: HeldKeys { shift: BodyJob::TrackOnly, alt: BodyJob::Copy, cmd: BodyJob::Insert },
            click: HeldKeys { shift: ClickJob::Toggle, alt: ClickJob::OneSide, cmd: ClickJob::ToggleOneSide },
            razor_all_tracks: HeldKeys { shift: true, alt: false, cmd: false },
            zoom_out: HeldKeys { shift: false, alt: true, cmd: false },
            stretch_selection: HeldKeys { shift: true, alt: false, cmd: false },
            back: String::new(),
            forward: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autosave::Preferences;
    use serde_json::json;

    /// A held key's job is a preference like any other: set by its dotted name, refused when it is not a job.
    #[test]
    fn a_held_keys_job_is_set_by_name_and_refused_when_unknown() {
        let mut p = Preferences::default();
        p.set("mouse.end.shift", json!("ripple")).unwrap();
        p.set("mouse.razorAllTracks.cmd", json!(true)).unwrap();
        p.set("mouse.back", json!("edit.undo")).unwrap();
        assert_eq!(p.mouse.end.shift, EndJob::Ripple);
        let set = p.clone();
        assert!(p.set("mouse.end.shift", json!("fly")).is_err());
        assert_eq!(p, set, "a refused value changes nothing");
        assert_eq!(Preferences::from_value(p.to_value()), set, "the settings survive the file");
    }

    /// A mouse section that cannot be read goes back to its defaults and costs no other setting.
    #[test]
    fn a_broken_mouse_section_costs_no_other_setting() {
        let mut kept = Preferences::default();
        kept.trim.large_trim_offset = 9;
        let mut file = kept.to_value();
        file["mouse"] = json!({"end": {"shift": "fly"}});
        assert_eq!(Preferences::from_value(file), kept);
    }

    #[test]
    fn a_broken_craft_link_section_costs_no_other_setting() {
        let mut kept = Preferences::default();
        kept.trim.large_trim_offset = 9;
        let mut file = kept.to_value();
        file["craftLink"] = json!({"effectcraftPath": 7});
        assert_eq!(Preferences::from_value(file), kept);
    }

    #[test]
    fn a_button_given_a_renamed_command_keeps_it() {
        let mut file = Preferences::default().to_value();
        file["mouse"]["back"] = json!("view.boostQuietAudioWaveforms");
        file["mouse"]["forward"] = json!("edit.undo");
        let p = Preferences::from_value(file);
        assert_eq!((p.mouse.back.as_str(), p.mouse.forward.as_str()), ("view.boostQuietWaveforms", "edit.undo"));
    }
}
