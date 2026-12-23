//! The mouse side of Keyboard Shortcuts: the tools, what the mouse does with each, and the `mouse.*` preferences the
//! dialog reads and keeps.

use std::collections::BTreeMap;

use craft::menu::shortcuts::{MouseGesture, MouseOptions, MouseTool};
use filmcraft_engine::settings::MousePrefs;
use serde_json::{Map, Value, json};

use crate::FilmcraftApp;
use crate::state::Tool;

/// The tools that work as the Selection tool does on the Timeline.
const SELECTION: [Tool; 5] = [Tool::Selection, Tool::Rectangle, Tool::Ellipse, Tool::Type, Tool::VerticalType];

/// The `mouse.*` preferences under the names the dialog knows them by: `"end.shift"`, `"back"`.
fn flatten(mouse: &MousePrefs) -> BTreeMap<String, String> {
    let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    let mut out = BTreeMap::new();
    let Ok(Value::Object(sections)) = serde_json::to_value(mouse) else { return out };
    for (section, value) in sections {
        match value {
            Value::Object(keys) => out.extend(keys.iter().map(|(key, job)| (format!("{section}.{key}"), text(job)))),
            other => {
                out.insert(section, text(&other));
            }
        }
    }
    out
}

/// The commands of `tools`.
fn ids(tools: &[Tool]) -> impl Iterator<Item = &'static str> {
    tools.iter().map(|tool| tool.command_id())
}

/// Every tool that is one of `also` or works as the Selection tool.
fn selection_and(also: &[Tool]) -> impl Iterator<Item = &'static str> {
    ids(&SELECTION).chain(ids(also))
}

/// What the mouse does, tool by tool, in the order the panel lists it. `wheel_scrolls_time` is the Timeline Mouse
/// Scrolling preference.
fn gestures(wheel_scrolls_time: bool) -> Vec<MouseGesture> {
    use Tool::{Hand, Pen, RateStretch, Razor, Remix, Ripple, Rolling, Slide, Slip, TrackSelectBackward, TrackSelectForward, Zoom};
    let clicking = [Ripple, Rolling, RateStretch, Remix, Slip, Slide, Pen];
    let add = || Some(tl!("Add to selection"));
    let ends = [("same", tl!("Trim")), ("inPlace", tl!("Trim, stay in place")), ("ripple", tl!("Ripple trim")), ("oneSide", tl!("Picture or sound only"))];
    let bodies = [("move", tl!("Move")), ("trackOnly", tl!("Change track, keep time")), ("copy", tl!("Copy")), ("insert", tl!("Insert"))];
    let clicks = [
        ("select", tl!("Select")),
        ("toggle", tl!("Add to selection")),
        ("oneSide", tl!("Picture or sound only")),
        ("toggleOneSide", tl!("Add that part only")),
    ];
    let mut out = vec![
        // Clips.
        MouseGesture::new("click", tl!("Click a clip"), tl!("Select")).tools(selection_and(&clicking)).jobs(clicks),
        MouseGesture::new("body", tl!("Drag a clip"), tl!("Move")).tools(selection_and(&[Ripple, Rolling, RateStretch])).jobs(bodies),
        MouseGesture::new("end", tl!("Drag a clip's end"), tl!("Trim")).tools(ids(&SELECTION)).jobs(ends).combo([true, false, true], tl!("Roll")),
        MouseGesture::new("rippleEnd", tl!("Drag a clip's end"), tl!("Ripple trim"))
            .tools(ids(&[Ripple]))
            .of_setting("end")
            .jobs([("same", tl!("Ripple trim")), ("inPlace", tl!("Ripple trim")), ("ripple", tl!("Ripple trim")), ("oneSide", tl!("Picture or sound only"))])
            .read_only(),
        // the key of "Picture or sound only" at a clip's end holds for the Rate Stretch drag too
        MouseGesture::new("stretchEnd", tl!("Drag a clip's end"), tl!("Change speed"))
            .tools(ids(&[RateStretch]))
            .of_setting("end")
            .jobs([("same", tl!("Change speed")), ("inPlace", tl!("Change speed")), ("ripple", tl!("Change speed")), ("oneSide", tl!("Picture or sound only"))])
            .read_only(),
        MouseGesture::new("roll", tl!("Drag a cut"), tl!("Roll")).tools(ids(&[Rolling])),
        MouseGesture::new("stretchSelection", tl!("Drag a clip's end"), tl!("Change speed"))
            .tools(ids(&[RateStretch]))
            .jobs([("false", tl!("Change speed")), ("true", tl!("Stretch the selected clips together"))]),
        MouseGesture::new("remix", tl!("Drag a clip's right end"), tl!("Remix the music to that length")).tools(ids(&[Remix])),
        MouseGesture::new("slip", tl!("Drag a clip"), tl!("Slip what it shows")).tools(ids(&[Slip])),
        MouseGesture::new("slide", tl!("Drag a clip"), tl!("Slide between its neighbours")).tools(ids(&[Slide])),
        MouseGesture::new("razorAllTracks", tl!("Click a clip"), tl!("Split the clip"))
            .tools(ids(&[Razor]))
            .jobs([("false", tl!("Split the clip")), ("true", tl!("Split every track"))]),
        MouseGesture::new("zoomOut", tl!("Click"), tl!("Zoom in")).tools(ids(&[Zoom])).jobs([("false", tl!("Zoom in")), ("true", tl!("Zoom out"))]),
        MouseGesture::new("pan", tl!("Drag"), tl!("Pan the Timeline")).tools(ids(&[Hand])),
        MouseGesture::new("selectAfter", tl!("Click"), tl!("Select everything after it")).tools(ids(&[TrackSelectForward])).held([
            Some(tl!("Only that track")),
            None,
            None,
        ]),
        MouseGesture::new("selectBefore", tl!("Click"), tl!("Select everything before it")).tools(ids(&[TrackSelectBackward])).held([
            Some(tl!("Only that track")),
            None,
            None,
        ]),
        MouseGesture::new("selectDrag", tl!("Drag a clip"), tl!("Move the picked clips"))
            .tools(ids(&[TrackSelectForward, TrackSelectBackward]))
            .of_setting("body")
            .jobs([("move", tl!("Move the picked clips")), ("trackOnly", tl!("Move the picked clips")), ("copy", tl!("Copy")), ("insert", tl!("Insert"))])
            .read_only(),
    ];
    out.extend([
        // Edit points, lines and keyframes.
        MouseGesture::new("editPoint", tl!("Click a clip's end"), tl!("Select the edit point"))
            .tools(selection_and(&[Ripple, Rolling, RateStretch, Remix]))
            .held([Some(tl!("Add an edit point")), None, None]),
        MouseGesture::new("lineClick", tl!("Click a volume line"), tl!("Select")).tools(ids(&SELECTION)).held([None, Some(tl!("Add a keyframe")), None]),
        MouseGesture::new("penClick", tl!("Click a volume line"), tl!("Add a keyframe")).tools(ids(&[Pen])),
        MouseGesture::new("lineDrag", tl!("Drag a volume line"), tl!("Change the level")).tools(selection_and(&[Pen])).held([
            Some(tl!("All selected clips")),
            Some(tl!("Add a keyframe and drag it")),
            None,
        ]),
        MouseGesture::new("keyframeClick", tl!("Click a keyframe"), tl!("Select it")).tools(selection_and(&[Pen])).held([
            Some(tl!("Add or remove")),
            None,
            Some(tl!("Add or remove")),
        ]),
        MouseGesture::new("keyframeBox", tl!("Drag over keyframes"), tl!("Select them with a box")).tools(ids(&[Pen])).held([
            add(),
            None,
            Some(tl!("Add or remove")),
        ]),
        MouseGesture::new("keyframeDrag", tl!("Drag a keyframe"), tl!("Move the selected keyframes")).tools(selection_and(&[Pen])).held([
            Some(tl!("One direction only")),
            None,
            None,
        ]),
        MouseGesture::new("box", tl!("Drag empty space"), tl!("Select with a box"))
            .tools(selection_and(&[Ripple, Rolling, RateStretch, Remix, Slip, Slide]))
            .held([add(), Some(tl!("Leave linked partners out")), Some(tl!("Add or remove"))]),
        // Every tool.
        MouseGesture::new("transition", tl!("Drag a transition"), tl!("Move or resize it")),
        MouseGesture::new("rightClick", tl!("Right click"), tl!("Menu")),
    ]);
    let (plain, command) =
        if wheel_scrolls_time { (tl!("Scroll in time"), tl!("Scroll the tracks")) } else { (tl!("Scroll the tracks"), tl!("Scroll in time")) };
    out.extend([
        MouseGesture::new("wheel", tl!("Wheel"), plain).held([Some(tl!("Scroll in time")), Some(tl!("Zoom")), Some(command)]),
        MouseGesture::new("wheelDrag", tl!("Drag with the wheel button"), tl!("Pan the Timeline")),
    ]);
    out
}

/// What the dialog is told about the mouse.
pub(super) fn options(app: &FilmcraftApp) -> MouseOptions {
    let prefs = &app.session.prefs;
    let mut mouse = MouseOptions::default();
    mouse.tools = Tool::ALL.iter().map(|tool| MouseTool::new(tool.command_id(), tool.icon())).collect();
    mouse.gestures = gestures(prefs.timeline.mouse_scrolling == "horizontal");
    mouse.values = flatten(&prefs.mouse);
    mouse.defaults = flatten(&MousePrefs::default());
    mouse
}

/// Keeps the settings the dialog handed back with OK.
pub(super) fn accept(app: &mut FilmcraftApp, values: &BTreeMap<String, String>) {
    let now = flatten(&app.session.prefs.mouse);
    let changed: Map<String, Value> = values
        .iter()
        .filter(|(key, value)| now.get(*key) != Some(*value))
        .map(|(key, value)| (format!("mouse.{key}"), value.parse::<bool>().map_or_else(|_| json!(value), Value::Bool)))
        .collect();
    if !changed.is_empty()
        && let Err(e) = app.session.execute("prefs.set", json!({"values": changed}))
    {
        app.ui.status = e.to_string();
    }
}
