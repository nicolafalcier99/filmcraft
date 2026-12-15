//! Plug-ins panel: the data-only plug-ins of the `Plug-ins` folder, each with its controls and
//! its button. The controls are drawn from the plug-in's manifest; every change and every press
//! is a `plugins.*` command, so the panel, the CLI and the control channel share one path.
//!
//! A value is stored with `plugins.setValues` when its edit ends (a slider let go, a text or
//! number field left or confirmed with Enter), not at every step of it: storing writes the file
//! of remembered values. Until then the control shows the value being edited itself. A press
//! runs `plugins.run`: one undo step, and what it said stays under the button until the next
//! press, a Reset or a Reload.
//!
//! Automation ids: `plugins.search`, `plugins.reload`, `plugins.openFolder`, and per plug-in
//! `plugins.<id>` (its section), `plugins.<id>.enabled`, `plugins.<id>.reset` and
//! `plugins.<id>.<control id>`.

use std::collections::{BTreeMap, BTreeSet};

use craft::behavior::EditPolicy;
use craft::color_ui::ui::{ColorPopover, PickedColor};
use craft::theme::variant::Tone;
use craft::theme::{ControlSize, Variant};
use craft::ui::buttons::Button;
use craft::ui::choice::{Checkbox, Switch};
use craft::ui::contract::{Bind, Entry, FieldLayout, Gap, LabelKind, Props as _, Show as _, ShowContainer as _, SideLabel, Sizing};
use craft::ui::display::{Elide, Shade, Text};
use craft::ui::form::{Field, SliderField, SliderFieldLayout};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::notices::{Notice, NoticeLayout};
use craft::ui::pickers::Select;
use craft::ui::runtime::open::{OpenRequest, request_open};
use craft::ui::sections::{Panel, Section};
use craft::ui::style::TypeRole;
use craft::ui::text::{NumberField, TextField};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::FilmcraftApp;

/// What the panel keeps besides the engine's list (UI state, serde so agents can read it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PluginsUi {
    pub search: String,
    /// The plug-ins whose section is closed (by id; one that cannot load by its folder).
    pub closed: BTreeSet<String>,
    /// What the last press of each plug-in's button said, by plug-in id.
    #[serde(skip_deserializing)]
    pub results: BTreeMap<String, RunResult>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RunResult {
    pub ok: bool,
    pub message: String,
}

enum Act {
    Reload,
    OpenFolder,
    Enable(String, bool),
    Set(String, String, Value),
    Reset(String),
    Run(String, String),
}

/// Show the plug-ins in the panel's available room.
pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    // the engine's list as it keeps it: built once, until something in it changes
    let list = app.session.plugins.list();
    let folder = list["folder"].as_str();
    let plugins: &[Value] = list["plugins"].as_array().map_or(&[], Vec::as_slice);
    let needle = app.ui.plugins.search.trim().to_lowercase();
    let shown: Vec<&Value> = plugins
        .iter()
        .filter(|p| needle.is_empty() || ["name", "description", "folder"].iter().any(|k| p[*k].as_str().is_some_and(|t| t.to_lowercase().contains(&needle))))
        .collect();
    let mut acts = Vec::new();
    let state = &mut app.ui.plugins;
    Panel::new(tl!("Plug-ins")).show(ui, |ui, _| {
        Stack::new().gap(Gap::Section).show(ui, |ui, _| {
            // the search field on its own line and the two buttons under it: nothing is cut in a narrow panel
            TextField::new(tl!("Search plug-ins"), Bind::bound(&mut state.search))
                .sizing(Sizing::FillWidth)
                .placeholder(tl!("Search plug-ins"))
                .automation_key("plugins.search")
                .show(ui);
            Row::new().fill_width().show(ui, |ui, _| {
                if Button::new(tl!("Reload")).sizing(Sizing::FillWidth).automation_key("plugins.reload").show(ui).clicked() {
                    acts.push(Act::Reload);
                }
                if Button::new(tl!("Open Folder")).enabled(folder.is_some()).sizing(Sizing::FillWidth).automation_key("plugins.openFolder").show(ui).clicked() {
                    acts.push(Act::OpenFolder);
                }
            });
            if list["truncated"] == json!(true) {
                Notice::new(Tone::Warn, tlf!("Only the first {n} plug-ins are shown.", n = list["limit"].as_u64().unwrap_or_default()))
                    .layout(NoticeLayout::Inline)
                    .show(ui);
            }
            match folder {
                None => {
                    Notice::new(Tone::Neutral, tl!("Plug-ins need FilmCraft's data folder, and this session has none.")).layout(NoticeLayout::Inline).show(ui);
                }
                // the folder is there and was not read (it is a link, or cannot be opened): putting a plug-in into it
                // would change nothing, so the reason stands in place of that advice
                Some(path) if list["folderError"].is_string() => {
                    Notice::new(Tone::Bad, tl!("The Plug-ins folder cannot be used"))
                        .layout(NoticeLayout::Inline)
                        .lines([list["folderError"].as_str().unwrap_or_default().to_string()])
                        .show(ui);
                    Text::new(path.to_string()).shade(Shade::Muted).elide(Elide::Path).sizing(Sizing::FillWidth).show(ui);
                }
                Some(path) if plugins.is_empty() => {
                    Notice::new(Tone::Neutral, tl!("No plug-ins yet")).layout(NoticeLayout::Inline).show(ui);
                    Text::new(tlf!(
                        "A plug-in is a folder with a {file} file in it. Put it into the folder below, then press Reload.",
                        file = filmcraft_engine::plugins::MANIFEST_FILE
                    ))
                    .sizing(Sizing::FillWidth)
                    .show(ui);
                    // one line that drops leading folders when the panel is narrow; the whole path is its tooltip and name
                    Text::new(path.to_string()).shade(Shade::Muted).elide(Elide::Path).sizing(Sizing::FillWidth).show(ui);
                }
                Some(_) if shown.is_empty() => {
                    Notice::new(Tone::Neutral, tlf!("No plug-in matches “{text}”.", text = state.search.trim())).layout(NoticeLayout::Inline).show(ui);
                }
                Some(_) => {}
            }
            for plugin in &shown {
                section(ui, state, plugin, &mut acts);
            }
        });
    });
    apply(app, ui.ctx(), folder, acts);
}

/// One plug-in: its name over a switch, then its description, controls and what the last press said.
fn section(ui: &mut egui::Ui, state: &mut PluginsUi, plugin: &Value, acts: &mut Vec<Act>) {
    let name = plugin["name"].as_str().unwrap_or_default().to_string();
    let Some(id) = plugin["id"].as_str() else {
        // a plug-in that cannot load: its folder and the reason, so the others stay usable
        let folder = plugin["folder"].as_str().unwrap_or_default();
        let mut open = !state.closed.contains(folder);
        Section::new(name).open(Bind::bound(&mut open)).automation_key(format!("plugins.broken.{folder}")).show(ui, |ui, _| {
            Notice::new(Tone::Bad, tl!("This plug-in cannot be loaded"))
                .layout(NoticeLayout::Inline)
                .lines([plugin["error"].as_str().unwrap_or_default().to_string()])
                .show(ui);
        });
        remember_open(state, folder, open);
        return;
    };
    let enabled = plugin["enabled"] == json!(true);
    let key = format!("plugins.{id}");
    let mut open = !state.closed.contains(id);
    let acts = std::cell::RefCell::new(acts);
    let switch_name = name.clone();
    let reset_name = name.clone();
    Section::new(name)
        .open(Bind::bound(&mut open))
        .automation_key(key.clone())
        .controls(|ui, _| {
            // the section's heading is the switch's visible label: the switch is named without showing it twice
            let shown = Field::new(tlf!("{plugin} on", plugin = switch_name))
                .side(SideLabel::new().kind(LabelKind::Hidden))
                .sizing(Sizing::Content)
                .show(ui, |ui, _| Switch::new(Bind::given(enabled)).automation_key(format!("{key}.enabled")).show(ui).value().copied());
            if let Some(on) = shown.inner.flatten() {
                acts.borrow_mut().push(Act::Enable(id.to_string(), on));
            }
        })
        .show(ui, |ui, _| {
            Stack::new().fill_width().show(ui, |ui, _| {
                if let Some(text) = plugin["description"].as_str().filter(|t| !t.is_empty()) {
                    // a notice, not a text: a text is never narrower than its widest word, so a manifest's long word would
                    // be cut in a narrow panel; a notice breaks inside it
                    Notice::new(Tone::Neutral, text.to_string()).layout(NoticeLayout::Inline).show(ui);
                }
                if !enabled {
                    Text::new(tl!("Turned off")).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
                }
                for c in plugin["controls"].as_array().into_iter().flatten() {
                    if let Some(act) = control_ui(ui, id, c, &c["value"], enabled) {
                        acts.borrow_mut().push(act);
                    }
                }
                if let Some(said) = state.results.get(id) {
                    Notice::new(if said.ok { Tone::Good } else { Tone::Bad }, said.message.clone()).layout(NoticeLayout::Inline).show(ui);
                }
                if plugin["controls"].as_array().is_some_and(|c| c.iter().any(|c| !c["value"].is_null())) {
                    Row::new().fill_width().show(ui, |ui, _| {
                        // two plug-ins show two Reset buttons: the description says whose settings this one puts back
                        let whose = tlf!("Puts the settings of {plugin} back to their first values", plugin = reset_name);
                        if Button::new(tl!("Reset"))
                            .size(ControlSize::Sm)
                            .enabled(enabled)
                            .description(whose)
                            .automation_key(format!("{key}.reset"))
                            .show(ui)
                            .clicked()
                        {
                            acts.borrow_mut().push(Act::Reset(id.to_string()));
                        }
                    });
                }
            });
        });
    remember_open(state, id, open);
}

fn remember_open(state: &mut PluginsUi, key: &str, open: bool) {
    if open {
        state.closed.remove(key);
    } else {
        state.closed.insert(key.to_string());
    }
}

/// One control of a manifest, drawn with the shared widget of its type; the change it made, if any. A slider, a
/// number and a text are given their stored value and report the value an edit ended on: while it is edited the
/// widget shows the value itself.
fn control_ui(ui: &mut egui::Ui, plugin: &str, c: &Value, value: &Value, enabled: bool) -> Option<Act> {
    let id = c["id"].as_str()?;
    let label = c["label"].as_str().unwrap_or_default().to_string();
    let key = format!("plugins.{plugin}.{id}");
    let set = |v: Value| Some(Act::Set(plugin.to_string(), id.to_string(), v));
    let above = |ui: &mut egui::Ui, body: &mut dyn FnMut(&mut egui::Ui)| {
        Field::new(label.clone()).layout(FieldLayout::Above).show(ui, |ui, _| body(ui));
    };
    let range = c["min"].as_f64().unwrap_or(0.0)..=c["max"].as_f64().unwrap_or(1.0);
    let step = c["step"].as_f64().filter(|s| *s > 0.0);
    match c["type"].as_str()? {
        "button" => {
            let action = c["action"].as_str()?.to_string();
            Button::new(label.clone())
                .variant(Variant::PRIMARY)
                .enabled(enabled)
                .sizing(Sizing::FillWidth)
                .automation_key(key)
                .show(ui)
                .clicked()
                .then(|| Act::Run(plugin.to_string(), action))
        }
        "checkbox" => {
            let mut on = value.as_bool().unwrap_or(false);
            let was = on;
            Checkbox::new(Bind::bound(&mut on)).label(label.clone()).enabled(enabled).automation_key(key).show(ui);
            (on != was).then(|| set(json!(on))).flatten()
        }
        "slider" => {
            let was = value.as_f64().unwrap_or(*range.start());
            let mut ended = None;
            above(ui, &mut |ui| {
                let mut field = SliderField::new(label.clone(), Bind::given(was), range.clone())
                    .select_on_focus()
                    .layout(SliderFieldLayout::Inline)
                    .enabled(enabled)
                    .automation_key(key.clone());
                if let Some(step) = step {
                    field = field.step(step);
                }
                ended = field.show(ui).edit.events.committed().copied();
            });
            ended.filter(|v| *v != was).and_then(|v| set(json!(v)))
        }
        "number" => {
            let was = value.as_f64();
            let mut ended = None;
            above(ui, &mut |ui| {
                let mut field = NumberField::new(label.clone(), Bind::given(was))
                    .select_on_focus()
                    .range(range.clone())
                    .enabled(enabled)
                    .sizing(Sizing::FillWidth)
                    .automation_key(key.clone());
                if let Some(step) = step {
                    field = field.step(step).whole_only(step.fract() == 0.0 && range.start().fract() == 0.0);
                }
                ended = field.show(ui).edit.events.committed().copied();
            });
            // an emptied field keeps the stored number
            ended.flatten().filter(|v| Some(*v) != was).and_then(|v| set(json!(v)))
        }
        "dropdown" => {
            let entries: Vec<Entry<String>> =
                c["options"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|o| Entry::new(o.to_string(), o.to_string())).collect();
            let mut picked = value.as_str().unwrap_or_default().to_string();
            let was = picked.clone();
            above(ui, &mut |ui| {
                Select::new(label.clone(), Bind::bound(&mut picked), &entries).enabled(enabled).sizing(Sizing::FillWidth).automation_key(key.clone()).show(ui);
            });
            (picked != was).then(|| set(json!(picked))).flatten()
        }
        "text" => {
            let was = value.as_str().unwrap_or_default();
            let mut ended = None;
            above(ui, &mut |ui| {
                // Enter stores the text, as leaving the field does
                let out = TextField::new(label.clone(), Bind::given(was.to_string()).policy(EditPolicy::OnCommit))
                    .submits()
                    .limit(filmcraft_engine::plugins::manifest::MAX_TEXT)
                    .enabled(enabled)
                    .sizing(Sizing::FillWidth)
                    .automation_key(key.clone())
                    .show(ui);
                ended = out.events.committed().cloned();
            });
            ended.filter(|text| text != was).and_then(|text| set(json!(text)))
        }
        "color" => {
            let [r, g, b] = hex(value.as_str().unwrap_or_default());
            let shown = PickedColor::rgb(craft::theme::Srgba::rgb(f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0));
            let mut picked = None;
            above(ui, &mut |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    let picker_key = format!("{key}.picker");
                    let out = ColorPopover::new(label.clone(), Bind::given(shown))
                        .automation_key(key.clone())
                        .picker(move |p| p.automation_key(picker_key.clone()))
                        .show(ui);
                    if let Some(after) = out.events.committed() {
                        let [r, g, b, _] = after.color.to_rgba().0;
                        picked = Some(format!("#{r:02x}{g:02x}{b:02x}"));
                    }
                });
            });
            picked.and_then(|color| set(json!(color)))
        }
        _ => None,
    }
}

/// `#rrggbb` as bytes; white for anything else.
fn hex(text: &str) -> [u8; 3] {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6 && d.is_ascii());
    let byte = |n: usize| digits.and_then(|d| u8::from_str_radix(&d[n..n + 2], 16).ok()).unwrap_or(255);
    [byte(0), byte(2), byte(4)]
}

fn apply(app: &mut FilmcraftApp, ctx: &egui::Context, folder: Option<&str>, acts: Vec<Act>) {
    let mut presses = Vec::new();
    for act in acts {
        match act {
            Act::Set(plugin, control, value) => {
                if let Err(e) = app.session.execute("plugins.setValues", json!({"plugin": plugin, "values": {control: value}})) {
                    said(app, &plugin, false, e.to_string());
                }
            }
            Act::Run(plugin, action) => presses.push((plugin, action)),
            Act::Reload => match app.session.execute("plugins.reload", json!({})) {
                Ok(_) => {
                    // what a press of the plug-ins as they were said is not about the ones just read
                    app.ui.plugins.results.clear();
                    app.ui.status = tl!("Plug-ins reloaded").to_string();
                }
                Err(e) => app.ui.status = e.to_string(),
            },
            Act::OpenFolder => {
                // the Plug-ins folder, or the data folder it belongs in when it was removed
                let path = folder.map(std::path::PathBuf::from).map(|p| if p.is_dir() { p } else { p.parent().map(std::path::Path::to_path_buf).unwrap_or(p) });
                if let Some(path) = path {
                    request_open(ctx, OpenRequest::Reveal(path));
                }
            }
            Act::Enable(plugin, enabled) => {
                if let Err(e) = app.session.execute("plugins.setEnabled", json!({"plugin": plugin, "enabled": enabled})) {
                    app.ui.status = e.to_string();
                }
            }
            Act::Reset(plugin) => {
                app.ui.plugins.results.remove(&plugin);
                if let Err(e) = app.session.execute("plugins.reset", json!({"plugin": plugin})) {
                    app.ui.status = e.to_string();
                }
            }
        }
    }
    for (plugin, action) in presses {
        match app.session.execute("plugins.run", json!({"plugin": plugin, "action": action})) {
            Ok(done) => {
                let message = match done["clips"].as_u64().unwrap_or_default() {
                    0 => tl!("Done.").to_string(),
                    1 => tl!("Done on 1 clip.").to_string(),
                    n => tlf!("Done on {n} clips.", n = n),
                };
                said(app, &plugin, true, message);
            }
            Err(e) => said(app, &plugin, false, e.to_string()),
        }
    }
}

/// Keep what a press said under the plug-in, and in the status bar, where it is announced.
fn said(app: &mut FilmcraftApp, plugin: &str, ok: bool, message: String) {
    app.ui.status = message.clone();
    app.ui.plugins.results.insert(plugin.to_string(), RunResult { ok, message });
}
