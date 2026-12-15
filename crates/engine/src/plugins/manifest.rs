//! `plugin.json`: the description of one data-only plug-in, read as untrusted input.
//!
//! A manifest names controls (drawn by the Plug-ins panel) and actions (lists of existing
//! commands). Nothing in it is code. [`Manifest::parse`] refuses a manifest that is too large, has
//! too many parts, names a command outside [`ALLOWED_COMMANDS`], or gives a file path as a
//! parameter; the reason is shown next to the plug-in.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::commands::{self, NamedKeys};

/// The manifest format this version reads (`"schema": 1`).
pub const SCHEMA: u64 = 1;
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
pub const MAX_CONTROLS: usize = 32;
pub const MAX_ACTIONS: usize = 16;
pub const MAX_STEPS: usize = 32;
pub const MAX_OPTIONS: usize = 64;
pub const MAX_NAME: usize = 80;
pub const MAX_LABEL: usize = 80;
pub const MAX_DESCRIPTION: usize = 2000;
/// Longest text a text control holds, and longest text parameter after the values are filled in.
pub const MAX_TEXT: usize = 1024;
const MAX_ID: usize = 64;
const MAX_PARAM_DEPTH: usize = 6;
const MAX_PARAM_VALUES: usize = 256;
/// A number control without `min` / `max` stays inside this range.
const NUMBER_RANGE: f64 = 1_000_000_000.0;

/// The commands a plug-in may run. Each one changes only the open project (clips, effects,
/// transitions, labels, markers): none opens, saves, deletes or exports a file, changes a
/// setting, quits the app, starts a job or runs a plug-in. Everything else is refused.
pub const ALLOWED_COMMANDS: &[&str] = &[
    "sequence.applyVideoTransition",
    "sequence.applyAudioTransition",
    "effects.apply",
    "effects.remove",
    "effects.setParam",
    "edit.label",
    "clip.rename",
    "clip.enable",
    "clip.link",
    "clip.scaleToFrameSize",
    "clip.speedDuration",
    "clip.audioGain",
    "clip.frameHold",
    "markers.add",
];

/// Parameter names that mean a file, a folder or an address: refused in a plug-in.
const PATH_KEYS: &[&str] = &["path", "paths", "dir", "dirs", "directory", "folder", "file", "files", "filename", "url", "uri", "destination", "output"];
/// Parameter names the runner fills in itself from the selection.
const TARGET_KEYS: &[&str] = &["clip", "clips", "item", "items"];

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub controls: Vec<Control>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub id: String,
    pub label: String,
    pub kind: ControlKind,
}

/// The range of a slider or a number control. `step` 0 means any value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub default: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ControlKind {
    Slider(Range),
    Number(Range),
    Checkbox { default: bool },
    Dropdown { options: Vec<String>, default: String },
    Text { default: String },
    Color { default: String },
    Button { action: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub id: String,
    /// Shown as the undo step; empty means the plug-in's name.
    pub label: String,
    pub steps: Vec<Step>,
}

/// Which of the selected clips a step is run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Clips,
    VideoClips,
    AudioClips,
}

/// A rule about one edge of a clip: free (no clip touches it on its track) or touching one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    FreeStart,
    FreeEnd,
    TouchingStart,
    TouchingEnd,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub command: &'static str,
    pub params: Map<String, Value>,
    pub target: Option<Target>,
    pub only: Option<Edge>,
    /// Check box ids that must all be on for the step to run.
    pub when: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    schema: u64,
    id: String,
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    controls: Vec<RawControl>,
    #[serde(default)]
    actions: Vec<RawAction>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawControl {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    label: String,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
    default: Option<Value>,
    options: Option<Vec<String>>,
    action: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAction {
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    steps: Vec<RawStep>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    command: String,
    #[serde(default)]
    params: Map<String, Value>,
    target: Option<String>,
    only: Option<String>,
    #[serde(default)]
    when: Vec<String>,
}

impl Manifest {
    /// Read a manifest. The error is a short reason in plain words.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, String> {
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(format!("plugin.json is larger than {} KB", MAX_MANIFEST_BYTES / 1024));
        }
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let value: Value = serde_json::from_slice(bytes).map_err(|e| format!("plugin.json is not valid JSON (line {}, column {})", e.line(), e.column()))?;
        let Some(object) = value.as_object() else {
            return Err("plugin.json must be a JSON object".into());
        };
        match object.get("schema").and_then(Value::as_u64) {
            Some(SCHEMA) => {}
            Some(newer) if newer > SCHEMA => return Err(format!("made for a newer FilmCraft (schema {newer}; this version reads schema {SCHEMA})")),
            _ => return Err(format!("`schema` must be {SCHEMA}")),
        }
        // the reader quotes what it did not expect (a key, a wrong value): untrusted text, shown short and clean
        let raw: RawManifest = serde_json::from_value(value).map_err(|e| format!("plugin.json: {}", shown(&e.to_string(), 200)))?;
        raw.check()
    }

    pub fn control(&self, id: &str) -> Option<&Control> {
        self.controls.iter().find(|c| c.id == id)
    }

    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.id == id)
    }

    /// Whether the Plug-ins panel names a part of this plug-in `plugins.<id>…`: its switch, its Reset button or a
    /// control (and what is under it, such as a colour's picker). A plug-in with that id would share the name.
    pub fn names_part(&self, id: &str) -> bool {
        id.strip_prefix(self.id.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
            .and_then(|rest| rest.split('.').next())
            .is_some_and(|part| PLUGIN_PARTS.contains(&part) || self.control(part).is_some())
    }

    /// The default value of every control that holds one.
    pub fn defaults(&self) -> Map<String, Value> {
        self.controls.iter().filter_map(|c| Some((c.id.clone(), c.default_value()?))).collect()
    }
}

impl RawManifest {
    fn check(self) -> Result<Manifest, String> {
        if self.schema != SCHEMA {
            return Err(format!("`schema` must be {SCHEMA}"));
        }
        check_id("id", &self.id)?;
        if PANEL_PARTS.contains(&self.id.as_str()) || self.id.starts_with("broken.") {
            return Err(format!("the id `{}` is a name the Plug-ins panel uses for one of its own parts: choose another", self.id));
        }
        check_text("name", &self.name, MAX_NAME, false)?;
        if self.name.trim().is_empty() {
            return Err("`name` is empty".into());
        }
        check_text("version", &self.version, MAX_LABEL, false)?;
        check_text("description", &self.description, MAX_DESCRIPTION, true)?;
        check_text("author", &self.author, MAX_LABEL, false)?;
        if self.controls.len() > MAX_CONTROLS {
            return Err(format!("more than {MAX_CONTROLS} controls"));
        }
        if self.actions.len() > MAX_ACTIONS {
            return Err(format!("more than {MAX_ACTIONS} actions"));
        }
        let mut controls: Vec<Control> = Vec::with_capacity(self.controls.len());
        for raw in self.controls {
            let control = raw.check()?;
            if controls.iter().any(|c| c.id == control.id) {
                return Err(format!("two controls are called `{}`", control.id));
            }
            controls.push(control);
        }
        let mut actions: Vec<Action> = Vec::with_capacity(self.actions.len());
        for raw in self.actions {
            let action = raw.check(&controls)?;
            if actions.iter().any(|a| a.id == action.id) {
                return Err(format!("two actions are called `{}`", action.id));
            }
            actions.push(action);
        }
        for control in &controls {
            if let ControlKind::Button { action } = &control.kind
                && !actions.iter().any(|a| &a.id == action)
            {
                return Err(format!("button `{}` runs the action `{action}`, which this plug-in does not have", control.id));
            }
        }
        Ok(Manifest { id: self.id, name: self.name, version: self.version, description: self.description, author: self.author, controls, actions })
    }
}

impl RawControl {
    fn check(self) -> Result<Control, String> {
        check_id("control id", &self.id)?;
        let id = &self.id;
        if id.contains('.') {
            return Err(format!("control id `{id}` has a dot: a control id is letters, digits, dashes and underscores"));
        }
        if PLUGIN_PARTS.contains(&id.as_str()) {
            return Err(format!("control id `{id}` is a name the Plug-ins panel uses for a part of every plug-in: choose another"));
        }
        check_text(&format!("label of `{id}`"), &self.label, MAX_LABEL, false)?;
        if self.label.trim().is_empty() {
            return Err(format!("control `{id}` has no label"));
        }
        let kind = match self.kind.as_str() {
            "slider" => ControlKind::Slider(self.range(true)?),
            "number" => ControlKind::Number(self.range(false)?),
            "checkbox" => ControlKind::Checkbox {
                default: match &self.default {
                    None => false,
                    Some(Value::Bool(b)) => *b,
                    Some(_) => return Err(format!("`default` of check box `{id}` must be true or false")),
                },
            },
            "dropdown" => self.dropdown()?,
            "text" => ControlKind::Text {
                default: match &self.default {
                    None => String::new(),
                    Some(Value::String(s)) => {
                        check_text(&format!("default of `{id}`"), s, MAX_TEXT, false)?;
                        s.clone()
                    }
                    Some(_) => return Err(format!("`default` of text `{id}` must be a text")),
                },
            },
            "color" => ControlKind::Color {
                default: match &self.default {
                    None => "#ffffff".to_string(),
                    Some(v) => v.as_str().and_then(color).ok_or_else(|| format!("`default` of color `{id}` must look like #RRGGBB"))?,
                },
            },
            "button" => {
                let action = self.action.clone().ok_or_else(|| format!("button `{id}` needs an `action`"))?;
                check_id("action of a button", &action)?;
                ControlKind::Button { action }
            }
            other => return Err(format!("control `{id}` has the unknown type `{}` (slider, number, checkbox, dropdown, text, color or button)", short(other))),
        };
        let numeric = matches!(kind, ControlKind::Slider(_) | ControlKind::Number(_));
        if !numeric && (self.min.is_some() || self.max.is_some() || self.step.is_some()) {
            return Err(format!("`min`, `max` and `step` belong to a slider or a number, not to `{id}`"));
        }
        if self.options.is_some() && !matches!(kind, ControlKind::Dropdown { .. }) {
            return Err(format!("`options` belongs to a dropdown, not to `{id}`"));
        }
        if self.action.is_some() && !matches!(kind, ControlKind::Button { .. }) {
            return Err(format!("`action` belongs to a button, not to `{id}`"));
        }
        if self.default.is_some() && matches!(kind, ControlKind::Button { .. }) {
            return Err(format!("button `{id}` has no `default`"));
        }
        Ok(Control { id: self.id, label: self.label, kind })
    }

    fn range(&self, slider: bool) -> Result<Range, String> {
        let id = &self.id;
        let (min, max) = match (self.min, self.max) {
            (Some(min), Some(max)) => (min, max),
            _ if slider => return Err(format!("slider `{id}` needs `min` and `max`")),
            (min, max) => (min.unwrap_or(-NUMBER_RANGE), max.unwrap_or(NUMBER_RANGE)),
        };
        let step = self.step.unwrap_or(0.0);
        if !(min.is_finite() && max.is_finite() && step.is_finite()) || min.abs() > NUMBER_RANGE || max.abs() > NUMBER_RANGE {
            return Err(format!("`min`, `max` and `step` of `{id}` must be ordinary numbers"));
        }
        if min >= max {
            return Err(format!("`min` of `{id}` must be smaller than its `max`"));
        }
        if step < 0.0 || step > max - min {
            return Err(format!("`step` of `{id}` must fit between its `min` and `max`"));
        }
        let mut range = Range { min, max, step, default: min };
        let default = match &self.default {
            None => min.max(0.0).min(max),
            Some(v) => v
                .as_f64()
                .filter(|d| d.is_finite() && (min..=max).contains(d))
                .ok_or_else(|| format!("`default` of `{id}` must be a number between its `min` and `max`"))?,
        };
        range.default = range.snap(default);
        Ok(range)
    }

    fn dropdown(&self) -> Result<ControlKind, String> {
        let id = &self.id;
        let options = self.options.clone().unwrap_or_default();
        if options.is_empty() || options.len() > MAX_OPTIONS {
            return Err(format!("dropdown `{id}` needs 1 to {MAX_OPTIONS} `options`"));
        }
        for (n, option) in options.iter().enumerate() {
            check_text(&format!("option of `{id}`"), option, MAX_LABEL, false)?;
            if option.trim().is_empty() || options[..n].contains(option) {
                return Err(format!("the options of `{id}` must be different, non-empty texts"));
            }
        }
        let default = match &self.default {
            None => options[0].clone(),
            Some(Value::String(s)) if options.contains(s) => s.clone(),
            Some(_) => return Err(format!("`default` of dropdown `{id}` must be one of its options")),
        };
        Ok(ControlKind::Dropdown { options, default })
    }
}

impl RawAction {
    fn check(self, controls: &[Control]) -> Result<Action, String> {
        check_id("action id", &self.id)?;
        check_text(&format!("label of action `{}`", self.id), &self.label, MAX_LABEL, false)?;
        if self.steps.len() > MAX_STEPS {
            return Err(format!("action `{}` has more than {MAX_STEPS} steps", self.id));
        }
        let steps = self.steps.into_iter().map(|s| s.check(controls)).collect::<Result<Vec<_>, _>>()?;
        Ok(Action { id: self.id, label: self.label, steps })
    }
}

impl RawStep {
    fn check(self, controls: &[Control]) -> Result<Step, String> {
        let shown = short(&self.command);
        let Some(command) = ALLOWED_COMMANDS.iter().copied().find(|c| *c == self.command) else {
            return Err(format!("the command `{shown}` is not allowed in plug-ins"));
        };
        let Some(spec) = commands::find(command) else {
            return Err(format!("the command `{shown}` does not exist in this FilmCraft"));
        };
        let target = match self.target.as_deref() {
            None => None,
            Some("selectedClips") => Some(Target::Clips),
            Some("selectedVideoClips") => Some(Target::VideoClips),
            Some("selectedAudioClips") => Some(Target::AudioClips),
            Some(other) => return Err(format!("`target` is selectedClips, selectedVideoClips or selectedAudioClips, not `{}`", short(other))),
        };
        if target.is_some() && !spec.named.contains(NamedKeys::CLIP) && !spec.named.contains(NamedKeys::CLIPS) {
            return Err(format!("the command `{command}` cannot be given clips, so its step cannot have a `target`"));
        }
        let only = match self.only.as_deref() {
            None => None,
            Some("freeStart") => Some(Edge::FreeStart),
            Some("freeEnd") => Some(Edge::FreeEnd),
            Some("touchingStart") => Some(Edge::TouchingStart),
            Some("touchingEnd") => Some(Edge::TouchingEnd),
            Some(other) => return Err(format!("`only` is freeStart, freeEnd, touchingStart or touchingEnd, not `{}`", short(other))),
        };
        if only.is_some() && target.is_none() {
            return Err(format!("a step with `only` needs a `target` (step `{command}`)"));
        }
        if self.when.len() > MAX_CONTROLS {
            return Err(format!("`when` of step `{command}` is too long"));
        }
        for id in &self.when {
            if !controls.iter().any(|c| &c.id == id && matches!(c.kind, ControlKind::Checkbox { .. })) {
                return Err(format!("`when` of step `{command}` names `{}`, which is not a check box of this plug-in", short(id)));
            }
        }
        let mut count = 0;
        for (key, value) in &self.params {
            if TARGET_KEYS.contains(&key.as_str()) {
                return Err(format!("step `{command}`: `{key}` is filled in from the selection (use `target`)"));
            }
            check_param(command, key, value, 1, &mut count, &|name| controls.iter().any(|c| c.id == name && c.default_value().is_some()))?;
        }
        Ok(Step { command, params: self.params, target, only, when: self.when })
    }
}

impl Range {
    /// `v` on the control's step grid, inside its range.
    pub fn snap(&self, v: f64) -> f64 {
        let v = if self.step > 0.0 { self.min + ((v - self.min) / self.step).round() * self.step } else { v };
        v.clamp(self.min, self.max)
    }
}

impl Control {
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            ControlKind::Slider(_) => "slider",
            ControlKind::Number(_) => "number",
            ControlKind::Checkbox { .. } => "checkbox",
            ControlKind::Dropdown { .. } => "dropdown",
            ControlKind::Text { .. } => "text",
            ControlKind::Color { .. } => "color",
            ControlKind::Button { .. } => "button",
        }
    }

    /// The value the control starts with; a button holds none.
    pub fn default_value(&self) -> Option<Value> {
        Some(match &self.kind {
            ControlKind::Slider(r) | ControlKind::Number(r) => number(r.default),
            ControlKind::Checkbox { default } => json!(default),
            ControlKind::Dropdown { default, .. } | ControlKind::Text { default } | ControlKind::Color { default } => json!(default),
            ControlKind::Button { .. } => return None,
        })
    }

    /// `value` as this control stores it, or why it does not fit the control.
    pub fn accept(&self, value: &Value) -> Result<Value, String> {
        let label = &self.label;
        match &self.kind {
            ControlKind::Slider(r) | ControlKind::Number(r) => {
                let v = value.as_f64().filter(|v| v.is_finite()).ok_or_else(|| format!("{label} needs a number"))?;
                if !(r.min..=r.max).contains(&v) {
                    return Err(format!("{label} must be between {} and {}", number(r.min), number(r.max)));
                }
                Ok(number(r.snap(v)))
            }
            ControlKind::Checkbox { .. } => value.as_bool().map(Value::Bool).ok_or_else(|| format!("{label} is on or off (true or false)")),
            ControlKind::Dropdown { options, .. } => match value.as_str() {
                Some(s) if options.iter().any(|o| o == s) => Ok(json!(s)),
                _ => Err(format!("{label} must be one of its options")),
            },
            ControlKind::Text { .. } => {
                let s = value.as_str().ok_or_else(|| format!("{label} needs a text"))?;
                if s.chars().count() > MAX_TEXT || s.chars().any(char::is_control) {
                    return Err(format!("{label} must be a plain text of at most {MAX_TEXT} characters"));
                }
                Ok(json!(s))
            }
            ControlKind::Color { .. } => value.as_str().and_then(color).map(Value::String).ok_or_else(|| format!("{label} needs a color like #RRGGBB")),
            ControlKind::Button { .. } => Err(format!("{label} is a button and holds no value")),
        }
    }
}

impl Step {
    /// The step's parameters with the control `values` put in. A value that turns a parameter
    /// into a file path is refused.
    pub fn fill(&self, values: &Map<String, Value>) -> Result<Map<String, Value>, String> {
        let mut out = Map::new();
        for (key, value) in &self.params {
            out.insert(key.clone(), fill(key, value, values)?);
        }
        Ok(out)
    }

    /// Whether every check box the step waits for is on.
    pub fn wanted(&self, values: &Map<String, Value>) -> bool {
        self.when.iter().all(|id| values.get(id).and_then(Value::as_bool) == Some(true))
    }
}

/// A whole number as a JSON integer (commands read frame counts as integers), else as it is.
pub fn number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 { json!(v as i64) } else { json!(v) }
}

/// `#RRGGBB` in lower case, or `None` when the text is not such a color.
fn color(s: &str) -> Option<String> {
    let hex = s.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{}", hex.to_ascii_lowercase()))
}

/// Parameters that hold words for people (a clip's name, a marker's name and comment): free text, refused only
/// when it reads as a path. Every other text parameter names something (an effect, a parameter, a label, an
/// option), and a name has no separator in it.
const FREE_TEXT_KEYS: &[&str] = &["name", "comment"];

/// Text that could name a file in any way: a separator, a step to another folder, a drive, a home folder. Words are
/// none of these: a letter and a colon before a space ("Q: What now?") is no drive, and a "~" before several words
/// ("~5 minutes") no home folder.
fn could_name_a_file(text: &str) -> bool {
    let t = text.trim();
    let b = t.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b.get(2).is_none_or(|c| !c.is_ascii_whitespace());
    let home = t.starts_with('~') && !t.contains(char::is_whitespace);
    t.contains('/') || t.contains('\\') || t == "." || t == ".." || home || drive
}

/// Text that reads as a file, a folder or an address. Plug-ins never get one into a command.
pub fn looks_like_path(text: &str) -> bool {
    let t = text.trim_start();
    let b = t.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    let home = t.starts_with('~') && (t.len() == 1 || t.contains('/') || t.contains('\\'));
    let rooted = t.starts_with('/') || t.starts_with('\\');
    let relative = ["./", "../", ".\\", "..\\"].iter().any(|p| t.starts_with(p));
    let address = t.contains("://") || t.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("file:"));
    drive || home || rooted || relative || address
}

fn path_refusal(key: &str) -> String {
    format!("`{key}` would be a file path or an address, and plug-ins may not give one to a command")
}

fn too_long(key: &str) -> String {
    format!("the text of `{key}` is longer than {MAX_TEXT} characters")
}

/// One literal text of a parameter: `key` is the parameter it sits under.
fn check_literal(key: &str, text: &str) -> Result<(), String> {
    if text.chars().count() > MAX_TEXT {
        return Err(too_long(key));
    }
    // an effect value is a number, a switch, a color or an option name, and the other parameters outside the
    // free texts are names too: never a text with a separator, so nothing that could name a file reaches a
    // file-typed setting, today's or one of a command allowed later
    let strict = !FREE_TEXT_KEYS.contains(&key) && could_name_a_file(text);
    if strict || looks_like_path(text) {
        return Err(path_refusal(key));
    }
    Ok(())
}

fn check_param(command: &str, key: &str, value: &Value, depth: usize, count: &mut usize, is_control: &dyn Fn(&str) -> bool) -> Result<(), String> {
    *count += 1;
    if depth > MAX_PARAM_DEPTH || *count > MAX_PARAM_VALUES {
        return Err(format!("the parameters of step `{command}` are too large"));
    }
    if PATH_KEYS.iter().any(|k| k.eq_ignore_ascii_case(key)) {
        return Err(format!("step `{command}`: {}", path_refusal(&short(key))));
    }
    // commands echo a parameter name they do not know, so it is held to the limits of everything else that is shown
    check_text("a parameter name", key, MAX_ID, false).map_err(|e| format!("step `{command}`: {e}"))?;
    match value {
        Value::String(text) => {
            // a text the manifest itself gives is shown or stored as it is: no hidden characters (what the user
            // types into a control is their own text, checked by the control)
            check_text(&format!("the text of `{key}`"), text, MAX_TEXT, true).map_err(|e| format!("step `{command}`: {e}"))?;
            for name in placeholders(text) {
                if !is_control(name) {
                    return Err(format!("step `{command}`: `{{{name}}}` is not a control with a value in this plug-in"));
                }
            }
            check_literal(key, text).map_err(|e| format!("step `{command}`: {e}"))
        }
        Value::Array(items) => items.iter().try_for_each(|v| check_param(command, key, v, depth + 1, count, is_control)),
        Value::Object(map) => map.iter().try_for_each(|(k, v)| check_param(command, k, v, depth + 1, count, is_control)),
        _ => Ok(()),
    }
}

/// The names the Plug-ins panel gives its own parts beside the plug-ins (`plugins.search`, …): no plug-in id.
const PANEL_PARTS: [&str; 4] = ["search", "reload", "openFolder", "broken"];
/// The names it gives the parts of every plug-in beside its controls (`plugins.<plug-in>.enabled`, …): no control id.
const PLUGIN_PARTS: [&str; 2] = ["enabled", "reset"];

pub(crate) fn is_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_ID && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The control ids written as `{id}` in `text`.
fn placeholders(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) if is_id(&after[..close]) => {
                found.push(&after[..close]);
                rest = &after[close + 1..];
            }
            _ => rest = after,
        }
    }
    found
}

fn fill(key: &str, value: &Value, values: &Map<String, Value>) -> Result<Value, String> {
    Ok(match value {
        Value::String(text) => {
            let names = placeholders(text);
            // the whole text is one placeholder: the value keeps its type (a number stays a number)
            let filled = match names.as_slice() {
                [name] if text.len() == name.len() + 2 => values.get(*name).cloned().unwrap_or(Value::Null),
                // one pass over the manifest's text: a value put in is never searched again, so a value that holds
                // a placeholder stays as it is, and the text stops growing once it is past the limit
                _ => {
                    let mut out = String::new();
                    let mut rest = text.as_str();
                    while let Some(open) = rest.find('{') {
                        let after = &rest[open + 1..];
                        match after.find('}') {
                            Some(close) if is_id(&after[..close]) => {
                                out.push_str(&rest[..open]);
                                match values.get(&after[..close]) {
                                    Some(Value::String(s)) => out.push_str(s),
                                    Some(other) => out.push_str(&other.to_string()),
                                    None => {}
                                }
                                rest = &after[close + 1..];
                            }
                            _ => {
                                out.push_str(&rest[..=open]);
                                rest = after;
                            }
                        }
                        // a character is at most 4 bytes: past this many bytes the text is surely too long
                        if out.len() > 4 * MAX_TEXT {
                            return Err(too_long(key));
                        }
                    }
                    out.push_str(rest);
                    Value::String(out)
                }
            };
            if let Value::String(text) = &filled {
                check_literal(key, text)?;
            }
            filled
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| fill(key, v, values)).collect::<Result<_, _>>()?),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| Ok((k.clone(), fill(k, v, values)?))).collect::<Result<_, String>>()?),
        other => other.clone(),
    })
}

fn check_id(what: &str, id: &str) -> Result<(), String> {
    if is_id(id) { Ok(()) } else { Err(format!("{what} `{}` must be 1 to {MAX_ID} letters, digits, dots, dashes or underscores", short(id))) }
}

/// Characters that hide or reorder text: refused in everything a manifest shows.
fn hidden(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

pub(crate) fn check_text(what: &str, text: &str, max: usize, lines: bool) -> Result<(), String> {
    if text.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters"));
    }
    if text.chars().any(|c| hidden(c) || (c.is_control() && !(lines && c == '\n'))) {
        return Err(format!("{what} has hidden or control characters"));
    }
    Ok(())
}

/// A piece of untrusted text short enough to show in a reason: without control characters and without the hidden
/// ones that turn the reading direction or take no room, cut after 60 characters.
pub fn short(text: &str) -> String {
    shown(text, 60)
}

/// `text` without hidden and control characters, cut after `max` characters.
pub(crate) fn shown(text: &str, max: usize) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control() && !hidden(*c)).take(max).collect();
    if clean.chars().count() < text.chars().count() { format!("{clean}…") } else { clean }
}
