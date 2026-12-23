//! Buttons explain themselves after a longer rest (`explain/`): every button of the app has a text, and the Settings
//! switch and delay work. Time passes on the harness's clock only.

use std::collections::{BTreeMap, BTreeSet};

use crate::support::{Drive, Launch, allow_host_error_text, builder, demo_session, driver, in_browser_dir};
use craft::ui::runtime::access::Role;
use filmcraft_ui_egui::explain;
use serde_json::{Value, json};

driver!(Driver; const CLICK_SETTLE: usize = 3;);

const LOCK: &str = "timeline.track.V1.locked";

/// The roles of what a click or a drag acts on.
const BUTTONS: [Role; 7] = [Role::BUTTON, Role::CHECK_BOX, Role::RADIO_BUTTON, Role::SWITCH, Role::COMBO_BOX, Role::SLIDER, Role::SPIN_BUTTON];

/// Names that need no explanation: they only answer or leave a dialog.
const PLAIN_NAMES: [&str; 3] = ["OK", "Cancel", "Close"];

/// Keys that need no explanation, each with the reason: the key's start, its end, and why.
const EXEMPT: &[(&str, &str, &str)] = &[
    ("timeline.transition.", "", "a single effect on the Timeline"),
    ("timeline.tab.", ".close", "Close"),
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

    // the switch turns the explanations off and leaves the names
    for off in ["general.showRichToolTips", "general.showToolTips"] {
        d.exec("prefs.set", json!({"key": off, "value": false}));
        d.frames(2);
        rest_on(&mut d, LOCK);
        d.frames(30);
        assert!(!box_text(&mut d).is_some_and(|text| text.contains(&what)), "{off} off");
        d.exec("prefs.set", json!({"key": off, "value": true}));
    }
}

fn dialog_open(d: &mut Driver) -> bool {
    d.frames(2);
    let tree = craft::ui::runtime::windows::WindowHost::of(&d.harness.ctx).access_tree_view(egui::ViewportId::ROOT);
    tree.is_some_and(|tree| tree.keys().into_iter().any(|key| tree.role_of(key) == Some(Role::DIALOG)))
}

/// One button seen on a screen.
struct Seen {
    screen: String,
    name: String,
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
        seen.entry(id).or_insert_with(|| Seen { screen: screen.to_owned(), name, enabled: !tree.is_disabled_key(node) });
    }
}

fn exempt(key: &str, name: &str) -> bool {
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
        for effect in ["crop", "gaussian_blur", "lumetri_color"] {
            d.call("engine.execute", json!({"command": "effects.apply", "params": {"clips": [clip], "effect": effect}}));
        }
        d.call("engine.execute", json!({"command": "timeline.select", "params": {"clips": [clip]}}));
    }
    d
}

#[test]
fn every_button_has_an_explanation() {
    let mut seen = BTreeMap::new();
    let mut d = filled();
    collect(&mut d, "start", &mut seen);
    for panel in filmcraft_ui_egui::dock::PanelKind::ALL {
        let name = panel.context_name().replace(' ', "");
        if d.call("ui.panel.show", json!({"panel": name}))["ok"] == json!(true) {
            collect(&mut d, &format!("panel {name}"), &mut seen);
        } else {
            eprintln!("not opened: panel {name}");
        }
    }
    let menu = d.ok("ui.menu.list", json!({}));
    let mut dialogs = BTreeSet::new();
    dialog_commands(&menu, &mut dialogs);
    for workspace in ["editing", "assembly", "color", "effects", "audio", "captionsGraphics", "review", "libraries", "linedscript", "multicam"] {
        if d.call("ui.menu.invoke", json!({"id": format!("window.workspace.{workspace}"), "params": {}}))["ok"] == json!(true) {
            collect(&mut d, &format!("workspace {workspace}"), &mut seen);
        }
    }
    for mode in ["home", "import", "export"] {
        let mut d = filled();
        if d.call("ui.set", json!({"mode": mode}))["ok"] == json!(true) {
            collect(&mut d, &format!("mode {mode}"), &mut seen);
        }
    }
    let mut d = filled();
    for command in dialogs {
        if command.contains("quit") || command.contains("exit") {
            continue;
        }
        if d.call("ui.menu.invoke", json!({"id": command, "params": {}}))["ok"] != json!(true) {
            eprintln!("not opened: {command}");
            continue;
        }
        collect(&mut d, &command, &mut seen);
        d.call("ui.key", json!({"key": "Escape"}));
        d.call("ui.key", json!({"key": "Escape"}));
        // a window that Escape does not close would hide the next one
        if dialog_open(&mut d) {
            d = filled();
        }
    }

    let missing: Vec<String> = seen
        .iter()
        .filter(|(key, button)| !exempt(key, &button.name) && explain::text(Some(key), None, button.enabled).is_none())
        .map(|(key, button)| format!("{key} | {} | {}", button.name, button.screen))
        .collect();
    assert!(missing.is_empty(), "{} of {} buttons have no explanation (key | name | where):\n{}", missing.len(), seen.len(), missing.join("\n"));
    for key in seen.keys() {
        for enabled in [true, false] {
            let chars = explain::text(Some(key), None, enabled).map_or(0, |text| text.chars().count());
            assert!(chars <= explain::MAX_CHARS, "{key}: {chars} characters");
        }
    }
}
