//! Inline value and velocity graphs for an effect parameter.

use craft::behavior::EditEvent;
use craft::timeline::ui::{
    Cell, DragEvent, GraphCurve, GraphEditor, GraphKey, GraphKeyMove, GraphLayout, GraphMode, GraphRange, GraphResize, GraphScale, HandleMove, HandleSide,
    KeyframeId,
};
use craft::ui::contract::{Bind, Gap, Props as _, Show as _, ShowContainer as _};
use craft::ui::layout_components::Stack;
use craft::ui::runtime::env::Env;
use filmcraft_engine::UndoMark;
use filmcraft_project::{ClipId, HandleSide as MediaSide, Keyframe, Limb, Param, ParamKind, ParamValue, TrackItem};
use filmcraft_time::{TICKS_PER_SECOND, Tick};
use serde_json::{Value, json};

use super::{ParamAt, keys, rows, timeline_time_of};
use crate::{FilmcraftApp, state::KeyframeRef};

/// What a graph's curves were when it last showed: the range that fits them, how many steps Redo had, and the document
/// they are of, whose ids another project gives to its own clips.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fitted {
    range: (f64, f64),
    redo: usize,
    epoch: u64,
}

impl Fitted {
    fn id(range_key: &str) -> egui::Id {
        egui::Id::unique(("effect controls graph fit", range_key))
    }

    /// Whether Undo has just changed the curves: a graph that widened to a curve now taken back fits the ones there are.
    /// Any other change of the curves leaves the range, which only widens.
    fn undone(self, before: Option<Self>) -> bool {
        before.is_some_and(|before| self.redo > before.redo && self.range != before.range)
    }
}

fn components(value: &ParamValue) -> Vec<f64> {
    match value {
        ParamValue::Float(v) => vec![*v],
        ParamValue::Vec2(v) => vec![v.x, v.y],
        _ => Vec::new(),
    }
}

/// What names the parameter `at` in a command.
fn params_of(at: ParamAt<'_>) -> Value {
    let mut params = json!({"clip": at.clip.0, "effect": at.idx, "param": at.pd.id});
    if let Some(mask) = at.mask {
        params["mask"] = json!(mask);
    }
    params
}

/// A drag of a keyframe or a limb in a graph. Each pass puts the project back to `before` and makes the edit anew from
/// the parameter the drag began with, so the curve and the picture follow the pointer and the drag is one undo step.
#[derive(Clone, Debug)]
pub(crate) struct GraphDrag {
    before: UndoMark,
    /// The history after the drag's own last edit: any other step on top is someone else's, and stays.
    after: UndoMark,
    param: Param,
    /// The last pass's edits: a pointer that rests makes none.
    edits: Vec<Value>,
    /// The effect (its clip and index) whose Position had one set of keyframes for X and Y when the drag began.
    linked: Option<(ClipId, usize)>,
}

impl GraphDrag {
    /// Whether the drag began while X and Y of effect `idx` of `clip` had one set of keyframes: its first edit can give
    /// them their own.
    pub(super) fn began_linked(&self, clip: ClipId, idx: usize) -> bool {
        self.linked == Some((clip, idx))
    }
}

/// Runs one pass of a drag in the graph of `param`, the parameter `at`: `edits` are the keyframe edits that take the
/// parameter from how it was to where the pointer is, made as one.
fn follow<V>(app: &mut FilmcraftApp, event: &DragEvent<V>, at: ParamAt<'_>, param: &Param, edits: impl FnOnce(&Param, &V) -> Vec<Value>) {
    let value = match event {
        DragEvent::Begin(_) => {
            let mark = app.session.undo_mark();
            let linked = at.e.param("position").is_some_and(|point| !point.is_separated()).then_some((at.clip, at.idx));
            app.graph_drag = Some(GraphDrag { before: mark, after: mark, param: param.clone(), edits: Vec::new(), linked });
            return;
        }
        DragEvent::Update(value) | DragEvent::Commit(value) | DragEvent::Set(value) => Some(value),
        DragEvent::Cancel => None,
        _ => return,
    };
    let mut drag = app.graph_drag.take().filter(|_| !matches!(event, DragEvent::Set(_)));
    let edits = value.map_or_else(Vec::new, |value| edits(drag.as_ref().map_or(param, |drag| &drag.param), value));
    if drag.as_ref().is_none_or(|drag| drag.edits != edits) {
        if let Some(drag) = &mut drag {
            if app.session.undo_mark() == drag.after {
                app.session.revert_to(drag.before);
            } else {
                drag.before = app.session.undo_mark();
            }
        }
        if !edits.is_empty() {
            let mut params = params_of(at);
            params["keys"] = json!(edits);
            if let Err(error) = app.session.execute("effects.setKeyframe", params) {
                app.ui.status = error.to_string();
            }
        }
        // only here: a pass that edits nothing leaves a step someone else made on top for what it is
        if let Some(drag) = &mut drag {
            (drag.after, drag.edits) = (app.session.undo_mark(), edits);
        }
    }
    if matches!(event, DragEvent::Update(_)) {
        app.graph_drag = drag;
    }
}

/// Where the limb of `key` on its media side `side` ends in the graph. In a speed graph a limb lies level at its speed.
fn limb_end(it: &TrackItem, key: &Keyframe, value: f64, side: MediaSide, limb: Limb, speed: bool) -> (Tick, f64) {
    let toward = if side == MediaSide::Out { 1 } else { -1 };
    let end = timeline_time_of(it, key.time + Tick(limb.length.0 * toward));
    (end, if speed { limb.slope } else { value + limb.slope * limb.length.seconds() * toward as f64 })
}

/// The media side of the limb the lane shows on `side`: a reversed clip plays the limb after a keyframe before it.
fn media_side(it: &TrackItem, side: HandleSide) -> MediaSide {
    if (side == HandleSide::Out) != it.reverse { MediaSide::Out } else { MediaSide::In }
}

/// The edit of the keyframe at `index` of `param` that puts the end of its limb where `moved` has it: on the limb's own
/// side of the keyframe, and no further than the next one there.
fn limb_edit(it: &TrackItem, param: &Param, index: usize, moved: &HandleMove, speed: bool) -> Option<Value> {
    let key = param.keyframes.get(index)?;
    let value = key.value.as_f64().unwrap_or(0.0);
    let side = media_side(it, moved.side);
    let next = if side == MediaSide::Out { index.checked_add(1)? } else { index.checked_sub(1)? };
    let gap = (param.keyframes.get(next)?.time - key.time).abs();
    let away = (moved.time - timeline_time_of(it, key.time)).0 * if moved.side == HandleSide::Out { 1 } else { -1 };
    let length = Tick((away as f64 * it.speed.abs()).round() as i64).min(gap).max(Tick(1));
    let slope = if speed { moved.value } else { (moved.value - value) / length.seconds() * if side == MediaSide::Out { 1.0 } else { -1.0 } };
    let mode = if moved.broken {
        "split"
    } else if moved.rejoin {
        "join"
    } else {
        "keep"
    };
    Some(edit(key.time, "handle", json!({"side": side_id(side), "length": length.0, "slope": slope, "mode": mode})))
}

/// The name of a limb's side in a command.
fn side_id(side: MediaSide) -> &'static str {
    if side == MediaSide::Out { "out" } else { "in" }
}

/// The limbs of the keyframe at `index`, with their media sides.
fn limbs(param: &Param, index: usize) -> impl Iterator<Item = (MediaSide, Limb)> {
    [MediaSide::Out, MediaSide::In].into_iter().filter_map(move |side| Some((side, param.limb(index, side)?)))
}

/// The velocity between each two samples, `secs` apart (in media order): a scalar's slope, or a point's speed. A
/// reversed clip plays the samples backwards, so a scalar's slope flips sign on the timeline; a speed has no direction.
fn velocities(vals: &[Vec<f64>], secs: &[f64], reverse: bool) -> Vec<f64> {
    let direction = if reverse { -1.0 } else { 1.0 };
    vals.windows(2)
        .zip(secs)
        .map(|(w, secs)| {
            let (Some(a), Some(b)) = (w.first(), w.get(1)) else { return f64::NAN };
            let secs = secs.max(1e-9);
            let d: Vec<f64> = a.iter().zip(b).map(|(a, b)| (b - a) / secs).collect();
            match d.as_slice() {
                [v] => v * direction,
                _ => d.iter().map(|v| v * v).sum::<f64>().sqrt(),
            }
        })
        .collect()
}

/// Where a graph samples its clip, as fractions of it: `n` steps over the whole clip, and up to `n` over the part
/// `shown` when that is not all of it, so a zoomed curve is as smooth as a fitted one. Those are no shorter than
/// `frame`, reaching past a part that is shorter: a value that jumps has no speed of its own, and one measured over
/// less than a frame would dwarf the graph.
fn samples_at(n: usize, (from, to): (f64, f64), frame: f64) -> Vec<f64> {
    let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
    let mut at: Vec<f64> = (0..=n).map(|i| i as f64 / n as f64).collect();
    let span = to - from;
    let steps = (n as f64).min((span / frame).floor()).max(1.0);
    let step = (span / steps).max(frame);
    if span > 0.0 && step < 1.0 / n as f64 {
        let start = (from - (step * steps - span) / 2.0).clamp(0.0, (1.0 - step * steps).max(0.0));
        let end = start + step * steps;
        at.retain(|f| *f < start - step || *f > end + step);
        at.extend((0..=steps as usize).map(|i| start + step * i as f64));
        at.sort_by(f64::total_cmp);
    }
    at
}

/// How many steps of `n` to measure a speed in over a whole clip: as [`samples_at`], none shorter than `frame`.
fn speed_steps(n: usize, frame: f64) -> usize {
    n.min((1.0 / frame) as usize).max(1)
}

/// Fills one detail cell with the parameter's inline graph or its range labels.
pub(crate) fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, cell: Cell, at: ParamAt<'_>, speed: bool) {
    let ParamAt { clip, it, idx, e, mask, pd } = at;
    let Some((_, param)) = super::shown_param(e, mask, pd.id) else { return };
    let param = param.as_ref();
    // a point has one curve, its speed along the path; the limbs of a number stand on its value
    let point = matches!(param.value, ParamValue::Vec2(_));
    let limbed = point == speed;
    let pkey = mask.map_or_else(|| pd.id.to_owned(), |m| format!("mask{m}.{}", pd.id));
    let range_key = format!("{}:{speed}", rows::graph_key(clip, idx, &pkey));
    let n = (ui.available_width() / 2.0).max(8.0) as usize;
    let duration = it.duration.0.max(1) as f64;
    let rate = it.speed.abs().max(1e-6);
    let media = |f: f64| it.source_in + Tick((f * duration * rate) as i64);
    let shown = craft::timeline::ui::time_axis(&Env::of(ui).view()).filter(|_| cell == Cell::DetailLane).map_or((0.0, 1.0), |axis| {
        let fraction = |x: f32| (axis.tick_at(x, 0.0) - it.start).0 as f64 / duration;
        let (from, to) = (fraction(0.0), fraction(ui.available_width()));
        if it.reverse { (1.0 - to, 1.0 - from) } else { (from, to) }
    });
    let frame = app.session.sequence_rate().frame_duration().0 as f64 / duration;
    let sampled = samples_at(if speed { speed_steps(n, frame) } else { n }, shown, frame);
    let vals: Vec<Vec<f64>> = sampled.iter().map(|f| components(&param.value_at(media(*f)))).collect();
    let secs: Vec<f64> = sampled.iter().zip(sampled.iter().skip(1)).map(|(a, b)| (b - a) * duration * rate / TICKS_PER_SECOND as f64).collect();
    let velocity = velocities(&vals, &secs, it.reverse);
    let vmax = velocity.iter().filter(|v| v.is_finite()).fold(1e-6_f64, |a, v| a.max(v.abs())) * 1.15;
    let mut range = app.ui.graph_ranges.get(&range_key).copied().unwrap_or_default();
    range.mode = if speed { GraphMode::Speed } else { GraphMode::Value };
    // The graphs of a kind have one height. While a grip is dragged the new one is its own graph's alone: the graphs above
    // would push the grip away from the pointer.
    let dragged = egui::Id::unique("effect controls graph height");
    let own = ui.data(|d| d.get_temp::<(String, f32)>(dragged)).filter(|(graph, _)| *graph == range_key).map(|(_, height)| height);
    let mut height = GraphResize::height(ui, range.mode, own.unwrap_or(app.ui.graph_heights[usize::from(speed)]));
    if cell == Cell::DetailList {
        // The graph's scale beside it: its name and the legend of its curves, and the ends of its range.
        let scale = if speed {
            // zooming in finds higher speeds, which the graph has widened to
            let top = app.ui.graph_ranges.get(&range_key).map_or(vmax, |range| range.high.abs().max(range.low.abs()));
            GraphScale::new(tl!("Velocity"), range.mode, tlf!("{v}/s", v = format!("{top:.1}")))
        } else {
            let decimals = if let ParamKind::Float { decimals, .. } = pd.kind { decimals as usize } else { 1 };
            let legend = if components(&param.value).len() == 2 { vec![tl!("X").to_owned(), tl!("Y").to_owned()] } else { Vec::new() };
            GraphScale::new(tl!("Value"), range.mode, format!("{:.*}", decimals, range.high)).low(format!("{:.*}", decimals, range.low)).legend(legend)
        };
        // the lane knows the curves; its first pass comes before there is anything to scale, also for a graph whose
        // place another effect had, or another project
        let fitted = ui
            .data(|d| d.get_temp::<Fitted>(Fitted::id(&range_key)))
            .filter(|fitted| fitted.epoch == app.session.document_epoch && app.ui.graph_ranges.contains_key(&range_key));
        let scale = scale.plot_height(height).automation_key(format!("effectControls.{}.graph.{}", pd.id, if speed { "velocityScale" } else { "scale" }));
        match fitted {
            Some(fitted) => {
                scale.scales(Bind::bound(&mut range), fitted.range).show(ui);
                app.ui.graph_ranges.insert(range_key, range);
            }
            None => _ = scale.show(ui),
        }
        return;
    }
    if cell != Cell::DetailLane {
        return;
    }

    let refs: Vec<KeyframeRef> =
        param.keyframes.iter().map(|k| KeyframeRef { clip: clip.0, effect: idx, param: pd.id.to_string(), mask, time: k.time }).collect();
    let ids: Vec<KeyframeId> = refs.iter().map(keys::key_id).collect();
    let selected = keys::selection(app);
    let count = components(&param.value).len();
    let mut curves = Vec::new();
    for dimension in 0..if speed { 1 } else { count } {
        let samples = if speed {
            velocity
                .iter()
                .zip(sampled.iter().zip(sampled.iter().skip(1)))
                .filter(|(v, _)| v.is_finite())
                .map(|(v, (a, b))| (timeline_time_of(it, media((a + b) / 2.0)), *v))
                .collect()
        } else {
            vals.iter().zip(&sampled).filter_map(|(v, f)| v.get(dimension).filter(|v| v.is_finite()).map(|v| (timeline_time_of(it, media(*f)), *v))).collect()
        };
        let graph_keys = if speed && !limbed {
            Vec::new()
        } else {
            param
                .keyframes
                .iter()
                .enumerate()
                .filter_map(|(i, key)| {
                    let value = if speed { limbs(param, i).next()?.1.slope } else { *components(&key.value).get(dimension)? };
                    if !value.is_finite() {
                        return None;
                    }
                    let at = timeline_time_of(it, key.time);
                    // Keyed by the key's media ticks, and by its dimension where the value has more than one.
                    let tail = match (count, dimension) {
                        _ if speed => format!("{}.speed", key.time.0),
                        (1, _) => key.time.0.to_string(),
                        (_, 0) => format!("{}.x", key.time.0),
                        _ => format!("{}.y", key.time.0),
                    };
                    let mut g = GraphKey::new(ids[i], at, value, keys::interpolation(key.interp)).key(tail);
                    if limbed {
                        let end = |side| {
                            let side = media_side(it, side);
                            param.limb(i, side).map(|limb| limb_end(it, key, value, side, limb, speed))
                        };
                        (g.in_handle, g.out_handle) = (end(HandleSide::In), end(HandleSide::Out));
                    }
                    Some(g)
                })
                .collect()
        };
        // The curves take the inks of the app's graph scheme (`GraphInks`), and read with the parameter's decimals.
        let mut graph_curve = GraphCurve::new(dimension as u64, pd.label, samples, graph_keys);
        if let ParamKind::Float { decimals, .. } = pd.kind {
            graph_curve = graph_curve.decimals(decimals);
        }
        curves.push(graph_curve);
    }
    // while a graph is dragged none of them rescales: the velocity's follows the value's curve too
    let held = app.graph_drag.is_some() && ui.input(|i| i.pointer.any_down());
    // A graph shown for the first time starts at its curves' own range, which it then widens and holds until Undo takes
    // back what it widened to, or until the user scales it by its scale.
    let fitted =
        Fitted { range: craft::timeline::ui::auto_range(&curves, range.mode), redo: app.session.history.redo.len(), epoch: app.session.document_epoch };
    let kept = Fitted::id(&range_key);
    let before = ui.data(|d| d.get_temp::<Fitted>(kept));
    if !held {
        ui.data_mut(|d| d.insert_temp(kept, fitted));
    }
    let other_project = before.is_some_and(|before| before.epoch != fitted.epoch);
    if !app.ui.graph_ranges.contains_key(&range_key) || other_project || range.auto_zoom && !held && fitted.undone(before) {
        (range.low, range.high) = fitted.range;
        range.auto_zoom = true;
    }
    // read before the editor runs: its plot takes the clicks
    let double = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary).then(|| i.pointer.interact_pos()).flatten());
    let shown = Stack::new().fill_width().gap(Gap::None).show(ui, |ui, _| {
        let output = GraphEditor::new(rows::param_label(pd), Bind::bound(&mut range), &curves, &selected)
            .layout(GraphLayout::Inline)
            .live(true)
            .hold_range(held)
            .plot_height(height)
            .automation_key(format!("effectControls.{}.graph", pd.id))
            .show(ui);
        let grip = format!("effectControls.{}.graph.{}", pd.id, if speed { "velocityHeight" } else { "height" });
        let resized = GraphResize::new(tl!("Graph Height"), Bind::bound(&mut height)).automation_key(grip).show(ui);
        (output, resized.events)
    });
    let Some((output, resized)) = shown.inner else { return };
    for event in &resized {
        match event {
            EditEvent::Update { .. } => {
                ui.data_mut(|d| d.insert_temp(dragged, (range_key.clone(), height)));
            }
            EditEvent::Begin { .. } => {}
            // it ended: an Escape leaves the graphs as they were
            _ => ui.data_mut(|d| d.remove::<(String, f32)>(dragged)),
        }
        if matches!(event, EditEvent::Commit { .. } | EditEvent::Set { .. }) {
            app.ui.graph_heights[usize::from(speed)] = height;
        }
    }
    app.ui.graph_ranges.insert(range_key, range);
    if !speed {
        insert_on_double_click(app, ui, double, &output.response, at, &curves, range);
    }
    if let Some(change) = &output.selection {
        keys::select(app, change, &refs);
    }
    if let Some(event) = &output.keys_moved {
        let moved: Vec<usize> = (0..param.keyframes.len()).filter(|i| ids.get(*i).is_some_and(|id| selected.contains(id))).collect();
        move_values(app, event, at, &moved, speed);
    }
    if let Some(event) = &output.handle_moved {
        follow(app, event, at, param, |param, moved: &HandleMove| {
            let index = ids.iter().position(|id| *id == moved.key);
            index.and_then(|index| limb_edit(it, param, index, moved, speed)).into_iter().collect()
        });
    }
    if let Some(id) = output.context_held
        && let Some(i) = ids.iter().position(|key| *key == id)
    {
        keys::key_menu(app, ui, &output.response, &refs[i], param.keyframes[i].interp);
    }
}

/// One of the `keys` of `effects.setKeyframe`: it sets `name` of the keyframe at `time`.
fn edit(time: Tick, name: &str, value: Value) -> Value {
    json!({"mediaTime": time.0, name: value})
}

/// Moves the keyframes at the places `keys` of the parameter `at` together, as `event` of a drag says: their values on
/// one curve, or on the velocity graph (`speed`) their speed.
pub(super) fn move_values(app: &mut FilmcraftApp, event: &DragEvent<GraphKeyMove>, at: ParamAt<'_>, keys: &[usize], speed: bool) {
    let Some((_, param)) = super::shown_param(at.e, at.mask, at.pd.id) else { return };
    follow(app, event, at, param.as_ref(), |param, moved: &GraphKeyMove| {
        let mut edits = Vec::new();
        for (i, key) in keys.iter().filter_map(|i| Some((*i, param.keyframes.get(*i)?))) {
            if speed {
                // joined limbs have one speed, and moving the one moves both; each reaches as far as it did
                for (side, limb) in limbs(param, i).take(if key.split { 2 } else { 1 }) {
                    let slope = (limb.slope + moved.delta_value).max(0.0);
                    edits.push(edit(key.time, "handle", json!({"side": side_id(side), "slope": slope})));
                }
                continue;
            }
            let mut values = components(&key.value);
            if let Some(value) = values.get_mut(moved.curve as usize) {
                *value += moved.delta_value;
                if let ParamKind::Float { min, max, .. } = at.pd.kind {
                    *value = (*value).clamp(min, max);
                }
                edits.push(edit(key.time, "value", if values.len() == 1 { json!(values[0]) } else { json!(values) }));
            }
        }
        edits
    });
}

/// A double-click on the value graph's empty plot adds a keyframe there, or sets the one at that frame: on a frame
/// inside the clip, so the keyframe navigator reaches it, or on an audio sample for an audio clip while Edit Audio
/// Between Frames is on. The keyframe at that frame can stand beside it and stays at its own time. A point is one
/// keyframe: the curve nearer the pointer takes the pointer's value, the other coordinate keeps the value the changed
/// keyframe has, or for a new one the value sampled at that time.
fn insert_on_double_click(
    app: &mut FilmcraftApp,
    ui: &egui::Ui,
    double: Option<egui::Pos2>,
    response: &egui::Response,
    at: ParamAt<'_>,
    curves: &[GraphCurve],
    range: GraphRange,
) {
    let ParamAt { clip, it, e, mask, pd, .. } = at;
    let plot = response.rect;
    let Some(pos) = double else { return };
    if !plot.contains(pos) || !ui.rect_contains_pointer(plot) {
        return;
    }
    let Some(axis) = craft::timeline::ui::time_axis(&Env::of(ui).view()) else { return };
    // The plot's value scale, as the inline graph draws it: its range widened to its curves, unless the user scaled it.
    let auto = if range.auto_zoom { craft::timeline::ui::auto_range(curves, range.mode) } else { (range.low, range.high) };
    let (low, high) = (range.low.min(auto.0), range.high.max(auto.1));
    let span = (high - low).max(f64::EPSILON);
    let height = f64::from(plot.height().max(f32::EPSILON));
    let y_of = |v: f64| plot.bottom() - ((v - low) / span * height) as f32;
    let v_of = |y: f32| low + f64::from(plot.bottom() - y) / height * span;
    // A double-click on a key picks the key; only the empty plot adds one.
    let reach = Env::of(ui).hit_reach();
    if curves.iter().flat_map(|c| &c.keys).any(|k| (egui::pos2(axis.x_of(k.time, plot.left()), y_of(k.value)) - pos).length() <= reach) {
        return;
    }
    let samples = crate::panels::timeline::key_grid(app, &[clip]);
    let rate = samples.unwrap_or_else(|| app.session.sequence_rate());
    let mut timeline = rate.snap_nearest(axis.tick_at(pos.x, plot.left())).max(it.start);
    if timeline >= it.end() {
        timeline = rate.snap((it.end() - Tick(1)).max(it.start));
    }
    let Some((_, param)) = super::shown_param(e, mask, pd.id) else { return };
    let here = if samples.is_none() { it.key_clock(timeline, rate).here(&param) } else { None };
    // The curves where the pointer is, and what the command starts from: the keyframe it changes, which can stand beside
    // the frame with another value, or the curves where it stores a new one.
    let sampled = components(&param.value_at(it.effect_time_at(timeline)));
    let own = here.and_then(|media| param.keyframes.iter().find(|k| k.time == media));
    let mut set = own.map_or_else(|| sampled.clone(), |key| components(&key.value));
    let value = match sampled.len() {
        0 | 1 => json!(v_of(pos.y)),
        _ if sampled.iter().chain(&set).all(|v| v.is_finite()) => {
            let nearest = sampled.iter().enumerate().min_by(|(_, a), (_, b)| (y_of(**a) - pos.y).abs().total_cmp(&(y_of(**b) - pos.y).abs())).map(|(i, _)| i);
            if let Some(slot) = nearest.and_then(|i| set.get_mut(i)) {
                *slot = v_of(pos.y);
            }
            json!(set)
        }
        // An automatic (NaN) coordinate has no JSON form: the keyframe takes the sampled point.
        _ => {
            if here.is_none() && !param.has_keyframe_at(it.effect_time_at(timeline)) {
                let mut body = params_of(at);
                body["time"] = json!(timeline.0);
                if let Err(error) = app.session.execute("effects.addKeyframe", body) {
                    app.ui.status = error.to_string();
                }
            }
            return;
        }
    };
    // Insert or update: both commands refuse a number outside the hard range of a parameter with one number.
    let mut body = params_of(at);
    body["value"] = value;
    let command = match here {
        Some(media) => {
            body["mediaTime"] = json!(media.0);
            "effects.setKeyframe"
        }
        None => {
            (body["time"], body["keyframe"]) = (json!(timeline.0), json!(true));
            "effects.setParam"
        }
    };
    if let Err(error) = app.session.execute(command, body) {
        app.ui.status = error.to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::{samples_at, speed_steps, velocities};

    /// Zoomed in, the part shown is sampled as finely as a whole clip is, but never within a frame; the rest keeps its own.
    #[test]
    fn a_zoomed_graph_samples_the_part_it_shows() {
        let whole = samples_at(100, (0.0, 1.0), 1e-9);
        assert_eq!(whole.len(), 101);
        let gaps = |at: &[f64]| at.windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
        for (shown, frame) in [((0.5, 0.51), 1e-9), ((0.0, 0.01), 1e-9), ((0.99, 1.0), 1e-9), ((0.5, 0.51), 0.001), ((0.5, 0.5001), 0.001)] {
            let zoomed = samples_at(100, shown, frame);
            let inside = zoomed.iter().filter(|f| (shown.0..=shown.1).contains(*f)).count();
            assert!(inside >= 2 || frame > shown.1 - shown.0, "{shown:?} {frame}: {inside}");
            assert!(zoomed.iter().any(|f| *f <= shown.0) && zoomed.iter().any(|f| *f >= shown.1), "{shown:?} {frame}: samples reach both its ends");
            assert!(frame > 1e-4 || inside >= 100, "{shown:?} {frame}: {inside}");
            assert_eq!((zoomed.first(), zoomed.last()), (Some(&0.0), Some(&1.0)), "{shown:?}");
            let least = ((shown.1 - shown.0) / 100.0).max(frame);
            assert!(gaps(&zoomed) > least * 0.999, "{shown:?} {frame}: no two within a frame, {}", gaps(&zoomed));
        }
    }

    /// A value that jumps (a Hold keyframe) shows no more speed zoomed in than the jump over one frame, however short
    /// the clip, however little of it shows and on whichever side of the jump that is.
    #[test]
    fn zooming_in_does_not_exaggerate_the_speed_of_a_jump() {
        let rate = 24.0;
        for clip in [240.0, 24.0, 23.5, 2.0] {
            let frame = 1.0 / clip;
            let peak = |shown: (f64, f64), jump: f64| {
                let at = samples_at(speed_steps(100, frame), shown, frame);
                let vals: Vec<Vec<f64>> = at.iter().map(|f| vec![if *f < jump { 0.0 } else { 100.0 }]).collect();
                let secs: Vec<f64> = at.windows(2).map(|w| (w[1] - w[0]) * clip / rate).collect();
                velocities(&vals, &secs, false).into_iter().fold(0.0, f64::max)
            };
            let by_frame = 100.0 * rate;
            for jump in [0.002, 0.4, 0.5001, 0.998] {
                let fitted = peak((0.0, 1.0), jump);
                assert!(fitted > 0.0 && fitted <= by_frame * 1.001, "{clip} frames, jump at {jump}: {fitted}");
                for frames in [0.1, 0.5, 1.0, 1.5, 2.5, 20.0] {
                    for before in [-0.05, 0.0, 0.05, 0.5, 1.0, 1.05] {
                        let from = jump - before * frames * frame;
                        let zoomed = peak((from, from + frames * frame), jump);
                        assert!(zoomed <= by_frame * 1.001, "{clip} frames, jump at {jump}, {frames} from {from}: {zoomed}, over {by_frame}");
                        assert!(zoomed > 0.0 || !(0.01..0.99).contains(&before), "{clip} frames, jump at {jump}, {frames} from {from}: it shows");
                    }
                }
            }
        }
    }

    #[test]
    fn a_reversed_clip_flips_a_scalars_velocity_and_keeps_a_speed() {
        let rising = vec![vec![0.0], vec![10.0]];
        assert_eq!(velocities(&rising, &[1.0], false), vec![10.0]);
        assert_eq!(velocities(&rising, &[1.0], true), vec![-10.0], "played backwards, the value falls");
        let point = vec![vec![0.0, 0.0], vec![3.0, 4.0]];
        assert_eq!(velocities(&point, &[1.0], true), vec![5.0], "a point's speed stays positive");
    }
}
