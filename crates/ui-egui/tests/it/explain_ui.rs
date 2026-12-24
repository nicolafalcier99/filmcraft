//! Buttons explain themselves after a longer rest (`explain/`): every button on the screens this test opens has a text,
//! except those in [`NO_KEY_YET`], and the Settings switch and delay work. Time passes on the harness's clock only.

use std::collections::{BTreeMap, BTreeSet};

use crate::support::{Drive, Launch, allow_host_error_text, builder, demo_session, driver, in_browser_dir};
use craft::ui::runtime::access::Role;
use egui_kittest::HarnessBuilder;
use filmcraft_engine::transcript::speech_available;
use filmcraft_ui_egui::{FilmcraftApp, explain};
use serde_json::{Value, json};

driver!(Driver; const CLICK_SETTLE: usize = 3;);

const LOCK: &str = "timeline.track.V1.locked";
/// A button with a name box of its own.
const SNAP: &str = "timeline.toggle.snap";

/// The roles of what a click or a drag acts on. A button in the line of a notice, such as Download, has the role of a link.
const BUTTONS: [Role; 8] = [Role::BUTTON, Role::CHECK_BOX, Role::RADIO_BUTTON, Role::SWITCH, Role::COMBO_BOX, Role::SLIDER, Role::SPIN_BUTTON, Role::LINK];

/// Names that need no explanation: they only answer or leave a dialog.
const PLAIN_NAMES: [&str; 3] = ["OK", "Cancel", "Close"];

/// Keys that need no explanation, each with the reason: the key's start, its end, and why.
const EXEMPT: &[(&str, &str, &str)] = &[
    ("timeline.transition.", "", "a single effect on the Timeline"),
    ("timeline.caption.", "", "a single caption on the Timeline"),
    ("timeline.tab.", ".close", "Close"),
    ("script.tab.", ".close", "Close"),
    ("(no key) Dismiss", "", "closes a message, as Close does"),
    ("effectControls.clipBar.clip.", "", "a single clip, on the bar over the Effect Controls lanes"),
    ("effectControls.transition.timeline.a", "", "the single clip before a transition"),
    ("effectControls.transition.timeline.b", "", "the single clip after a transition"),
];

/// What the box says, when one shows.
fn box_text(d: &mut Driver) -> Option<String> {
    let tree = craft::ui::runtime::windows::WindowHost::of(&d.harness.ctx).access_tree_view(egui::ViewportId::ROOT)?;
    for key in tree.keys() {
        if tree.role_of(key) == Some(Role::TOOLTIP) {
            return tree.name_of(key).map(str::to_owned);
        }
    }
    None
}

/// The demo, with half a second of clock to a frame.
fn resting() -> Driver {
    let mut d = Driver::open(demo_session(), builder().with_step_dt(0.5));
    d.frames(3);
    d
}

/// The pointer comes to rest on `id`, after having been well away from it.
fn rest_on(d: &mut Driver, id: &str) {
    d.ok("ui.move", json!({"x": 2.0, "y": 970.0}));
    d.frames(2);
    d.ok("ui.move", json!({"id": id}));
}

#[test]
fn a_button_explains_itself_after_the_delay_set_in_settings() {
    let mut d = resting();
    let what = explain::text(Some(LOCK), None, true).expect("the premise: the track lock has a text");
    rest_on(&mut d, LOCK);
    d.frames(4);
    assert!(!box_text(&mut d).is_some_and(|text| text.contains(&what)), "not before the delay");
    d.frames(10);
    let shown = box_text(&mut d).expect("a box after the delay");
    assert!(shown.ends_with(&what), "{shown}");

    // a longer delay holds it back longer
    d.exec("prefs.set", json!({"key": "general.toolTipWait", "value": 10}));
    d.frames(2);
    rest_on(&mut d, LOCK);
    d.frames(12);
    assert!(!box_text(&mut d).is_some_and(|text| text.contains(&what)), "six seconds are not ten");
    d.frames(12);
    assert!(box_text(&mut d).is_some_and(|text| text.contains(&what)), "ten are");
}

/// The switch turns the explanations off and leaves the names; without tool tips there is no box at all.
#[test]
fn the_settings_turn_off_the_explanations_or_the_whole_box() {
    let mut d = resting();
    let what = explain::text(Some(SNAP), None, true).expect("the premise: the Snap switch has a text");
    let mut box_with = |tips: bool, rich: bool| {
        d.exec("prefs.set", json!({"key": "general.showToolTips", "value": tips}));
        d.exec("prefs.set", json!({"key": "general.showRichToolTips", "value": rich}));
        d.frames(2);
        rest_on(&mut d, SNAP);
        d.frames(30);
        box_text(&mut d)
    };
    let both = box_with(true, true).expect("a box");
    let name = box_with(true, false).expect("the box with the name stays");
    assert!(both.contains(&what) && !name.contains(&what), "{name}");
    assert!(both.starts_with(&name), "the box that grows is the one with the name: {name} / {both}");
    assert_eq!(box_with(false, true), None, "no tool tips, no box");
}

/// A wheel, a curve and a link in a sentence take the pointer with a part that has no key: the box shows the text of the
/// whole control.
#[test]
fn a_control_that_is_pressed_through_a_part_shows_its_own_explanation() {
    let mut d = filled_at(builder().with_step_dt(0.5).with_size(egui::vec2(2200.0, 1400.0)));
    let shows = |d: &mut Driver, id: &str| {
        let what = explain::text(Some(id), None, true).unwrap_or_else(|| panic!("{id} has no text"));
        rest_on(d, id);
        d.frames(14);
        let shown = box_text(d);
        assert!(shown.as_ref().is_some_and(|text| text.contains(&what)), "{id}: {shown:?}");
    };
    d.ok("ui.panel.show", json!({"panel": "LumetriColor"}));
    open_grade_section(&mut d, "Color Wheels & Match");
    shows(&mut d, "lumetri.wheel.wheel_shadows");
    open_grade_section(&mut d, "Curves");
    shows(&mut d, "lumetri.curve.curve_luma");
    offer_speech_model(&mut d);
    shows(&mut d, "speechModel.license.weights");
}

/// A switch inside a list row or a star on a theme does something else than the row or the theme: its box says what.
#[test]
fn a_star_and_a_check_box_in_a_list_explain_themselves() {
    let mut d = filled_at(builder().with_step_dt(0.5).with_size(egui::vec2(2200.0, 1400.0)));
    let says = |d: &mut Driver, id: &str, word: &str| {
        rest_on(d, id);
        d.frames(14);
        let shown = box_text(d);
        assert!(shown.as_ref().is_some_and(|text| text.contains(word)), "{id}: {shown:?}");
    };
    open_edit_columns(&mut d);
    says(&mut d, "mediaBrowser.columns.Audio Info", "Shows or hides this column");
    says(&mut d, "mediaBrowser.columns.Name", "always shown");
    d.click("mediaBrowser.columns.cancel");
    open_appearance(&mut d);
    says(&mut d, "settings.appearance.theme.dark.craft.charcoal.favorite", "favorites, or takes it out");
    d.click("settings.cancel");
    open_preset_manager(&mut d);
    says(&mut d, "presetManager.item.Apple ProRes 422 LT.mark", "Favorites group");
}

/// Edit Columns of the Media Browser.
fn open_edit_columns(d: &mut Driver) {
    d.ok("ui.panel.show", json!({"panel": "MediaBrowser"}));
    d.frames(3);
    d.click("panel.menu.MediaBrowser");
    d.click("mediaBrowser.menu.editColumns");
    d.wait_for("mediaBrowser.columns.Name");
}

/// Settings > Appearance with a light and a dark theme among the favorites, so both show their star.
fn open_appearance(d: &mut Driver) {
    d.exec("prefs.set", json!({"key": "appearance.favoriteThemes", "value": ["charcoal", "light"]}));
    d.menu("app.settings.appearance");
}

/// The Preset Manager of the Export page, with one preset in its list.
fn open_preset_manager(d: &mut Driver) {
    d.ok("ui.set", json!({"mode": "export"}));
    d.frames(3);
    d.click("export.preset.more");
    d.ok("ui.dialog.set", json!({"dialog": "top", "field": "query", "value": "ProRes 422 LT"}));
    d.frames(3);
}

fn dialog_open(d: &mut Driver) -> bool {
    d.frames(2);
    let tree = craft::ui::runtime::windows::WindowHost::of(&d.harness.ctx).access_tree_view(egui::ViewportId::ROOT);
    tree.is_some_and(|tree| tree.keys().into_iter().any(|key| tree.role_of(key) == Some(Role::DIALOG)))
}

/// One button seen on a screen.
struct Seen {
    /// The first screen that shows it.
    screen: String,
    name: String,
    /// Whether it can be used on every screen that shows it.
    enabled: bool,
}

/// Whether `key` is that of a color wheel or a curve of Color Grading: a drag acts on it, and its role is that of a group.
fn is_grade_control(key: &str) -> bool {
    key.starts_with("lumetri.wheel.") || key.starts_with("lumetri.curve.")
}

/// The button-like nodes of the window, by key; a button with no key is kept under its name.
fn collect(d: &mut Driver, screen: &str, seen: &mut BTreeMap<String, Seen>) {
    d.frames(3);
    let Some(tree) = craft::ui::runtime::windows::WindowHost::of(&d.harness.ctx).access_tree_view(egui::ViewportId::ROOT) else { return };
    for node in tree.keys() {
        if !tree.role_of(node).is_some_and(|role| BUTTONS.contains(&role)) && !tree.key_of(node).is_some_and(is_grade_control) {
            continue;
        }
        let name = tree.name_of(node).unwrap_or_default().to_owned();
        // the arrow of a drop-down is the drop-down itself: the box over it says what the drop-down's key explains
        let owner = tree.parent_of_key(node).filter(|up| tree.role_of(*up) == Some(Role::COMBO_BOX));
        // a link in a sentence is a part of that paragraph, on one of its lines: the box over it says what the
        // paragraph's key explains
        let sentence = || {
            let line = tree.parent_of_key(node).filter(|up| tree.role_of(node) == Some(Role::LINK) && tree.role_of(*up) == Some(Role::TEXT_RUN))?;
            tree.parent_of_key(line).filter(|up| tree.role_of(*up) == Some(Role::PARAGRAPH))
        };
        let key = tree.key_of(node).or_else(|| owner.or_else(sentence).and_then(|up| tree.key_of(up))).map(str::to_owned);
        let id = key.clone().unwrap_or_else(|| format!("(no key) {name}"));
        let enabled = !tree.is_disabled_key(node);
        seen.entry(id).and_modify(|button| button.enabled &= enabled).or_insert_with(|| Seen { screen: screen.to_owned(), name, enabled });
    }
}

/// The cross that empties a search field, buttons of the update window, the links of About FilmCraft, the sliders of the
/// color editor and the Lightness sliders beside the color wheels, by name: craft-libs draws them with no key and no
/// command, so the app has nothing to look an explanation up with and they show none. The names of the people in the
/// credits of About FilmCraft are such links too; they change with every build, so [`about`] shows the credits without
/// them.
const NO_KEY_YET: &[&str] = &[
    "(no key) Brightness",
    "(no key) Check Again",
    "(no key) Clear",
    "(no key) Color model: HSB",
    "(no key) FilmCraft on getartcraft.com",
    "(no key) Hue",
    "(no key) Join the ArtCraft Discord",
    "(no key) Lightness",
    "(no key) Report an issue",
    "(no key) Restart to Update",
    "(no key) Saturation",
    "(no key) Saturation and brightness X",
    "(no key) Saturation and brightness Y",
    "(no key) Source code on GitHub",
    "(no key) getartcraft.com",
];

fn exempt(key: &str, name: &str) -> bool {
    if NO_KEY_YET.contains(&key) {
        return true;
    }
    // a single clip on the Timeline; what is inside it, such as `timeline.clip.7.volume`, is still a control
    if key.strip_prefix("timeline.clip.").is_some_and(|id| id.parse::<u64>().is_ok()) {
        return true;
    }
    PLAIN_NAMES.contains(&name) || EXEMPT.iter().any(|(start, end, _)| key.starts_with(start) && key.ends_with(end))
}

/// Every command of the menu whose item opens something to fill in: its id.
fn dialog_commands(menu: &Value, out: &mut BTreeSet<String>) {
    match menu {
        Value::Array(rows) => rows.iter().for_each(|row| dialog_commands(row, out)),
        Value::Object(row) => {
            let text = |field: &str| row.get(field).and_then(Value::as_str).unwrap_or_default();
            let opens = text("label").ends_with('…') || text("id").starts_with("app.settings.");
            if opens && !text("id").is_empty() {
                out.insert(text("id").to_owned());
            }
            row.values().for_each(|value| dialog_commands(value, out));
        }
        _ => {}
    }
}

/// The demo with a clip that has effects selected, so the panels about a clip have something to show. The Media
/// Browser starts in an empty folder of the test's own.
fn filled() -> Driver {
    filled_at(builder().with_size(egui::vec2(2200.0, 1400.0)))
}

fn filled_at(window: HarnessBuilder<FilmcraftApp>) -> Driver {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("explain-browser");
    std::fs::create_dir_all(&folder).unwrap();
    let session = in_browser_dir(demo_session(), &folder);
    let mut d = Driver::open(session, window);
    // the language list names each language in its own script
    allow_host_error_text(&d.harness.ctx);
    d.frames(3);
    let sequence = d.exec("sequence.inspect", json!({}));
    if let Some(clip) = sequence["video"][0]["items"][0]["clip"].as_u64() {
        for effect in ["crop", "gaussian_blur", "lumetri"] {
            d.exec("effects.apply", json!({"clips": [clip], "effect": effect}));
        }
        d.exec("timeline.select", json!({"clips": [clip]}));
    }
    d
}

/// Opens `name` in the Color Grading panel and closes its other sections, so what it holds is on the screen.
fn open_grade_section(d: &mut Driver, name: &str) {
    let key = |name: &str| format!("lumetri2:{name}");
    let ui = &mut d.app().ui;
    ui.expanded_fx.retain(|open| !open.starts_with("lumetri2:"));
    ui.expanded_fx.push(key(name));
    ui.collapsed_fx.retain(|closed| *closed != key(name));
    if name != "Basic Correction" {
        ui.collapsed_fx.push(key("Basic Correction"));
    }
    d.frames(3);
}

/// The Transcript tab offers to download the speech model.
fn offer_speech_model(d: &mut Driver) {
    let model = filmcraft_engine::transcript::find_model("whisper-base").expect("a speech model");
    d.app().ui.speech_download = Some(filmcraft_ui_egui::state::SpeechDownload {
        model: model.id.into(),
        then_command: "transcript.generate".into(),
        then_params: json!({}),
        ..Default::default()
    });
    d.ok("ui.panel.show", json!({"panel": "Text"}));
    d.frames(3);
    d.click("text.tab.Transcript");
}

/// Puts `text` in the place of what the field `id` holds.
fn type_over(d: &mut Driver, id: &str, text: &str) {
    d.click(id);
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.key", json!({"key": "Backspace"}));
    if !text.is_empty() {
        d.ok("ui.type", json!({"text": text}));
    }
}

/// Commands that open no window from the menu over the demo: they ask where to save a file, or need what the demo has
/// not, such as a transcript, a copied clip or saved guides. The scenes of this test open the windows of most of them
/// another way; [`UNSEEN`] holds the buttons of those it does not. A command that starts to open must leave this list,
/// and a new one that does not open must be looked at. A build with speech-to-text leaves out [`SPEECH`].
const NOT_OPENED: &[&str] = &[
    "captions.export",
    "clip.editOffline",
    "clip.editSubclip",
    "clip.mergeClips",
    "clip.remix.properties",
    "clip.updateMetadata",
    "edit.pasteAttributes",
    "file.exportEdl",
    "file.exportFcp7Xml",
    "file.exportFcpxml",
    "file.exportGraphicsTemplate",
    "file.exportOtio",
    "file.recover",
    "graphics.template.export",
    "markers.exportCsv",
    "media.createProxies",
    "media.makeOffline",
    "media.replaceFromFolder",
    "sequence.transcribe",
    "transcript.createCaptions",
    "transcript.export",
    "transcript.generate",
    "view.guideTemplates.save",
];

/// The commands of [`NOT_OPENED`] that only a build without speech-to-text refuses. A build with it (the app's own, whose
/// features the tests of this crate share when both are tested together) opens the form of Transcribe Sequence.
/// `transcript.generate` has no form: there it would offer the speech model's download, which [`notices`] shows, or with
/// the model on the computer start to transcribe, so the test does not run it.
const SPEECH: [&str; 2] = ["sequence.transcribe", "transcript.generate"];

/// Buttons that remove, replace or overwrite. They need an explanation even when they read OK, which [`PLAIN_NAMES`]
/// lets pass.
const DESTRUCTIVE: &[&str] = &[
    "automate.ok",
    "backupCleanup.ok",
    "clipMismatch.ok",
    "deleteTracks.ok",
    "editMetadata.ok",
    "exportTemplate.ok",
    "effects.deletePreset.ok",
    "essentialSound.preset.ok",
    "export.replace.ok",
    "exportFrame.replace.ok",
    "graphics.deleteLayer",
    "guides.manage.apply",
    "guides.manage.delete",
    "guides.save.ok",
    "history.deleteRedoable.ok",
    "levelSpeech.ok",
    "linkMedia.scriptMarks.ok",
    "makeOffline.ok",
    "markerProperties.delete",
    "pasteAttributes.ok",
    "presetManager.ok",
    "presetManager.replace.ok",
    "recovery.discard",
    "removeAttributes.ok",
    "replaceFonts.ok",
    "replaceFromFolder.ok",
    "saveArrangement.ok",
    "savePreset.ok",
    "saveTemplate.ok",
    "script.rebind.confirm",
    "shortcuts.detail.clear",
    "shortcuts.detail.remove.0",
    "shortcuts.prompt.delete",
    "shortcuts.prompt.dontSave",
    "shortcuts.prompt.resetAll",
    "sync.ok",
    "text.captions.style.preset.ok",
    "transcribe.ok",
    "updateMetadata.ok",
    "voiceover.discard",
    "workspaces.save.ok",
];

/// Buttons of windows this test does not open, and whether each can be greyed out: importing from EffectCraft starts the
/// other app, Full Screen on Monitor lists the screens of the computer that runs the test, Transcribe Sequence opens only
/// in a build with speech-to-text, the download in Text to Speech needs one with the natural voices, and Merge Clips a
/// picture and a sound file. In Keyboard Shortcuts, two links wait for keys that two commands share. Each needs an
/// explanation, and one that can be greyed out must say what it needs.
const UNSEEN: &[(&str, bool)] = &[
    ("craftLinkImport.ok", true),
    ("craftLinkImport.retry", false),
    ("merge.ignoreHours", true),
    ("merge.method.audio", false),
    ("merge.method.in", false),
    ("merge.method.marker", false),
    ("merge.method.out", false),
    ("merge.method.timecode", false),
    ("merge.offset", false),
    ("merge.removeVideoAudio", false),
    ("monitorFullScreen.display.0", false),
    ("monitorFullScreen.ok", false),
    ("shortcuts.clashes", false),
    ("shortcuts.detail.shadow.0", false),
    ("transcribe.diarize", false),
    ("transcribe.language", false),
    ("transcribe.ok", false),
    ("transcribe.track", false),
    ("tts.download", false),
    ("tts.download.cancel", false),
    ("tts.download.confirm", false),
    ("tts.download.dismiss", false),
];

/// Buttons that wait for something no scene of this test shows: they must say what they need all the same.
const NEEDS: &[&str] = &[
    "labelColor.apply",
    "linkMedia.link",
    "markerColor.add",
    "markerProperties.openLink",
    "shortcuts.assignKey",
    "text.transcribing.cancel",
    "tts.preview",
    "tts.save",
];

/// A button of each area. Without them the test would pass on screens it never reached.
const REACHED: &[&str] = &[
    "(no key) Check Again",
    "(no key) Report an issue",
    "(no key) Restart to Update",
    "about.credits.reverse",
    "about.credits.sort",
    "audioChannels.clips.0.channel.0",
    "audioChannels.count",
    "automate.ok",
    "clipMismatch.alternate",
    "clipMismatch.ok",
    "editCameras.enabled.0",
    "effectControls.motion.scale",
    "effectControls.transition.param.angle",
    "effectControls.transition.param.motion_blur",
    "effectControls.volume.level",
    "essentialSound.preset.ok",
    "essentialSound.repair.noise.amount",
    "essentialSound.volume.levelDb",
    "export.button",
    "export.sendToQueue",
    "fxEditor.parametric_eq.param.master_gain",
    "graphics.align.left",
    "graphics.deleteLayer",
    "graphics.pin.left",
    "graphics.prop.corner_radius",
    "graphics.prop.tracking",
    "graphics.roll.mode",
    "graphics.textProperties.ligatures",
    "guides.save.ok",
    "history.deleteRedoable.ok",
    "home.link.discord",
    "levelSpeech.ok",
    "linkMedia.link",
    "linkMedia.scriptMarks.ok",
    "lumetri.curve.curve_blue",
    "lumetri.curve.curve_green",
    "lumetri.curve.curve_luma",
    "lumetri.curve.curve_red",
    "lumetri.curve.hue_vs_hue",
    "lumetri.curve.hue_vs_luma",
    "lumetri.curve.hue_vs_sat",
    "lumetri.curve.luma_vs_sat",
    "lumetri.curve.sat_vs_sat",
    "lumetri.param.exposure",
    "lumetri.param.hsl_show_mask",
    "lumetri.param.look",
    "lumetri.wheel.wheel_highlights",
    "lumetri.wheel.wheel_midtones",
    "lumetri.wheel.wheel_shadows",
    "(no key) Lightness",
    "pasteAttributes.ok",
    "markerColor.add",
    "markerColor.native",
    "markerProperties.delete",
    "markerProperties.openLink",
    "mediaBrowser.columns.Audio Info",
    "plugins.filmcraft.fade-in-out.apply",
    "presetManager.item.Apple ProRes 422 LT.mark",
    "presetManager.ok",
    "recovery.discard",
    "recovery.later",
    "recovery.recover",
    "program.transport.markers.markIn",
    "projectDialog.cardSize",
    "projectDialog.grid",
    "projectDialog.showDurations",
    "projectDialog.showNames",
    "projectDialog.up.Frame Rate",
    "properties.caption.in",
    "properties.caption.out",
    "restoreCopy.ok",
    "saveArrangement.ok",
    "savePreset.ok",
    "script.new",
    "script.rebind.confirm",
    "sequenceSettings.hlgSdr",
    "sequenceSettings.tracks.video",
    "sequenceSettings.workingSpace",
    "settings.appearance.theme.dark.craft.charcoal.favorite",
    "settings.appearance.theme.light.craft.pro.favorite",
    "settings.general.toolTipWait",
    "settings.labelPresets.ok",
    "shortcuts.assignKey",
    "shortcuts.detail.context",
    "shortcuts.detail.holder.0",
    "shortcuts.detail.new",
    "shortcuts.detail.remove.0",
    "shortcuts.detail.replace.0",
    "shortcuts.detail.typeMore",
    "shortcuts.keyHolder.0",
    "shortcuts.message.goToConflict",
    "shortcuts.prompt.delete",
    "shortcuts.prompt.dontSave",
    "shortcuts.prompt.resetAll",
    "shortcuts.prompt.save",
    "shortcuts.setForm.basedOn",
    "sourceSettings.exposure",
    "sourceSettings.temperature",
    "sourceSettings.tint",
    "speechModel.download",
    "speechModel.license.weights",
    "sync.ok",
    "text.captions.style.preset.ok",
    "text.captions.style.size",
    "text.transcript.generate",
    "timeline.track.V1.locked",
    "tools.Selection",
    "transitionDuration.value",
    "tts.save",
    "voiceover.countdown",
    "voiceover.discard",
];

/// Buttons that a scene of this test shows greyed out. Without them the check of what a greyed-out button needs would pass
/// on states it never reached.
const GREYED_OUT: &[&str] = &[
    "aafExport.renderAudioEffects",
    "effectControls.transition.param.angle",
    "effectControls.transition.param.motion_blur",
    "export.video.aspect",
    "export.video.fieldOrder",
    "levelSpeech.ok",
    "linkMedia.link",
    "markerProperties.apply",
    "markerProperties.next",
    "markerProperties.openLink",
    "markerProperties.previous",
    "mediaBrowser.columns.Name",
    "palette.save",
    "plugins.filmcraft.fade-in-out.apply",
    "presetManager.ok",
    "projectDialog.down.Name",
    "projectDialog.field.Name.show",
    "projectDialog.up.Name",
    "saveArrangement.ok",
    "savePreset.ok",
    "shortcuts.detail.assign",
    "shortcuts.detail.clear",
    "shortcuts.detail.useDefault",
    "shortcuts.setForm.ok",
];

/// Buttons that are always greyed out: their explanation itself says why, so none tells what they need.
const NEVER_USABLE: &[&str] = &[
    "effectControls.clipView.source",
    "sequenceSettings.configurePreview",
    "sequenceSettings.linearColor",
    "sequenceSettings.maxBitDepth",
    "sequenceSettings.resetPreviewSize",
    "settings.playback.enableTransmit",
    "settings.trim.rippleAddsEdits",
    "timeline.captionTrack.C1.sourcePatch",
    "timeline.captionTrack.C1.target",
];

type Buttons = BTreeMap<String, Seen>;

/// Keyboard Shortcuts with a command selected, a key taken from another command, its questions and its New Set form.
fn keyboard_shortcuts(seen: &mut Buttons) {
    let mut d = filled();
    d.menu("help.shortcuts");
    d.click("shortcuts.key.M");
    collect(&mut d, "Keyboard Shortcuts, a command with a key", seen);
    d.click("shortcuts.detail.new");
    d.click("shortcuts.key.N");
    d.wait_for("shortcuts.message.goToConflict");
    collect(&mut d, "Keyboard Shortcuts, a key taken from another command", seen);
    d.click("shortcuts.detail.typeMore");
    d.ok("ui.type", json!({"text": "J"}));
    d.ok("ui.key", json!({"key": "Enter"}));
    collect(&mut d, "Keyboard Shortcuts, typed keys that another command has", seen);
    d.click("shortcuts.detail.clear");
    collect(&mut d, "Keyboard Shortcuts, a command without a key", seen);
    d.click("shortcuts.resetAll");
    let mut asking = Buttons::new();
    collect(&mut d, "the question of Reset All", &mut asking);
    // the question greys out the rest of the window, whatever each button waits for by itself
    let waiting = asking.iter().filter(|(key, button)| !button.enabled && key.starts_with("shortcuts."));
    let silent: Vec<_> = waiting.filter_map(|(key, _)| explain::text(Some(key), None, false)).filter(|text| !text.contains("the question")).collect();
    assert!(silent.is_empty(), "greyed out by an open question, and they do not say so: {silent:#?}");
    collect(&mut d, "the question of Reset All", seen);
    d.click("shortcuts.prompt.cancel");
    d.click("shortcuts.import");
    collect(&mut d, "the question about unsaved shortcuts", seen);
    d.click("shortcuts.prompt.cancel");
    d.click("shortcuts.new");
    collect(&mut d, "New Set", seen);
    type_over(&mut d, "shortcuts.setForm.name", "");
    collect(&mut d, "New Set without a name", seen);
    type_over(&mut d, "shortcuts.setForm.name", "Mine");
    d.click("shortcuts.setForm.ok");
    d.click("shortcuts.delete");
    collect(&mut d, "the question of Delete Set", seen);
}

/// Every section of the Color Grading panel.
fn color_grading(seen: &mut Buttons) {
    let mut d = filled();
    d.ok("ui.panel.show", json!({"panel": "LumetriColor"}));
    for name in ["Basic Correction", "Creative", "Curves", "Color Wheels & Match", "HSL Secondary", "Vignette"] {
        open_grade_section(&mut d, name);
        collect(&mut d, &format!("Color Grading, {name}"), seen);
    }
    open_grade_section(&mut d, "Curves");
    for channel in 0..4 {
        d.click(&format!("lumetri.curveChannel.{channel}"));
        collect(&mut d, &format!("Color Grading, the curve of channel {channel}"), seen);
    }
}

/// The tabs of Sequence Settings and New Sequence that do not show first.
fn sequence_tabs(seen: &mut Buttons) {
    for (command, tab) in [("sequence.settings", "color"), ("sequence.settings", "vr"), ("file.newSequence", "tracks")] {
        let mut d = filled();
        d.menu(command);
        d.click(&format!("sequenceSettings.tab.{tab}"));
        collect(&mut d, &format!("{command}, {tab}"), seen);
    }
}

/// A title of two layers, with each of them selected and with none.
fn a_title(seen: &mut Buttons) {
    let mut d = filled();
    let clip = d.exec("graphics.newText", json!({"text": "Title"}))["clip"].as_u64().expect("a title clip");
    d.exec("graphics.newShape", json!({"clip": clip, "shape": "rectangle"}));
    d.exec("timeline.select", json!({"clips": [clip]}));
    // the rows that only show while their switch is on
    d.exec("graphics.setRoll", json!({"clip": clip, "mode": "roll"}));
    for layer in [0, 1] {
        d.exec("graphics.pin", json!({"clip": clip, "layer": layer, "to": "frame", "edges": ["left"]}));
        let on = json!({"background": true, "shadow": true, "stroke": true, "fill_kind": 1});
        d.exec("graphics.set", json!({"clip": clip, "layer": layer, "props": on}));
    }
    for layers in [vec![], vec![0], vec![1]] {
        d.app().session.state.graphic_layers = layers.clone();
        for panel in ["Properties", "EssentialGraphics", "EffectControls"] {
            d.ok("ui.panel.show", json!({"panel": panel}));
            collect(&mut d, &format!("a title, layers {layers:?}, {panel}"), seen);
        }
    }
    d.app().session.state.graphic_layers = vec![0];
    d.ok("ui.panel.show", json!({"panel": "Properties"}));
    d.frames(3);
    d.click("graphics.textProperties");
    collect(&mut d, "Text Properties", seen);
}

/// A sound clip of each audio type, and its effects in Effect Controls and in their own window.
fn a_sound_clip(seen: &mut Buttons) {
    let mut d = filled();
    let sequence = d.exec("sequence.inspect", json!({}));
    let clip = sequence["audio"][0]["items"][0]["clip"].as_u64().expect("a sound clip");
    d.exec("sequence.linkedSelection", json!({"on": false}));
    d.exec("timeline.select", json!({"clips": [clip]}));
    d.ok("ui.panel.show", json!({"panel": "EssentialSound"}));
    for kind in ["dialogue", "music", "sfx", "ambience"] {
        d.exec("essentialSound.setType", json!({"clips": [clip], "type": kind}));
        collect(&mut d, &format!("a {kind} clip"), seen);
    }
    d.click("essentialSound.preset.save");
    collect(&mut d, "the name of a new sound preset", seen);
    d.exec("essentialSound.clearType", json!({"clips": [clip]}));
    for effect in ["parametric_eq", "graphic_eq", "multiband_compressor", "dynamics_rack"] {
        d.exec("effects.apply", json!({"clips": [clip], "effect": effect}));
        d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
        collect(&mut d, &format!("{effect} on a sound clip"), seen);
        d.click(&format!("effectControls.effect.{effect}.edit"));
        collect(&mut d, &format!("the window of {effect}"), seen);
        d.ok("ui.key", json!({"key": "Escape"}));
        d.exec("edit.undo", json!({}));
    }
}

/// The Text panel with no transcript yet, then with a caption track and a caption.
fn captions(seen: &mut Buttons) {
    let mut d = filled();
    d.ok("ui.panel.show", json!({"panel": "Text"}));
    d.click("text.tab.Transcript");
    collect(&mut d, "the transcript", seen);
    d.exec("captions.newTrack", json!({}));
    d.exec("captions.add", json!({"text": "Hello", "seconds": 1.0}));
    d.click("text.tab.Captions");
    collect(&mut d, "the captions", seen);
    let caption = d.app().session.active_sequence().and_then(|q| q.caption_tracks[0].captions.first()).expect("a caption").id.0;
    d.click(&format!("timeline.caption.{caption}"));
    d.ok("ui.panel.show", json!({"panel": "Properties"}));
    collect(&mut d, "the properties of a caption", seen);
}

/// The voice-over settings, also while a voice is being recorded.
fn a_voice_over(seen: &mut Buttons) {
    let mut d = filled();
    d.menu("voiceover.settingsDialog");
    collect(&mut d, "the voice-over settings", seen);
    d.ok("ui.key", json!({"key": "Escape"}));
    d.exec("audio.voiceover.start", json!({"track": "A1", "time": 0, "preroll": 0}));
    d.menu("voiceover.settingsDialog");
    collect(&mut d, "the voice-over settings while recording", seen);
}

/// The multi-camera view and Edit Cameras, over a clip of two cameras.
fn cameras(seen: &mut Buttons) {
    let mut session = demo_session();
    let mut camera = |color: &str| session.execute("file.newColorMatte", json!({"color": color, "seconds": 4})).unwrap()["item"].clone();
    let items = [camera("#204080"), camera("#804020")];
    let source = session.execute("clip.createMulticam", json!({"items": items, "method": "in"})).unwrap()["sequence"].clone();
    session.execute("source.open", json!({"item": source})).unwrap();
    session.execute("playhead.set", json!({"frame": 0})).unwrap();
    session.execute("source.overwrite", json!({})).unwrap();
    session.execute("playhead.set", json!({"frame": 12})).unwrap();
    let mut d = Driver::open(session, builder().with_size(egui::vec2(2200.0, 1400.0)));
    d.menu("multicam.toggleView");
    collect(&mut d, "the multi-camera view", seen);
    d.menu("multicam.editCamerasDialog");
    collect(&mut d, "Edit Cameras", seen);
}

/// The questions asked before something is replaced or deleted.
fn questions(seen: &mut Buttons) {
    let mut d = filled();
    d.exec("markers.markIn", json!({"seconds": 1.0}));
    d.exec("edit.undo", json!({}));
    d.menu("history.deleteRedoable");
    collect(&mut d, "Delete Redoable Actions", seen);

    let mut d = filled();
    d.menu("edit.copy");
    d.menu("edit.pasteAttributes");
    collect(&mut d, "Paste Attributes", seen);

    let mut d = filled();
    d.ok("ui.menu.invoke", json!({"id": "view.addGuide", "params": {"orientation": "vertical", "position": 1300}}));
    d.menu("view.guideTemplates.save");
    collect(&mut d, "Save Guides as Template", seen);

    let mut d = filled();
    let script = d.exec("script.importText", json!({"name": "Script", "text": "First\nSecond"}))["item"].as_u64().unwrap();
    let movie = movie(&mut d);
    let lines = d.exec("script.inspect", json!({"item": script}))["document"]["lines"].clone();
    let take = json!({"item": script, "source": movie, "startLine": lines[0]["id"], "endLine": lines[1]["id"]});
    let take = d.exec("script.addTake", take)["take"].as_u64().unwrap();
    d.ok("ui.menu.invoke", json!({"id": "script.openPanel", "params": {"item": script}}));
    collect(&mut d, "a script with a take", seen);
    // another clip under a mark: the panel asks before it drops the mark
    d.exec("script.addMark", json!({"item": script, "take": take, "line": lines[1]["id"], "sourceTime": 0}));
    let items = &d.app().session.project.items;
    let other = items.values().find(|item| item.id.0 != movie && item.as_media().is_some()).expect("a second file in the demo").id.0;
    d.exec("project.select", json!({"items": [other]}));
    d.ok("ui.click", json!({"id": format!("script.take.{take}.line.{}", lines[0]["id"]), "button": "right"}));
    d.ok("ui.click", json!({"id": format!("script.take.{take}.rebindSelected")}));
    collect(&mut d, "the script's question before it changes a clip", seen);

    let mut session = demo_session();
    session.execute("file.newSequence", json!({"name": "Empty", "width": 1280, "height": 720, "fps": 25})).unwrap();
    let mut d = Driver::open(session, builder());
    let movie = self::movie(&mut d);
    d.exec("source.open", json!({"item": movie}));
    d.menu("source.overwrite");
    collect(&mut d, "the clip mismatch warning", seen);
}

/// Edit Marker on the first and on the last marker, as a web link too, and the color editor it opens.
fn a_marker(seen: &mut Buttons) {
    use filmcraft_ui_egui::panels::marker_properties::{Owner, open_owned};
    let mut d = filled();
    d.exec("markers.clearAll", json!({}));
    for frame in [30, 90] {
        d.exec("markers.add", json!({"frame": frame}));
    }
    d.exec("colors.addCustom", json!({"color": "#12ABCD"}));
    let owner = Owner::current(d.app(), false).expect("an open sequence");
    let markers = owner.details(d.app()).expect("its markers").3;
    for marker in &markers {
        let ctx = d.harness.ctx.clone();
        open_owned(d.app(), &ctx, marker, owner);
        d.frames(3);
        collect(&mut d, "Edit Marker", seen);
        // the address and its button show for a web link only
        d.click("markerProperties.kind.webLink");
        collect(&mut d, "Edit Marker, a web link", seen);
        d.click("markerProperties.addColor");
        collect(&mut d, "Add Custom Color for a marker", seen);
        d.click("markerColor.cancel");
        type_over(&mut d, "markerProperties.time", "abc");
        collect(&mut d, "Edit Marker, a time that is none", seen);
        d.click("markerProperties.cancel");
    }
    // the editor where the computer has a color window of its own, as on macOS
    d.ok("ui.set", json!({"colorPanel": "offered"}));
    let ctx = d.harness.ctx.clone();
    open_owned(d.app(), &ctx, &markers[0], owner);
    d.frames(3);
    d.click("markerProperties.addColor");
    collect(&mut d, "Add Custom Color with the color window of the computer", seen);
}

/// Project Colors with its editor, and the color editor of the label menu.
fn colors(seen: &mut Buttons) {
    let mut d = filled();
    d.exec("colors.addCustom", json!({"color": "#12ABCD"}));
    d.ok("ui.panel.show", json!({"panel": "Markers"}));
    d.frames(3);
    d.click("markers.manageColors");
    collect(&mut d, "Project Colors", seen);
    d.click("palette.add");
    collect(&mut d, "Project Colors, a new color", seen);
    // half a color code: Save waits
    type_over(&mut d, "paletteColor.hex", "123");
    collect(&mut d, "Project Colors, half a color code", seen);

    let mut d = filled();
    let clip = d.exec("sequence.inspect", json!({}))["video"][0]["items"][0]["clip"].as_u64().expect("a clip");
    d.ok("ui.click", json!({"id": format!("timeline.clip.{clip}"), "button": "right"}));
    d.frames(3);
    d.click("timeline.clipMenu.edit.label");
    d.click("timeline.clipMenu.label.addColor");
    collect(&mut d, "Add Custom Color for a label", seen);
}

/// The windows about the saves of a project folder.
fn saved_versions(seen: &mut Buttons) {
    use filmcraft_format::project_folder::{self as storage, ROOT};
    let tmp = tempfile::tempdir().unwrap();
    let (path, folder) = (tmp.path().join("Feature.fcproj"), tmp.path().join("Feature"));
    let mut project = filmcraft_project::Project::new("Feature");
    let bin = project.add_bin("Cuts", None);
    let id = project.new_sequence("Main", Default::default(), 1, 1, Some(bin));
    std::fs::write(&path, filmcraft_format::encode(&project, false)).unwrap();
    storage::pack(&path, &folder, filmcraft_format::atomic_write_new).unwrap();
    let mut session = filmcraft_engine::Session::local_folder_editor();
    session.execute("file.open", json!({"path": folder.join(ROOT)})).unwrap();
    for start in 1..=3 {
        session
            .edit("Change timecode", |project, _| {
                project.sequence_mut(id).unwrap().start_timecode = start;
                Ok(())
            })
            .unwrap();
        session.execute("file.save", json!({})).unwrap();
    }
    let mut d = Driver::open(session, builder());
    d.menu("project.recoveryVersions");
    collect(&mut d, "Sequence Recovery", seen);
    d.click("sequenceRecovery.ok");
    collect(&mut d, "Recover Sequence", seen);
    d.click("restoreCopy.cancel");
    d.menu("project.recoveryRetention");
    collect(&mut d, "Bin Backup Limits", seen);
    d.click("binLimits.cancel");
    // more saves than the limits allow: there is something to clean up
    storage::set_retention_policy(&folder, storage::RetentionPolicy { enabled: true, max_bin_backups: 1, versions_per_bin: 1 }).unwrap();
    d.menu("project.previewCleanup");
    d.wait_for("backupCleanup.confirm");
    collect(&mut d, "Preview Backup Cleanup", seen);
}

/// The windows that save a preset or a template and those that swap or export one.
fn presets_and_templates(seen: &mut Buttons) {
    let mut d = filled();
    d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
    d.frames(3);
    d.ok("ui.click", json!({"id": "effectControls.effect.crop", "button": "right"}));
    d.frames(3);
    d.click("effectControls.effect.crop.savePreset");
    collect(&mut d, "Save Preset", seen);
    type_over(&mut d, "savePreset.name", "");
    collect(&mut d, "Save Preset without a name", seen);

    let mut d = filled();
    d.exec("captions.newTrack", json!({}));
    d.exec("captions.add", json!({"text": "Hello", "seconds": 1.0}));
    d.ok("ui.panel.show", json!({"panel": "Text"}));
    d.click("text.tab.Captions");
    d.click("text.captions.style.menu");
    d.click("text.captions.style.preset.openSave");
    collect(&mut d, "Save Caption Style Preset", seen);
    d.ok("ui.key", json!({"key": "Escape"}));
    d.ok("ui.menu.invoke", json!({"id": "captions.export", "params": {"format": "mcc"}}));
    collect(&mut d, "Caption Export Settings", seen);

    let mut d = filled();
    let clip = d.exec("graphics.newText", json!({"text": "Title"}))["clip"].as_u64().expect("a title clip");
    d.exec("timeline.select", json!({"clips": [clip]}));
    d.menu("graphics.template.export");
    collect(&mut d, "Export As Motion Graphics Template", seen);
    d.ok("ui.key", json!({"key": "Escape"}));
    d.menu("file.replaceFonts");
    collect(&mut d, "Replace Fonts", seen);
}

/// Windows about a clip that need a clip of their own kind.
fn special_clips(seen: &mut Buttons) {
    let (session, _) = super::remix_ui::session();
    let mut d = Driver::open(session, builder());
    d.menu("clip.remix.enable");
    d.menu("clip.remix.properties");
    collect(&mut d, "Remix Properties", seen);

    let (session, _, subclip) = crate::support::bars_and_subclip((640, 360), (10, 40), true);
    let mut d = Driver::open(session, builder());
    d.exec("project.select", json!({"items": [subclip.0]}));
    d.menu("clip.editSubclip");
    collect(&mut d, "Edit Subclip", seen);

    let mut d = Driver::open(super::transcript_export_ui::session(), builder());
    d.menu("transcript.export");
    collect(&mut d, "Transcript Export Settings", seen);

    let folder = tempfile::tempdir().unwrap();
    let raw = folder.path().join("raw.dng");
    std::fs::write(&raw, super::menus_ui::dng()).unwrap();
    let mut d = filled();
    let item = d.exec("file.import", json!({"paths": [raw.to_string_lossy()]}))["items"][0].clone();
    d.exec("project.select", json!({"items": [item]}));
    d.menu("clip.sourceSettings");
    d.click("sourceSettings.whiteBalance.custom");
    collect(&mut d, "Source Settings of camera raw footage", seen);
}

/// Forms that open from a panel's own menu or for a file of the Project panel, and those that change clips on the Timeline.
fn forms(seen: &mut Buttons) {
    let mut d = filled();
    d.ok("ui.menu.invoke", json!({"id": "projectPanel.freeformOptions"}));
    collect(&mut d, "Freeform View Options", seen);
    d.ok("ui.key", json!({"key": "Escape"}));
    d.ok("ui.menu.invoke", json!({"id": "projectPanel.saveArrangement"}));
    collect(&mut d, "Save Arrangement without a name", seen);
    d.ok("ui.key", json!({"key": "Escape"}));
    let movie = movie(&mut d);
    d.exec("project.select", json!({"items": [movie]}));
    d.menu("clip.audioChannels");
    collect(&mut d, "Audio Channels of a file", seen);

    // small steps, so the two clicks are close enough together for a double-click
    let mut d = filled_at(builder().with_step_dt(1.0 / 60.0).with_size(egui::vec2(2200.0, 1400.0)));
    let sequence = d.app().session.active_sequence().expect("an open sequence");
    let transition = sequence.video_tracks.iter().flat_map(|track| &track.transitions).next().expect("a transition in the demo").id.0;
    d.ok("ui.click", json!({"id": format!("timeline.transition.{transition}"), "count": 2}));
    collect(&mut d, "Set Transition Duration", seen);

    // two clips of two sources
    let mut d = filled();
    let sequence = d.exec("sequence.inspect", json!({}));
    let clips: Vec<Value> = sequence["video"][0]["items"].as_array().unwrap().iter().take(2).map(|item| item["clip"].clone()).collect();
    d.exec("timeline.select", json!({"clips": clips}));
    d.menu("clip.synchronize");
    collect(&mut d, "Synchronize Clips", seen);

    // small steps, so the form is seen before the new strength is measured
    let mut d = filled_at(builder().with_step_dt(1.0 / 60.0).with_size(egui::vec2(2200.0, 1400.0)));
    let sequence = d.exec("sequence.inspect", json!({}));
    d.exec("timeline.select", json!({"clips": [sequence["audio"][0]["items"][0]["clip"]]}));
    d.menu("clip.levelSpeech");
    collect(&mut d, "Level Speech", seen);
    // a new strength is measured once it rests: until then OK waits
    d.ok("ui.dialog.set", json!({"dialog": "top", "field": "strength", "value": 50}));
    collect(&mut d, "Level Speech while it measures", seen);

    let mut d = filled();
    d.menu("app.settings.labels");
    d.click("settings.labelPresets.save");
    collect(&mut d, "the name of a new label preset", seen);
}

/// Windows with stars, check boxes and arrows inside a list: Edit Columns, Metadata Display, the themes, and the Preset
/// Manager with a preset chosen and with none.
fn lists_with_switches(seen: &mut Buttons) {
    let mut d = filled();
    open_edit_columns(&mut d);
    collect(&mut d, "Edit Columns of the Media Browser", seen);
    let mut d = filled();
    d.menu("projectPanel.metadataDisplay");
    collect(&mut d, "Metadata Display", seen);
    let mut d = filled();
    open_appearance(&mut d);
    collect(&mut d, "Appearance with favorite themes", seen);
    let mut d = filled();
    open_preset_manager(&mut d);
    for preset in [json!("Apple ProRes 422 LT"), Value::Null] {
        d.ok("ui.dialog.set", json!({"dialog": "top", "field": "selected", "value": preset}));
        collect(&mut d, &format!("the Preset Manager, selected {preset}"), seen);
    }
}

/// About FilmCraft: its first tab, and the credits without the people in them (see [`NO_KEY_YET`]).
fn about(seen: &mut Buttons) {
    let mut d = filled();
    d.ok("ui.set", json!({"aboutCredits": "empty"}));
    d.menu("app.about");
    collect(&mut d, "About FilmCraft", seen);
    d.click("about.tab.contributors");
    collect(&mut d, "About FilmCraft, Contributors", seen);
}

/// Windows about the file behind a clip: Link Media with its question about Script marks, and those that replace a
/// file or let it go.
fn files(seen: &mut Buttons) {
    let root = super::media_ui::tmp_dir("explain-files");
    let path = super::media_ui::moved_project(&root);
    let mut session = filmcraft_engine::Session::default();
    session.execute("file.open", json!({"path": path})).unwrap();
    let item = session.project.items.values().find(|item| item.name == "Harbour.mov").expect("Harbour.mov").id;
    let script = session.execute("script.importText", json!({"name": "Script", "text": "a line"})).unwrap()["item"].as_u64().unwrap();
    let line = session.project.item(filmcraft_project::ItemId(script)).unwrap().as_script().unwrap().lines[0].id.0;
    let take = session.execute("script.addTake", json!({"item": script, "source": item.0, "startLine": line, "endLine": line})).unwrap()["take"].clone();
    session.execute("script.addMark", json!({"item": script, "take": take, "line": line, "sourceTime": 0})).unwrap();
    let replacement = root.join("Other.mov");
    super::media_ui::make_movie(&replacement, filmcraft_media::DemoScene::Dunes, 640, 360, 24);
    let replacement = replacement.to_string_lossy().into_owned();
    let mut d = Driver::open(session, builder());
    d.frames(6);
    collect(&mut d, "Link Media", seen);
    let ctx = d.harness.ctx.clone();
    let params = json!({"item": item.0, "force": true, "relinkOthers": false});
    filmcraft_ui_egui::panels::media_dialogs::locate_answered(&ctx, params, replacement.clone()).unwrap();
    d.frames(4);
    collect(&mut d, "the question about Script marks", seen);

    let mut session = filmcraft_engine::Session::default();
    let item = session.execute("file.import", json!({"paths": [replacement]})).unwrap()["items"][0].clone();
    let mut d = Driver::open(session, builder());
    for command in ["media.makeOffline", "media.createProxies", "media.replaceFromFolder", "clip.updateMetadata"] {
        d.exec("project.select", json!({"items": [item]}));
        d.menu(command);
        collect(&mut d, command, seen);
        d.ok("ui.key", json!({"key": "Escape"}));
        d.frames(3);
    }
    drop(d);
    let _ = std::fs::remove_dir_all(&root);
}

/// The unsaved work of a session that crashed, offered at the next start.
fn a_crash(seen: &mut Buttons) {
    let data = tempfile::tempdir().unwrap();
    super::dialog_buttons_ui::crash_in(data.path());
    let mut d = Driver::open(super::dialog_buttons_ui::launch_in(data.path()), builder());
    collect(&mut d, "the unsaved work of a crash", seen);
}

/// What a state of the app shows by itself: the speech model's download, a caught error, the fallback graphics.
fn notices(seen: &mut Buttons) {
    let mut d = filled();
    offer_speech_model(&mut d);
    collect(&mut d, "the speech model's download", seen);
    d.ok("ui.set", json!({"graphicsNotice": {}}));
    collect(&mut d, "the graphics notice", seen);
    d.app().ui_error = Some("a panel failed".into());
    collect(&mut d, "the error window", seen);

    let mut d = filled();
    d.ok("ui.set", json!({"failedLink": {"url": "https://example.com", "error": "no browser"}}));
    collect(&mut d, "a link that did not open", seen);
    let mut d = filled();
    d.exec("window.panel.Events", json!({}));
    d.exec("window.panel.Progress", json!({}));
    d.ok("ui.debug.job", json!({"id": 9002, "kind": "export"}));
    collect(&mut d, "the Events and Progress panels", seen);
}

/// Controls that something else on the screen switches off: a transition's settings, a plug-in, the sound choices of an
/// AAF export, and the export settings while an export runs.
fn switched_off(seen: &mut Buttons) {
    use filmcraft_project::{EffectKind, vtransition::find_transition};
    for (effect, params) in [("plateau_wipe", json!({"style": 1, "blur_enabled": false})), ("radial_wipe", json!({"style": 1, "roundness": 100}))] {
        let mut session = demo_session();
        let sequence = std::sync::Arc::make_mut(&mut session.project).sequence_mut(session.state.active_sequence.unwrap()).unwrap();
        let mut transitions = sequence.video_tracks.iter_mut().flat_map(|track| &mut track.transitions);
        let transition = transitions.find(|t| t.from.is_some() && t.to.is_some()).expect("a transition in the demo");
        transition.effect = find_transition(effect, EffectKind::VideoTransition).unwrap().instance();
        let id = transition.id.0;
        let mut d = Driver::open(session, builder().with_size(egui::vec2(2200.0, 1400.0)));
        d.exec("sequence.setTransition", json!({"transition": id, "params": params}));
        d.click(&format!("timeline.transition.{id}"));
        collect(&mut d, &format!("the settings of {effect}"), seen);
    }

    let data = tempfile::tempdir().unwrap();
    filmcraft_engine::plugins::Plugins::seed(data.path());
    let mut session = demo_session();
    session.plugins.set_dir(data.path());
    let mut d = Driver::open(session, builder());
    d.menu("window.panel.Plugins");
    d.exec("plugins.setEnabled", json!({"plugin": "filmcraft.fade-in-out", "enabled": false}));
    collect(&mut d, "a plug-in that is switched off", seen);

    let mut d = filled();
    d.menu("file.exportAaf");
    d.click("aafExport.audio.linked");
    collect(&mut d, "an AAF export with linked sound", seen);

    let mut d = filled();
    d.ok("ui.set", json!({"mode": "export"}));
    d.ok("ui.debug.job", json!({"id": 9001, "kind": "export"}));
    collect(&mut d, "the Export page while an export runs", seen);
}

/// The window that tells what an update check found, without asking the network.
fn updates(seen: &mut Buttons) {
    for status in ["upToDate", "ready"] {
        let mut d = filled();
        d.ok("ui.set", json!({"updater": {"status": status}}));
        collect(&mut d, &format!("the update window, {status}"), seen);
    }
}

/// A file of the demo with picture and sound.
fn movie(d: &mut Driver) -> u64 {
    let items = &d.app().session.project.items;
    items.values().find(|item| item.as_media().is_some() && item.has_video() && item.has_audio()).expect("a movie in the demo").id.0
}

/// Every panel, workspace, page and window that opens from the menus. Returns the commands that opened nothing.
fn screens(seen: &mut Buttons) -> BTreeSet<String> {
    let mut d = filled();
    collect(&mut d, "start", seen);
    for panel in filmcraft_ui_egui::dock::PanelKind::ALL {
        let name = panel.context_name().replace(' ', "");
        d.ok("ui.panel.show", json!({"panel": name}));
        collect(&mut d, &format!("panel {name}"), seen);
    }
    let menu = d.ok("ui.menu.list", json!({}));
    let mut dialogs = BTreeSet::new();
    dialog_commands(&menu, &mut dialogs);
    for workspace in filmcraft_ui_egui::dock::WORKSPACES {
        d.menu(&format!("window.workspace.{}", filmcraft_ui_egui::dock::slug(workspace)));
        collect(&mut d, &format!("workspace {workspace}"), seen);
    }
    for mode in ["home", "import", "export"] {
        let mut d = filled();
        d.ok("ui.set", json!({"mode": mode}));
        collect(&mut d, &format!("mode {mode}"), seen);
    }
    let mut not_opened = BTreeSet::new();
    let mut d = filled();
    for command in dialogs {
        // Reveal Log Files opens no window of the app: it would show the log in the file manager of whoever runs the test.
        // Check for Updates would ask the network: `updates` shows its window with a status of its own.
        if command.contains("quit") || command.contains("exit") || ["help.revealLogFiles", "app.checkForUpdates"].contains(&command.as_str()) {
            continue;
        }
        if command == "transcript.generate" && speech_available() {
            continue;
        }
        let opened = |d: &mut Driver| d.call("ui.menu.invoke", json!({"id": command, "params": {}}))["ok"] == json!(true);
        if !opened(&mut d) {
            // some act on a file of the Project panel, not on a clip of the sequence
            d = filled();
            let movie = movie(&mut d);
            d.exec("project.select", json!({"items": [movie]}));
            d.ok("ui.panel.show", json!({"panel": "Project"}));
            if !opened(&mut d) {
                not_opened.insert(command);
                d = filled();
                continue;
            }
        }
        collect(&mut d, &command, seen);
        d.call("ui.key", json!({"key": "Escape"}));
        d.call("ui.key", json!({"key": "Escape"}));
        // a window that Escape does not close would hide the next one
        if dialog_open(&mut d) {
            d = filled();
        }
    }
    not_opened
}

#[test]
fn every_button_has_an_explanation() {
    let mut seen = Buttons::new();
    let not_opened = screens(&mut seen);
    for scene in [a_title, a_sound_clip, captions, a_voice_over, cameras, questions, updates, a_marker] {
        scene(&mut seen);
    }
    // the windows that open from a panel, a right-click or a state of the app, not from the menu
    for scene in [
        keyboard_shortcuts,
        color_grading,
        sequence_tabs,
        colors,
        saved_versions,
        presets_and_templates,
        special_clips,
        forms,
        lists_with_switches,
        about,
        files,
        a_crash,
        notices,
        switched_off,
    ] {
        scene(&mut seen);
    }

    let missing: Vec<String> = seen
        .iter()
        .filter(|(key, button)| !exempt(key, &button.name) && explain::text(Some(key), None, button.enabled).is_none())
        .map(|(key, button)| format!("{key} | {} | {}", button.name, button.screen))
        .collect();
    assert!(missing.is_empty(), "{} of {} buttons have no explanation (key | name | where):\n{}", missing.len(), seen.len(), missing.join("\n"));
    let greyed_out: Vec<&String> = seen
        .iter()
        .filter(|(key, button)| !button.enabled && (DESTRUCTIVE.contains(&key.as_str()) || !exempt(key, &button.name)))
        .filter(|(key, _)| !NEVER_USABLE.contains(&key.as_str()))
        .filter(|(key, _)| explain::text(Some(key), None, false) == explain::text(Some(key), None, true))
        .map(|(key, _)| key)
        .collect();
    assert!(greyed_out.is_empty(), "greyed out, and they do not say what they need: {greyed_out:?}");
    let silent: Vec<_> = DESTRUCTIVE.iter().filter(|key| explain::text(Some(key), None, true).is_none()).collect();
    assert!(silent.is_empty(), "these remove or replace something and do not say so: {silent:?}");
    let unseen: Vec<_> = UNSEEN.iter().filter(|(key, _)| explain::text(Some(key), None, true).is_none()).collect();
    assert!(unseen.is_empty(), "in windows this test does not open, and without an explanation: {unseen:?}");
    let waiting = || UNSEEN.iter().filter(|(_, waits)| *waits).map(|(key, _)| *key).chain(NEEDS.iter().copied());
    let vague: Vec<_> = waiting().filter(|key| explain::text(Some(key), None, false) == explain::text(Some(key), None, true)).collect();
    assert!(vague.is_empty(), "these can be greyed out and do not say what they need: {vague:?}");
    let unreached: Vec<_> = REACHED.iter().filter(|key| !seen.contains_key(**key)).collect();
    assert!(unreached.is_empty(), "never on a screen of this test: {unreached:?}");
    let usable: Vec<_> = GREYED_OUT.iter().filter(|key| seen.get(**key).is_none_or(|button| button.enabled)).collect();
    assert!(usable.is_empty(), "never greyed out on a screen of this test: {usable:?}");
    let expected: BTreeSet<String> =
        NOT_OPENED.iter().filter(|command| !(speech_available() && SPEECH.contains(command))).map(|command| (*command).to_owned()).collect();
    assert_eq!(not_opened, expected, "the windows this test does not open");
    let listed = DESTRUCTIVE.iter().copied().chain(UNSEEN.iter().map(|(key, _)| *key)).chain(NEEDS.iter().copied());
    for key in seen.keys().map(String::as_str).chain(listed) {
        for enabled in [true, false] {
            let chars = explain::text(Some(key), None, enabled).map_or(0, |text| text.chars().count());
            assert!(chars <= explain::MAX_CHARS, "{key}: {chars} characters");
        }
    }
}
