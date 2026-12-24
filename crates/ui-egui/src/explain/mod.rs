//! The explanations of the app's buttons, one file per area. A button that rests under the pointer or holds the
//! keyboard long enough shows its explanation in its tooltip box (`craft::ui::contract::explain`).
//!
//! # Writing an explanation
//! Each area file has one `explain(key)` that matches a button's automation key (or the id of the command it is bound
//! to) and answers with an [`Explain`]:
//!
//! ```ignore
//! "markers.selectAll" => Explain::new(tl!("Selects every marker in the list.")),
//! key if like("timeline.track.*.locked", key) => {
//!     Explain::new(tl!("Locks this track.")).needs(tl!("Open a sequence first."))
//! }
//! ```
//!
//! - One or two short sentences of simple English, at most [`MAX_CHARS`] characters, the `needs` sentence included.
//! - Say what a click does and to what. Name a held key that changes it, and say when it cannot be undone.
//! - `needs` is what a greyed-out button says it takes to use it.
//! - Always `tl!` with a literal, so the translation catalogs see the text.
//! - A key built at run time (one per track, per effect parameter, per colour) is matched with [`like`].

mod effects;
mod monitors;
mod project;
mod rest;
mod timeline;

use craft::ui::contract::explain::{Explained, Explainer};

/// The most characters an explanation takes in English.
pub const MAX_CHARS: usize = 160;

/// One button's explanation.
pub(crate) struct Explain {
    what: &'static str,
    needs: Option<&'static str>,
}

impl Explain {
    /// What a click does.
    pub(crate) fn new(what: &'static str) -> Self {
        Explain { what, needs: None }
    }

    /// What it takes to use the button, said while it is greyed out.
    pub(crate) fn needs(mut self, needs: &'static str) -> Self {
        self.needs = Some(needs);
        self
    }

    /// `needs` for a button that has no need of its own.
    pub(crate) fn or_needs(mut self, needs: &'static str) -> Self {
        self.needs.get_or_insert(needs);
        self
    }

    fn text(self, enabled: bool) -> String {
        match self.needs.filter(|_| !enabled) {
            Some(needs) => format!("{} {needs}", self.what),
            None => self.what.to_owned(),
        }
    }
}

/// Whether `key` matches `pattern`, in which each `*` stands for one or more characters.
pub(crate) fn like(pattern: &str, key: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = parts.next().and_then(|head| key.strip_prefix(head)) else { return false };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        // the `*` before `part` takes at least one character
        let mut chars = rest.chars();
        if chars.next().is_none() {
            return false;
        }
        rest = chars.as_str();
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    false
}

fn find(name: &str) -> Option<Explain> {
    [timeline::explain, monitors::explain, effects::explain, project::explain, rest::explain].into_iter().find_map(|area| area(name))
}

/// The explanation, in the interface language, of the button keyed `key` or bound to `command`; `enabled` is whether
/// it can be used now.
pub fn text(key: Option<&str>, command: Option<&str>, enabled: bool) -> Option<String> {
    key.and_then(find).or_else(|| command.and_then(find)).map(|found| found.text(enabled))
}

/// What the framework looks explanations up with, after `wait` seconds of rest.
pub(crate) fn explainer(wait: u32) -> Explainer {
    Explainer::new(f64::from(wait.clamp(1, 10)), |control: &Explained<'_>| text(control.key, control.command, control.enabled))
}

#[cfg(test)]
mod tests {
    use super::{MAX_CHARS, like, text};

    #[test]
    fn a_greyed_out_button_also_says_what_it_needs() {
        let key = Some("timeline.settings.thumbnails.head");
        let on = text(key, None, true).expect("the premise: the button has a text");
        let off = text(key, None, false).expect("and one while it is greyed out");
        assert!(off.starts_with(&on) && off.len() > on.len(), "{off}");
    }

    #[test]
    fn a_button_without_a_text_of_its_own_uses_that_of_its_command() {
        let found = text(None, Some("edit.find"), true);
        assert!(found.is_some(), "the premise: the command has a text");
        assert_eq!(text(Some("no.such.button"), Some("edit.find"), true), found);
    }

    #[test]
    fn the_heading_of_a_plug_in_has_a_text_with_or_without_a_dot_in_its_id() {
        for key in ["plugins.violet", "plugins.filmcraft.fade-in-out"] {
            assert!(text(Some(key), None, true).is_some(), "{key}");
        }
    }

    #[test]
    fn the_search_field_of_the_plug_ins_is_not_explained_as_a_plug_in() {
        let search = text(Some("plugins.search"), None, true);
        assert!(search.is_some());
        assert_ne!(search, text(Some("plugins.violet"), None, true));
    }

    /// The star sits on the chip of the theme, and a click on it does not pick the theme.
    #[test]
    fn the_star_of_a_theme_is_not_explained_as_picking_the_theme() {
        for chip in ["settings.appearance.theme.dark.craft.charcoal", "settings.appearance.theme.light.craft.pro"] {
            let star = text(Some(&format!("{chip}.favorite")), None, true);
            assert!(star.is_some(), "{chip}");
            assert_ne!(star, text(Some(chip), None, true), "{chip}");
        }
    }

    /// An action without a text of its own shows that of its notice.
    #[test]
    fn stopping_the_download_of_the_natural_voices_is_not_explained_as_starting_it() {
        let texts = ["tts.download", "tts.download.cancel", "tts.download.confirm", "tts.download.dismiss"].map(|key| text(Some(key), None, true));
        for (at, found) in texts.iter().enumerate() {
            assert!(found.is_some() && !texts[..at].contains(found), "{at}: {found:?}");
        }
    }

    /// The lookup does not know which of the two greys the button out, so the text has to be true for both.
    #[test]
    fn a_button_of_the_shortcuts_window_names_its_own_need_and_an_open_question() {
        let needs = |key: &str| {
            let on = text(Some(key), None, true).expect("the premise: the button has a text");
            text(Some(key), None, false).expect("and one while it is greyed out")[on.len()..].to_owned()
        };
        // greyed out only while the window asks something
        let question = needs("shortcuts.export");
        assert!(question.contains("the question"), "{question}");
        for key in [
            "shortcuts.assignKey",
            "shortcuts.delete",
            "shortcuts.detail.assign",
            "shortcuts.detail.clear",
            "shortcuts.detail.useDefault",
            "shortcuts.mouse.assign.back",
            "shortcuts.mouse.assign.forward",
            "shortcuts.mouse.resetAll",
            "shortcuts.redo",
            "shortcuts.rename",
            "shortcuts.resetAll",
            "shortcuts.restore.edit.undo",
            "shortcuts.revert",
            "shortcuts.save",
            "shortcuts.setForm.ok",
            "shortcuts.undo",
        ] {
            let needs = needs(key);
            assert!(needs.contains("the question") && !needs.trim().to_lowercase().starts_with("answer"), "{key}: {needs}");
        }
    }

    /// A setting without a text of its own falls back on one that fits any effect. The color keys have one for each.
    #[test]
    fn every_setting_of_the_color_keys_and_the_parts_of_its_row_have_a_text_of_their_own() {
        let blur = &filmcraft_project::find_effect("gaussian_blur").expect("the effect").params[0];
        let general = text(Some(&format!("effectControls.gaussian_blur.{}", blur.id)), None, true).expect("the premise: any setting has a text");
        for effect in ["ultra_key", "color_key", "luma_key", "track_matte"] {
            let header = format!("effectControls.effect.{effect}");
            let settings = filmcraft_project::find_effect(effect).expect("the effect").params.iter();
            let settings: Vec<String> = settings.map(|setting| format!("effectControls.{effect}.{}", setting.id)).collect();
            let parts = settings.iter().flat_map(|row| ["lane", "keyframe.0", "stopwatch", "reset"].map(|part| format!("{row}.{part}")));
            for key in parts.chain(settings.iter().cloned()).chain([header]) {
                let own = text(Some(&key), None, true);
                assert!(own.as_ref().is_some_and(|own| *own != general), "{key}: {own:?}");
                for enabled in [true, false] {
                    let chars = text(Some(&key), None, enabled).map_or(0, |text| text.chars().count());
                    assert!(chars <= MAX_CHARS, "{key}: {chars} characters");
                }
            }
            for row in &settings {
                assert_eq!(text(Some(&format!("{row}.name")), None, true), text(Some(row), None, true), "the name of a row says what the row says");
            }
        }
    }

    /// Edge Thin is greyed out while Remove Fringe is off, so its hover says what to turn on.
    #[test]
    fn a_greyed_out_edge_thin_says_what_it_needs() {
        for part in ["", ".name", ".lane", ".stopwatch", ".reset"] {
            let key = format!("effectControls.color_key.thin{part}");
            let on = text(Some(&key), None, true).expect("the premise: the row has a text");
            let off = text(Some(&key), None, false).expect("and one while it is greyed out");
            assert!(off.len() > on.len() && off.starts_with(&on), "{key}: {off}");
            assert!(part == ".lane" || off.contains("Remove Fringe"), "{key}: {off}");
        }
    }

    #[test]
    fn the_lane_of_a_setting_that_cannot_have_keyframes_does_not_offer_to_show_them() {
        let lane = |effect: &str, setting: &str| text(Some(&format!("effectControls.{effect}.{setting}.lane")), None, true).expect("a lane has a text");
        let (moving, still) = (lane("motion", "scale"), lane("motion", "uniform_scale"));
        assert_ne!(moving, still);
        for effect in filmcraft_project::effect_defs() {
            for setting in &effect.params {
                let expected = if setting.animatable { &moving } else { &still };
                assert_eq!(lane(effect.id, setting.id), *expected, "{}.{}", effect.id, setting.id);
            }
        }
    }

    #[test]
    fn a_star_stands_for_one_or_more_characters() {
        assert!(like("timeline.track.*.locked", "timeline.track.V1.locked"));
        assert!(like("effect.*.reset", "effect.3.radius.reset"));
        assert!(like("colour.*", "colour.#ff0000"));
        assert!(like("a.*.b.*", "a.1.b.2"));
        assert!(!like("timeline.track.*.locked", "timeline.track..locked"));
        assert!(!like("timeline.track.*.locked", "timeline.track.V1.muted"));
        assert!(!like("markers.add", "markers.addAll"));
        assert!(!like("colour.*", "colour."));
    }
}
