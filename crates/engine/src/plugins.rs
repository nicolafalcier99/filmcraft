//! Plug-ins: small data files that add a set of controls and a button to the Plug-ins panel.
//!
//! One plug-in is one folder in `<data folder>/Plug-ins` with a `plugin.json`
//! ([`manifest::Manifest`]). It is data only: its button runs a list of existing commands from
//! [`manifest::ALLOWED_COMMANDS`], with the control values put into their parameters. One press
//! (`plugins.run`) is one undo step; when a command of the list fails, everything the press did
//! is taken back and the error says which step failed and why.
//!
//! The panel is one user of the `plugins.*` commands; the CLI and the control channel are others.

pub mod manifest;
mod store;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use filmcraft_project::{ClipId, Sequence, TrackKind};
use serde_json::{Map, Value, json};

use crate::commands::{self, CommandSpec, NamedKeys, always, bad, bool_p, str_p};
use crate::{EngineError, Result, Session};
use manifest::{Action, Control, ControlKind, Edge, Manifest, Step, Target};
pub use store::{FOLDER, MANIFEST_FILE, MAX_PLUGINS, STATE_FILE};

/// The folder and manifest of the example plug-in a new `Plug-ins` folder starts with.
pub const EXAMPLE_FOLDER: &str = "Fade In and Out";
pub const EXAMPLE_MANIFEST: &str = include_str!("plugins/fade-in-out.json");
/// The guide written beside the example.
pub const GUIDE_FILE: &str = "How to write a plug-in.md";
pub(crate) const GUIDE: &str = include_str!("../../../docs/plug-ins.md");

struct Entry {
    folder: String,
    manifest: std::result::Result<Manifest, String>,
}

/// The plug-ins of the data folder and what is remembered about them.
#[derive(Default)]
pub struct Plugins {
    dir: Option<PathBuf>,
    entries: Vec<Entry>,
    truncated: bool,
    /// Why the `Plug-ins` folder itself was not read.
    folder_error: Option<String>,
    saved: BTreeMap<String, store::Saved>,
    /// The last write of `saved` failed: the file is behind what is held here, and the next try writes also when it
    /// changes nothing.
    unsaved: bool,
    /// What [`Plugins::list`] last built; emptied by everything that changes the list.
    listed: OnceLock<Arc<Value>>,
}

impl Plugins {
    /// Use `data_dir`: read what is remembered and load the plug-ins. Nothing is written.
    pub fn set_dir(&mut self, data_dir: &Path) {
        self.dir = Some(data_dir.to_path_buf());
        self.saved = store::load_state(data_dir);
        self.unsaved = false;
        self.listed = OnceLock::new();
        self.reload();
    }

    /// Make the `Plug-ins` folder of `data_dir` with the example in it, if there is no such
    /// folder yet. For the start of the app; never run on a folder the user did not choose.
    pub fn seed(data_dir: &Path) {
        store::seed(data_dir, EXAMPLE_FOLDER, EXAMPLE_MANIFEST, GUIDE_FILE, GUIDE);
    }

    /// The `Plug-ins` folder, when a data folder is in use.
    pub fn folder(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(FOLDER))
    }

    /// Read the folder again.
    pub fn reload(&mut self) {
        let Some(root) = self.folder() else {
            return;
        };
        let store::Scan { found, truncated, error } = store::scan(&root);
        let mut entries: Vec<Entry> = Vec::with_capacity(found.len());
        for f in found {
            let manifest = f.manifest.and_then(|m| {
                let clash = entries.iter().find_map(|e| {
                    let other = &e.manifest.as_ref().ok()?.id;
                    (*other == m.id || nested(&m.id, other)).then_some((other.as_str(), e.folder.as_str()))
                });
                match clash {
                    Some((other, first)) if other == m.id => Err(format!("the id `{}` is already used by the plug-in in the folder `{first}`", m.id)),
                    // the panel names a plug-in's parts `plugins.<id>.<part>`: `x.enabled` beside `x` would give two
                    // parts one name, and a press meant for one would reach the other
                    Some((other, first)) => Err(format!(
                        "the id `{}` and the id `{other}` of the plug-in in the folder `{first}` would give two parts of the Plug-ins panel one name: choose an id that does not start with the other",
                        m.id
                    )),
                    None => Ok(m),
                }
            });
            entries.push(Entry { folder: f.folder, manifest });
        }
        self.entries = entries;
        self.truncated = truncated;
        self.folder_error = error;
        self.listed = OnceLock::new();
    }

    fn find(&self, id: &str) -> std::result::Result<&Manifest, String> {
        self.entries
            .iter()
            .filter_map(|e| e.manifest.as_ref().ok())
            .find(|m| m.id == id)
            .ok_or_else(|| format!("there is no working plug-in with the id `{}`", id.chars().take(64).collect::<String>()))
    }

    pub fn enabled(&self, id: &str) -> bool {
        self.saved.get(id).is_none_or(|s| s.enabled)
    }

    /// The value of every control: what is remembered where it still fits the control, else the default.
    fn values(&self, m: &Manifest) -> Map<String, Value> {
        let mut values = m.defaults();
        if let Some(saved) = self.saved.get(&m.id) {
            for (id, value) in &saved.values {
                if let Some(Ok(v)) = m.control(id).map(|c| c.accept(value)) {
                    values.insert(id.clone(), v);
                }
            }
        }
        values
    }

    fn remember(&mut self, id: &str, change: impl FnOnce(&mut store::Saved)) -> Result<()> {
        let saved = self.saved.entry(id.to_string()).or_default();
        let before = saved.clone();
        change(saved);
        // nothing new to show or to write: a field that sends the value it already holds costs no file write
        let changed = *saved != before;
        if !changed && !self.unsaved {
            return Ok(());
        }
        if changed {
            self.listed = OnceLock::new();
        }
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let loaded: Vec<&str> = self.entries.iter().filter_map(|e| e.manifest.as_ref().ok()).map(|m| m.id.as_str()).collect();
        let written = store::save_state(dir, &self.saved, &loaded);
        self.unsaved = written.is_err();
        written.map_err(|e| EngineError::Other(format!("The plug-in settings could not be saved: {e}")))
    }

    /// What the panel shows: every folder, loaded or with its reason. Built once and kept until a plug-in is
    /// read again, switched, or given a value: the panel asks for it on every frame.
    pub fn list(&self) -> Arc<Value> {
        Arc::clone(self.listed.get_or_init(|| Arc::new(self.build_list())))
    }

    fn build_list(&self) -> Value {
        let plugins: Vec<Value> = self
            .entries
            .iter()
            .map(|e| match &e.manifest {
                Ok(m) => {
                    let values = self.values(m);
                    json!({
                        "folder": e.folder, "id": m.id, "name": m.name, "version": m.version, "description": m.description, "author": m.author,
                        "enabled": self.enabled(&m.id), "error": null,
                        "controls": m.controls.iter().map(|c| control_json(c, values.get(&c.id))).collect::<Vec<_>>(),
                        "actions": m.actions.iter().map(|a| json!({"id": a.id, "label": a.label, "steps": a.steps.len()})).collect::<Vec<_>>(),
                    })
                }
                Err(why) => json!({"folder": e.folder, "id": null, "name": e.folder, "enabled": false, "error": why, "controls": [], "actions": []}),
            })
            .collect();
        json!({
            "folder": self.folder().map(|f| f.to_string_lossy().into_owned()), "folderError": self.folder_error,
            "plugins": plugins, "truncated": self.truncated, "limit": MAX_PLUGINS,
        })
    }
}

/// One id is the other followed by a dot and more: `x.enabled` beside `x`.
fn nested(a: &str, b: &str) -> bool {
    let under = |long: &str, short: &str| long.strip_prefix(short).is_some_and(|rest| rest.starts_with('.'));
    under(a, b) || under(b, a)
}

fn control_json(c: &Control, value: Option<&Value>) -> Value {
    let mut out = json!({"type": c.type_name(), "id": c.id, "label": c.label, "default": c.default_value(), "value": value});
    match &c.kind {
        ControlKind::Slider(r) | ControlKind::Number(r) => {
            out["min"] = manifest::number(r.min);
            out["max"] = manifest::number(r.max);
            out["step"] = manifest::number(r.step);
        }
        ControlKind::Dropdown { options, .. } => out["options"] = json!(options),
        ControlKind::Button { action } => out["action"] = json!(action),
        ControlKind::Checkbox { .. } | ControlKind::Text { .. } | ControlKind::Color { .. } => {}
    }
    out
}

/// `values` checked against the controls of `m`: every key a control that holds a value, every
/// value one that control takes.
fn accepted(m: &Manifest, values: &Value, cmd: &str) -> Result<Map<String, Value>> {
    let Some(given) = values.as_object() else {
        return Err(bad(cmd, "`values` is an object of control ids and values"));
    };
    let mut out = Map::new();
    for (id, value) in given {
        let control = m.control(id).ok_or_else(|| bad(cmd, format!("{} has no control `{}`", m.name, id.chars().take(64).collect::<String>())))?;
        out.insert(id.clone(), control.accept(value).map_err(|why| bad(cmd, why))?);
    }
    Ok(out)
}

fn plugin_p(s: &Session, p: &Value, cmd: &str) -> Result<Manifest> {
    let id = str_p(p, "plugin").ok_or_else(|| bad(cmd, "need `plugin` (its id)"))?;
    s.plugins.find(id).cloned().map_err(|why| bad(cmd, why))
}

fn list(s: &mut Session, _: &Value) -> Result<Value> {
    Ok((*s.plugins.list()).clone())
}

fn reload(s: &mut Session, _: &Value) -> Result<Value> {
    s.plugins.reload();
    Ok((*s.plugins.list()).clone())
}

fn set_enabled(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "plugins.setEnabled";
    let m = plugin_p(s, p, CMD)?;
    let enabled = bool_p(p, "enabled").ok_or_else(|| bad(CMD, "need `enabled` (true or false)"))?;
    s.plugins.remember(&m.id, |saved| saved.enabled = enabled)?;
    Ok(json!({"plugin": m.id, "enabled": enabled}))
}

fn set_values(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "plugins.setValues";
    let m = plugin_p(s, p, CMD)?;
    let values = accepted(&m, p.get("values").unwrap_or(&Value::Null), CMD)?;
    s.plugins.remember(&m.id, |saved| saved.values.extend(values))?;
    Ok(json!({"plugin": m.id, "values": s.plugins.values(&m)}))
}

fn reset(s: &mut Session, p: &Value) -> Result<Value> {
    let m = plugin_p(s, p, "plugins.reset")?;
    s.plugins.remember(&m.id, |saved| saved.values.clear())?;
    Ok(json!({"plugin": m.id, "values": s.plugins.values(&m)}))
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "plugins.run";
    let m = plugin_p(s, p, CMD)?;
    if !s.plugins.enabled(&m.id) {
        return Err(EngineError::Other(format!("{} is turned off. Turn it on in the Plug-ins panel first.", m.name)));
    }
    let action = match (str_p(p, "action"), m.actions.as_slice()) {
        (Some(id), _) => m.action(id).ok_or_else(|| bad(CMD, format!("{} has no action `{}`", m.name, id.chars().take(64).collect::<String>())))?,
        (None, [only]) => only,
        (None, []) => return Err(EngineError::Other(format!("{} has nothing to run.", m.name))),
        (None, _) => return Err(bad(CMD, format!("{} has several actions: say which with `action`", m.name))),
    };
    let mut values = s.plugins.values(&m);
    if let Some(given) = p.get("values") {
        values.extend(accepted(&m, given, CMD)?);
    }
    let label = if action.label.is_empty() { m.name.as_str() } else { action.label.as_str() };
    let selection = s.state.selection.clone();
    let journal = s.journal.len();
    // a step may ask to join the undo step before it (`merge`): the press never joins the user's last edit
    s.history.merge_key = None;
    // one copy of the project for the whole press, however many commands it runs; a press that fails is taken
    // back whole, and one that changed nothing leaves the project as it was (not even marked as changed)
    let done = s.one_undo_step_or_none(label, |s| run_steps(s, &m, action, &values, &selection));
    // nor does the user's next edit join the press
    s.history.merge_key = None;
    // the press is one entry of the command journal, not its steps
    s.journal.truncate(journal);
    if done.is_err() {
        s.state.selection = selection;
    }
    let done = done?;
    Ok(json!({"plugin": m.id, "action": action.id, "commands": done.commands, "clips": done.clips.len()}))
}

struct Done {
    commands: usize,
    clips: Vec<ClipId>,
}

fn run_steps(s: &mut Session, m: &Manifest, action: &Action, values: &Map<String, Value>, selection: &[ClipId]) -> Result<Done> {
    let name = &m.name;
    let mut done = Done { commands: 0, clips: Vec::new() };
    let (mut wanted, mut needed_clips) = (0, false);
    for (n, step) in action.steps.iter().enumerate().filter(|(_, step)| step.wanted(values)) {
        wanted += 1;
        let label = commands::find(step.command).map_or(step.command, |c| c.label);
        let failed = |why: String| EngineError::Other(format!("{name}: step {} ({label}) failed: {}. Nothing was changed.", n + 1, manifest::shown(&why, 300)));
        let params = step.fill(values).map_err(&failed)?;
        for call in calls(s, step, params, selection, &mut needed_clips, &mut done.clips) {
            s.execute(step.command, call).map_err(|e| failed(e.to_string().trim_end_matches('.').to_string()))?;
            done.commands += 1;
            // a command may select what it made: the next step and the next press see the same clips
            s.state.selection = selection.to_vec();
        }
    }
    if done.commands > 0 {
        return Ok(done);
    }
    Err(EngineError::Other(if wanted == 0 {
        format!("{name}: nothing to do with these settings.")
    } else if needed_clips && selection.is_empty() {
        format!("{name}: select one or more clips in the timeline first.")
    } else {
        format!("{name}: nothing to do on the selected clips.")
    }))
}

/// The parameter sets one step is run with: one without a target, else one for all its clips or
/// one per clip, as the command takes them.
fn calls(s: &Session, step: &Step, params: Map<String, Value>, selection: &[ClipId], needed_clips: &mut bool, touched: &mut Vec<ClipId>) -> Vec<Value> {
    let Some(target) = step.target else {
        return vec![Value::Object(params)];
    };
    *needed_clips = true;
    let clips: Vec<ClipId> = s.active_sequence().map(|q| selection.iter().copied().filter(|c| fits(q, *c, target, step.only)).collect()).unwrap_or_default();
    if clips.is_empty() {
        return Vec::new();
    }
    for c in &clips {
        if !touched.contains(c) {
            touched.push(*c);
        }
    }
    let with = |key: &str, value: Value| {
        let mut call = params.clone();
        call.insert(key.to_string(), value);
        Value::Object(call)
    };
    // one call per clip where the command takes one clip: naming the clip keeps it away from the
    // playhead and the selection; else one call with the list
    if commands::find(step.command).is_some_and(|c| c.named.contains(NamedKeys::CLIP)) {
        clips.iter().map(|c| with("clip", json!(c.0))).collect()
    } else {
        vec![with("clips", json!(clips.iter().map(|c| c.0).collect::<Vec<_>>()))]
    }
}

/// Whether the selected clip is of the target's kind and its edge is as `only` says. An edge is
/// free when no clip on its track begins or ends exactly there.
fn fits(q: &Sequence, clip: ClipId, target: Target, only: Option<Edge>) -> bool {
    let Some(track) = q.all_tracks().find(|t| t.item(clip).is_some()) else {
        return false;
    };
    let kind_fits = match target {
        Target::Clips => true,
        Target::VideoClips => track.kind == TrackKind::Video,
        Target::AudioClips => track.kind == TrackKind::Audio,
    };
    let Some(it) = track.item(clip).filter(|_| kind_fits) else {
        return false;
    };
    let touches_start = track.items.iter().any(|o| o.id != clip && o.end() == it.start);
    let touches_end = track.items.iter().any(|o| o.id != clip && o.start == it.end());
    match only {
        None => true,
        Some(Edge::FreeStart) => !touches_start,
        Some(Edge::FreeEnd) => !touches_end,
        Some(Edge::TouchingStart) => touches_start,
        Some(Edge::TouchingEnd) => touches_end,
    }
}

fn spec(id: &'static str, label: &'static str, params: &'static str, run: fn(&mut Session, &Value) -> Result<Value>, journal: bool) -> CommandSpec {
    CommandSpec { id, label, menu: &[], shortcut: None, params, enabled: always, run, journal, named: NamedKeys::NONE }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        spec("plugins.list", "List Plug-ins", "{}", list, false),
        spec("plugins.reload", "Reload Plug-ins", "{}", reload, false),
        spec("plugins.setEnabled", "Turn Plug-in On or Off", r#"{"plugin":str,"enabled":bool}"#, set_enabled, false),
        spec("plugins.setValues", "Set Plug-in Values", r#"{"plugin":str,"values":{control:value}}"#, set_values, false),
        spec("plugins.reset", "Reset Plug-in Values", r#"{"plugin":str}"#, reset, false),
        spec("plugins.run", "Run Plug-in", r#"{"plugin":str,"action":str?,"values":{control:value}?}"#, run, true),
    ]
}
