//! Buttons explain themselves after a longer rest (`explain/`): every button of the app has a text, and the Settings
//! switch and delay work. Time passes on the harness's clock only.

use std::collections::{BTreeMap, BTreeSet};

use crate::support::{Drive, Launch, allow_host_error_text, builder, demo_session, driver, in_browser_dir};
use craft::ui::runtime::access::Role;
use filmcraft_ui_egui::explain;
use serde_json::{Value, json};

driver!(Driver; const CLICK_SETTLE: usize = 3;);

const LOCK: &str = "timeline.track.V1.locked";
/// A button with a name box of its own.
const SNAP: &str = "timeline.toggle.snap";

/// The roles of what a click or a drag acts on.
const BUTTONS: [Role; 7] = [Role::BUTTON, Role::CHECK_BOX, Role::RADIO_BUTTON, Role::SWITCH, Role::COMBO_BOX, Role::SLIDER, Role::SPIN_BUTTON];

/// Names that need no explanation: they only answer or leave a dialog.
const PLAIN_NAMES: [&str; 3] = ["OK", "Cancel", "Close"];

/// Keys that need no explanation, each with the reason: the key's start, its end, and why.
const EXEMPT: &[(&str, &str, &str)] = &[
    ("timeline.transition.", "", "a single effect on the Timeline"),
    ("timeline.caption.", "", "a single caption on the Timeline"),
    ("timeline.tab.", ".close", "Close"),
    ("script.tab.", ".close", "Close"),
    ("effectControls.clipBar.clip.", "", "a single clip, on the bar over the Effect Controls lanes"),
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

/// The button-like nodes of the window, by key; a button with no key is kept under its name.
fn collect(d: &mut Driver, screen: &str, seen: &mut BTreeMap<String, Seen>) {
    d.frames(3);
    let Some(tree) = craft::ui::runtime::windows::WindowHost::of(&d.harness.ctx).access_tree_view(egui::ViewportId::ROOT) else { return };
    for node in tree.keys() {
        if !tree.role_of(node).is_some_and(|role| BUTTONS.contains(&role)) {
            continue;
        }
        let name = tree.name_of(node).unwrap_or_default().to_owned();
        // the arrow of a drop-down is the drop-down itself: the box over it says what the drop-down's key explains
        let owner = tree.parent_of_key(node).filter(|up| tree.role_of(*up) == Some(Role::COMBO_BOX));
        let key = tree.key_of(node).or_else(|| owner.and_then(|up| tree.key_of(up))).map(str::to_owned);
        let id = key.clone().unwrap_or_else(|| format!("(no key) {name}"));
        let enabled = !tree.is_disabled_key(node);
        seen.entry(id).and_modify(|button| button.enabled &= enabled).or_insert_with(|| Seen { screen: screen.to_owned(), name, enabled });
    }
}

/// Buttons of the update window, by name: craft-libs draws them with no key and no command, so the app has nothing to
/// look an explanation up with and they show none.
const NO_KEY_YET: &[&str] = &["(no key) Check Again", "(no key) Restart to Update"];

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
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("explain-browser");
    std::fs::create_dir_all(&folder).unwrap();
    let session = in_browser_dir(demo_session(), &folder);
    let mut d = Driver::open(session, builder().with_size(egui::vec2(2200.0, 1400.0)));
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

/// Commands that open no window from the menu over the demo: they ask where to save a file, or need what the demo has
/// not, such as a transcript, a copied clip or saved guides. [`questions`] opens two of them, `edit.pasteAttributes` and
/// `view.guideTemplates.save`; the windows of the others are not looked at here. A command that starts to open must
/// leave this list, and a new one that does not open must be looked at.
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

/// Buttons that remove, replace or overwrite. They need an explanation even when they read OK, which [`PLAIN_NAMES`]
/// lets pass.
const DESTRUCTIVE: &[&str] = &[
    "backupCleanup.ok",
    "clipMismatch.ok",
    "deleteTracks.ok",
    "editMetadata.ok",
    "effects.deletePreset.ok",
    "exportFrame.replace.ok",
    "graphics.deleteLayer",
    "guides.manage.apply",
    "guides.manage.delete",
    "guides.save.ok",
    "history.deleteRedoable.ok",
    "makeOffline.ok",
    "pasteAttributes.ok",
    "removeAttributes.ok",
    "replaceFromFolder.ok",
    "saveTemplate.ok",
    "script.rebind.confirm",
    "voiceover.discard",
    "workspaces.save.ok",
];

/// A button of each area. Without them the test would pass on screens it never reached.
const REACHED: &[&str] = &[
    "(no key) Check Again",
    "(no key) Restart to Update",
    "clipMismatch.alternate",
    "clipMismatch.ok",
    "editCameras.enabled.0",
    "effectControls.motion.scale",
    "effectControls.volume.level",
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
    "guides.save.ok",
    "history.deleteRedoable.ok",
    "home.link.discord",
    "lumetri.param.exposure",
    "pasteAttributes.ok",
    "program.transport.markers.markIn",
    "script.new",
    "script.rebind.confirm",
    "settings.general.toolTipWait",
    "text.captions.style.size",
    "text.transcript.generate",
    "timeline.track.V1.locked",
    "tools.Selection",
    "tts.save",
    "voiceover.countdown",
    "voiceover.discard",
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
    for scene in [a_title, a_sound_clip, captions, a_voice_over, cameras, questions, updates] {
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
        .filter(|(key, button)| !button.enabled && !exempt(key, &button.name) && !NEVER_USABLE.contains(&key.as_str()))
        .filter(|(key, _)| explain::text(Some(key), None, false) == explain::text(Some(key), None, true))
        .map(|(key, _)| key)
        .collect();
    assert!(greyed_out.is_empty(), "greyed out, and they do not say what they need: {greyed_out:?}");
    let silent: Vec<_> = DESTRUCTIVE.iter().filter(|key| explain::text(Some(key), None, true).is_none()).collect();
    assert!(silent.is_empty(), "these remove or replace something and do not say so: {silent:?}");
    let unreached: Vec<_> = REACHED.iter().filter(|key| !seen.contains_key(**key)).collect();
    assert!(unreached.is_empty(), "never on a screen of this test: {unreached:?}");
    let expected: BTreeSet<String> = NOT_OPENED.iter().map(|command| (*command).to_owned()).collect();
    assert_eq!(not_opened, expected, "the windows this test does not open");
    for key in seen.keys() {
        for enabled in [true, false] {
            let chars = explain::text(Some(key), None, enabled).map_or(0, |text| text.chars().count());
            assert!(chars <= explain::MAX_CHARS, "{key}: {chars} characters");
        }
    }
}
