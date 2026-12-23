//! Clip / Track Fx Editor windows: graphical editors for the audio effects that need one
//! (Parametric Equalizer curve, Graphic Equalizer 10/20/30 bands, Multiband Compressor,
//! Dynamics). Opened from Effect Controls ("Custom Setup ▸ Edit…") and from a track's effect
//! slot in the Audio Track Mixer, where every other insert gets a generic editor with one control
//! per parameter (`fxEditor.<fx>.choice.<param>` for choices).
//!
//! Curves are computed by the real DSP (`render::audio_fx::configured` →
//! `AudioEffect::response_db` / `transfer_db`), so what is drawn is what is heard. Gestures
//! update the engine while held and commit as one undo step.
//!
//! Automation ids (`<fx>` = effect id): `fxEditor.<fx>.plot`, `fxEditor.<fx>.node.<band>` (EQ
//! nodes: hp, low, b1, b2, mid, b4, b5, high, lp), `fxEditor.<fx>.toggle.<param>` (on/off,
//! solo, bypass…), `fxEditor.<fx>.param.<param>` (sliders), `fxEditor.<fx>.xo.thumb.0…2` (crossover
//! handles), `fxEditor.<fx>.reset`, `fxEditor.<fx>.close`.

use std::sync::{Arc, Weak};

use filmcraft_engine::effect_order::{moved_places, new_place, places_between};
use filmcraft_project::{ClipId, EffectInstance, ParamKind, ParamValue, Project, TrackId};
use filmcraft_time::Tick;
use serde_json::{Value, json};

use crate::FilmcraftApp;
use crate::panels::effect_controls::keys::states_since;
use crate::value_edit::{Proposed, keep, moment};

/// What an editor window edits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FxTarget {
    /// Clip effect `index` of clip `clip` (Clip Fx Editor).
    Clip { clip: u64, index: usize },
    /// Insert `slot` of mixer strip `strip` (track id; Track Fx Editor).
    Insert { strip: u64, slot: usize },
}

/// Effects that have a graphical editor.
pub fn has_editor(effect: &str) -> bool {
    matches!(effect, "parametric_eq" | "graphic_eq" | "graphic_eq_20" | "graphic_eq_30" | "multiband_compressor" | "dynamics_rack")
}

/// Whether the Track Fx Editor can edit `effect` as a mixer insert: a graphical editor, or the
/// generic one for any effect with parameters (inserts have no Effect Controls rows, #1758).
pub fn can_edit_insert(effect: &str) -> bool {
    has_editor(effect) || generic_params(effect).next().is_some()
}

/// The parameters the generic editor shows: numbers, switches and choices.
fn generic_params(effect: &str) -> impl Iterator<Item = &'static filmcraft_project::ParamDef> {
    filmcraft_project::find_effect(effect)
        .into_iter()
        .flat_map(|d| d.params.iter())
        .filter(|p| matches!(p.kind, ParamKind::Float { .. } | ParamKind::Bool | ParamKind::Choice(_)))
}

/// The editor dialog the host keeps open for a target.
pub(crate) struct FxEditorDialog {
    /// A clip target's `index` is kept on the effect by [`follow`].
    target: FxTarget,
    /// The dialog's id key, fixed when it opens (a clip effect's index can change while it is open).
    key: String,
    /// Clip targets: the effect the window edits, found again when effects before it come or go.
    anchor: Option<Anchor>,
    /// Clip targets: the clip's effects and the revision they were last seen at, to follow a change of their order.
    effects: Vec<EffectInstance>,
    seen: u64,
    /// Clip targets: the project they were last seen in, to follow the history steps made since.
    project: Weak<Project>,
    view: Option<FxView>,
    edits: Vec<FxEdit>,
    /// The insert lane held by a drag whose release has not been seen.
    grabbed: Option<String>,
}

/// Takes the edits `dialog` reported, noting which insert lane they leave held.
fn take_edits(dialog: &mut FxEditorDialog) -> Vec<(FxTarget, FxEdit)> {
    use craft::behavior::EditEvent;

    let edits = std::mem::take(&mut dialog.edits);
    if let FxTarget::Insert { slot, .. } = dialog.target {
        for edit in edits.iter().filter(|edit| edit.lane && edit.node.is_none()) {
            match edit.event {
                EditEvent::Begin { .. } => dialog.grabbed = Some(format!("fx.{slot}.{}", edit.pid)),
                EditEvent::Commit { .. } | EditEvent::Cancel { .. } => dialog.grabbed = None,
                _ => {}
            }
        }
    }
    edits.into_iter().map(|edit| (dialog.target.clone(), edit)).collect()
}

/// A clip effect told apart from its neighbours without its list position, which changes when
/// effects are inserted or removed before it (Essential Sound adds its own ahead of the user's): the
/// effect id, whether Essential Sound manages it, and how many alike come before it.
struct Anchor {
    effect: String,
    essential: bool,
    nth: usize,
}

impl Anchor {
    fn matches(&self, e: &EffectInstance) -> bool {
        e.effect == self.effect && e.essential == self.essential
    }

    /// The anchor of effect `index` in `effects`.
    fn of(effects: &[EffectInstance], index: usize) -> Option<Self> {
        let e = effects.get(index)?;
        let probe = Self { effect: e.effect.clone(), essential: e.essential, nth: 0 };
        let nth = effects.iter().take(index).filter(|o| probe.matches(o)).count();
        Some(Self { nth, ..probe })
    }

    /// Where the anchored effect is in `effects` now.
    fn find(&self, effects: &[EffectInstance]) -> Option<usize> {
        effects.iter().enumerate().filter(|(_, e)| self.matches(e)).nth(self.nth).map(|(i, _)| i)
    }
}

struct FxView {
    inst: EffectInstance,
    mt: Tick,
    place: String,
    /// What the view was built from: the document revision, the media time and the live mix's
    /// holds revision (an insert drag moves only the holds).
    /// The last says whether a dragged control's proposal stands in `inst`.
    inputs: (u64, Tick, u64, bool),
    /// The curves' revision, bumped whenever `inputs` change.
    revision: u64,
}

struct FxEdit {
    pid: String,
    event: craft::behavior::EditEvent<f64>,
    lane: bool,
    boolean: bool,
    choice: bool,
    node: Option<NodeEdit>,
}

struct NodeEdit {
    prefix: String,
    gain: Option<craft::behavior::EditEvent<f64>>,
}

impl craft::ui::dialog::StackDialog for FxEditorDialog {
    type Result = ();

    fn id(&self) -> craft::ui::dialog::DialogId {
        craft::ui::dialog::dialog_id(("fxEditor", &self.key))
    }

    fn instance(&self) -> Option<craft::ui::dialog::DialogId> {
        Some(self.id())
    }

    fn modeless(&self) -> bool {
        true
    }

    fn show(&mut self, ui: &mut egui::Ui, _stack: &craft::ui::dialog::DialogStack) -> Option<craft::ui::dialog::DialogResult<Self::Result>> {
        use craft::ui::contract::{Props as _, ShowContainer as _};
        use craft::ui::dialog::{Dialog, DialogResult};
        use craft::ui::sections::{DialogRole, FooterButton};

        let view = self.view.as_ref()?;
        let name = view.inst.def().map_or(tl!("Effect"), |def| crate::i18n::t(def.name));
        let kind = if matches!(self.target, FxTarget::Clip { .. }) { tl!("Clip Fx Editor") } else { tl!("Track Fx Editor") };
        let title = format!("{kind} - {name}: {}", view.place);
        let owner = format!("fxEditor.{}", view.inst.effect);
        let shown = Dialog::new(title)
            .id_salt(self.key.clone())
            .automation_key(owner)
            .modeless()
            // A tool window beside the edit, as production's floating editor: opening it leaves the focus where it
            // was, so no value field opens with its text selected.
            .initial_focus(craft::ui::runtime::focus::Initial::Keep)
            .resizable(false)
            .buttons([FooterButton::new(tl!("Close"), DialogRole::Cancel).key("close")])
            .show(ui, |ui, _| match view.inst.effect.as_str() {
                "parametric_eq" => hosted_parametric(ui, view, &mut self.edits),
                "graphic_eq" | "graphic_eq_20" | "graphic_eq_30" => hosted_graphic(ui, view, &mut self.edits),
                "dynamics_rack" => hosted_dynamics(ui, view, &mut self.edits),
                "multiband_compressor" => hosted_multiband(ui, view, &mut self.edits),
                _ => hosted_generic(ui, view, &mut self.edits),
            });
        shown.output.closed.map(|_| DialogResult::Ok(()))
    }
}

/// An editor's parameter row on one line, as production's: the parameter's name in the form's label column, then the
/// slider and its number field.
fn slider_row<'a>(ui: &mut egui::Ui, label: &str, field: impl Fn() -> craft::ui::form::SliderField<'a>) -> Option<craft::ui::contract::EditResponse<f64>> {
    use craft::ui::contract::{Show as _, ShowContainer as _};
    use craft::ui::form::{Field, SliderFieldLayout};
    Field::new(label.to_owned()).show(ui, |ui, _| field().layout(SliderFieldLayout::Inline).show(ui).edit).inner
}

fn hosted_field(ui: &mut egui::Ui, view: &FxView, edits: &mut Vec<FxEdit>, pid: &str, label: &str, log: bool) {
    use craft::ui::contract::{Bind, Props as _};
    use craft::ui::form::{FieldDecimals, SliderField};
    use craft::ui::value_drag::SliderScale;
    let Some(ParamKind::Float { min, max, unit, decimals, .. }) = view.inst.def().and_then(|def| def.param(pid)).map(|def| &def.kind) else { return };
    let value = view.inst.f64_at(pid, view.mt);
    let field = || {
        let field = SliderField::new(label.to_owned(), Bind::given(value), *min..=*max)
            .select_on_focus()
            .unit((*unit).to_owned())
            .typed_decimals(2)
            .field_decimals(FieldDecimals::Fixed(usize::from(*decimals)))
            .automation_key(format!("fxEditor.{}.param.{pid}", view.inst.effect));
        if log && *min > 0.0 { field.scale(SliderScale::Log) } else { field }
    };
    edits.extend(slider_row(ui, label, field).into_iter().flat_map(|out| out.events).map(|event| FxEdit {
        pid: pid.to_owned(),
        event,
        lane: true,
        boolean: false,
        choice: false,
        node: None,
    }));
}

fn hosted_toggle(ui: &mut egui::Ui, view: &FxView, edits: &mut Vec<FxEdit>, pid: &str, label: &str) {
    use craft::ui::buttons::ToggleButton;
    use craft::ui::contract::{Bind, Props as _, Show as _};
    let value = view.inst.f64_at(pid, view.mt) >= 0.5;
    let key = format!("fxEditor.{}.toggle.{pid}", view.inst.effect);
    let events = ToggleButton::new(label.to_owned(), Bind::given(value)).automation_key(key).show(ui).edit.events;
    edits.extend(events.into_iter().map(|event| FxEdit {
        pid: pid.to_owned(),
        event: event.map(|on| f64::from(on as u8)),
        lane: false,
        boolean: true,
        choice: false,
        node: None,
    }));
}

fn hosted_transfer(ui: &mut egui::Ui, view: &FxView, band: usize, key: String) {
    use craft::audio::ui::response::{PlotAxis, PlotCurve, ResponsePlot};
    use craft::ui::contract::{Props as _, Show as _};
    let dsp = filmcraft_render::audio_fx::configured(&view.inst, view.mt, 48000);
    let range = -60.0..=0.0;
    let mut plot = ResponsePlot::new(tl!("Transfer curve"), PlotAxis::Linear(range.clone()), range)
        .y_step(12.0)
        .y_labels(false)
        .diagonal(true)
        // production's transfer curves are orange: data series 1
        .series(1)
        .corner_labels((tl!("out").into(), tl!("in").into()))
        .automation_key(key);
    if let Some(dsp) = &dsp {
        plot = plot.curve(PlotCurve::new(|input| dsp.transfer_db(band, input as f32).map(f64::from), view.revision));
    }
    plot.show(ui);
}

fn hosted_dynamics(ui: &mut egui::Ui, view: &FxView, edits: &mut Vec<FxEdit>) {
    use craft::ui::contract::{Show as _, ShowContainer as _};
    use craft::ui::display::Divider;
    use craft::ui::layout_components::{Row, Stack};
    Row::new().show(ui, |ui, _| {
        hosted_transfer(ui, view, 0, format!("fxEditor.{}.curve", view.inst.effect));
        Stack::new().show(ui, |ui, _| {
            hosted_toggle(ui, view, edits, "gate_on", tl!("Auto Gate"));
            for (pid, label, log) in [
                ("gate_threshold", tl!("Threshold"), false),
                ("gate_attack", tl!("Attack"), true),
                ("gate_release", tl!("Release"), true),
                ("gate_hold", tl!("Hold"), false),
            ] {
                hosted_field(ui, view, edits, pid, label, log);
            }
            Divider::horizontal().show(ui);
            hosted_toggle(ui, view, edits, "comp_on", tl!("Compressor"));
            for (pid, label, log) in [
                ("comp_threshold", tl!("Threshold"), false),
                ("comp_ratio", tl!("Ratio"), false),
                ("comp_attack", tl!("Attack"), true),
                ("comp_release", tl!("Release"), true),
            ] {
                hosted_field(ui, view, edits, pid, label, log);
            }
            hosted_toggle(ui, view, edits, "comp_auto", tl!("Auto Makeup"));
            hosted_field(ui, view, edits, "comp_makeup", tl!("Makeup"), false);
        });
        Divider::vertical().show(ui);
        Stack::new().show(ui, |ui, _| {
            hosted_toggle(ui, view, edits, "exp_on", tl!("Expander"));
            hosted_field(ui, view, edits, "exp_threshold", tl!("Threshold"), false);
            hosted_field(ui, view, edits, "exp_ratio", tl!("Ratio"), false);
            Divider::horizontal().show(ui);
            hosted_toggle(ui, view, edits, "lim_on", tl!("Limiter"));
            hosted_field(ui, view, edits, "lim_threshold", tl!("Threshold"), false);
            hosted_field(ui, view, edits, "lim_release", tl!("Release"), true);
            hosted_toggle(ui, view, edits, "soft_clip", tl!("Soft Clip"));
            Divider::horizontal().show(ui);
            hosted_field(ui, view, edits, "output", tl!("Output Gain"), false);
        });
    });
}

fn hosted_multiband(ui: &mut egui::Ui, view: &FxView, edits: &mut Vec<FxEdit>) {
    use craft::ui::contract::{Show as _, ShowContainer as _};
    use craft::ui::display::Text;
    use craft::ui::layout_components::{Row, Stack};
    Stack::new().show(ui, |ui, _| {
        hosted_crossovers(ui, view, edits);
        Row::new().show(ui, |ui, _| {
            for band in 1..=4 {
                Stack::new().show(ui, |ui, _| {
                    Text::new(tlf!("Band {n}", n = band)).show(ui);
                    hosted_transfer(ui, view, band - 1, format!("fxEditor.{}.curve.{band}", view.inst.effect));
                    Row::new().show(ui, |ui, _| {
                        hosted_toggle(ui, view, edits, &format!("b{band}_solo"), tl!("Solo"));
                        hosted_toggle(ui, view, edits, &format!("b{band}_bypass"), tl!("Bypass"));
                    });
                    for (suffix, label, log) in [
                        ("threshold", tl!("Thr"), false),
                        ("ratio", tl!("Ratio"), false),
                        ("attack", tl!("Att"), true),
                        ("release", tl!("Rel"), true),
                        ("gain", tl!("Gain"), false),
                    ] {
                        hosted_field(ui, view, edits, &format!("b{band}_{suffix}"), label, log);
                    }
                });
            }
        });
        Row::new().show(ui, |ui, _| {
            hosted_field(ui, view, edits, "output", tl!("Output Gain"), false);
            hosted_toggle(ui, view, edits, "lim_on", tl!("Limiter"));
            hosted_toggle(ui, view, edits, "link", tl!("Link Channels"));
        });
        Row::new().show(ui, |ui, _| {
            hosted_field(ui, view, edits, "lim_threshold", tl!("Limiter Threshold"), false);
            hosted_field(ui, view, edits, "lim_release", tl!("Limiter Release"), true);
        });
    });
}

fn hosted_crossovers(ui: &mut egui::Ui, view: &FxView, edits: &mut Vec<FxEdit>) {
    use craft::behavior::Mixed;
    use craft::ui::contract::{Bind, Props as _, Show as _};
    use craft::ui::value_drag::{Order, SliderScale, SpanEnd, SpanFace, SpanInk, Thumb, ThumbRow, ThumbSpan};

    let values = std::array::from_fn(|i| view.inst.f64_at(&format!("xo{}", i + 1), view.mt));
    let thumbs = [
        Thumb::new(tl!("Crossover 1")).order(Order::between(None, Some(1), 0.0)),
        Thumb::new(tl!("Crossover 2")).order(Order::between(Some(0), Some(2), 0.0)),
        Thumb::new(tl!("Crossover 3")).order(Order::between(Some(1), None, 0.0)),
    ];
    // production's bands run blue, green, olive and red: data series 5, 3, 2 and 0
    let spans = [
        ThumbSpan::between(SpanEnd::Start, SpanEnd::Thumb(0), SpanInk::Series(5)).caption(tlf!("Band {n}", n = 1).into()),
        ThumbSpan::between(SpanEnd::Thumb(0), SpanEnd::Thumb(1), SpanInk::Series(3)).caption(tlf!("Band {n}", n = 2).into()),
        ThumbSpan::between(SpanEnd::Thumb(1), SpanEnd::Thumb(2), SpanInk::Series(2)).caption(tlf!("Band {n}", n = 3).into()),
        ThumbSpan::between(SpanEnd::Thumb(2), SpanEnd::End, SpanInk::Series(0)).caption(tlf!("Band {n}", n = 4).into()),
    ];
    let out = ThumbRow::new(Bind::given(Mixed::each(values)), 20.0..=20000.0)
        .thumbs(thumbs)
        .spans(&spans)
        // production's bands are tall blocks split by the crossovers, each value at the top beside its line
        .span_face(SpanFace::Blocks)
        .scale(SliderScale::Log)
        .step(1.0)
        .value_texts(values.map(|value| format!("{value:.0} Hz").into()))
        .label(tl!("Crossovers"))
        .ltr_axis()
        .automation_key(format!("fxEditor.{}.xo", view.inst.effect))
        .show(ui);
    for (index, event) in out.thumb_events {
        let pid = format!("xo{}", index + 1);
        let Some(ParamKind::Float { min, max, .. }) = view.inst.def().and_then(|def| def.param(&pid)).map(|def| &def.kind) else { continue };
        let event = event.map(|value| value.round().clamp(*min, *max));
        edits.push(FxEdit { pid, event, lane: true, boolean: false, choice: false, node: None });
    }
}

fn hosted_graphic(ui: &mut egui::Ui, view: &FxView, edits: &mut Vec<FxEdit>) {
    use craft::audio::ui::response::{PlotAxis, PlotCurve, ResponsePlot};
    use craft::behavior::{Axis, EditEvent, Mixed};
    use craft::ui::buttons::Button;
    use craft::ui::contract::{Bind, Gap, Props as _, RowAlign, Show as _, ShowContainer as _};
    use craft::ui::display::{Shade, Text};
    use craft::ui::layout_components::{Row, Stack};
    use craft::ui::style::TypeRole;
    use craft::ui::value_drag::{Slider, SliderThumb};

    let labels: &[&str] = match view.inst.effect.as_str() {
        "graphic_eq" => &filmcraft_project::effect::GEQ10_LABELS,
        "graphic_eq_20" => &filmcraft_project::effect::GEQ20_LABELS,
        _ => &filmcraft_project::effect::GEQ30_LABELS,
    };
    let prefix = format!("fxEditor.{}", view.inst.effect);
    let dsp = filmcraft_render::audio_fx::configured(&view.inst, view.mt, 48000);
    // the response fills the editor's width, as production's
    Stack::new().fill_width().show(ui, |ui, _| {
        // production's response curves are blue: data series 5
        let mut plot = ResponsePlot::new(tl!("Response"), PlotAxis::LogFrequency, -24.0..=24.0).series(5).automation_key(format!("{prefix}.plot"));
        if let Some(dsp) = &dsp {
            plot = plot.curve(PlotCurve::new(|frequency| dsp.response_db(frequency), view.revision));
        }
        plot.show(ui);
        // The bands stand on an even pitch across the plot's width, each centred in its share, its value and frequency
        // in small dim captions under the fader, as production's.
        Row::new().fill_width().gap(Gap::None).show(ui, |ui, _| {
            for (i, label) in labels.iter().enumerate() {
                let pid = format!("b{}", i + 1);
                let value = view.inst.f64_at(&pid, view.mt);
                Stack::new().fill_width().show(ui, |ui, _| {
                    let centred = || Row::new().fill_width().align(RowAlign::Center);
                    centred().show(ui, |ui, _| {
                        let out = Slider::new(Bind::given(value).reset(0.0), -24.0..=24.0)
                            .axis(Axis::Y)
                            .thumb(SliderThumb::Tab)
                            .step(0.5)
                            .label((*label).to_owned())
                            .automation_key(format!("{prefix}.param.{pid}"))
                            .show(ui);
                        edits.extend(out.events.into_iter().map(|event| FxEdit {
                            pid: pid.clone(),
                            event,
                            lane: true,
                            boolean: false,
                            choice: false,
                            node: None,
                        }));
                    });
                    centred().show(ui, |ui, _| {
                        Text::new(format!("{value:+.0}")).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
                    });
                    centred().show(ui, |ui, _| {
                        Text::new(label.replace(" Hz", "").replace(" kHz", "k")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
                    });
                });
            }
        });
        Row::new().show(ui, |ui, _| {
            hosted_field(ui, view, edits, "gain", tl!("Master Gain"), false);
            if Button::new(tl!("Reset")).automation_key(format!("{prefix}.reset")).show(ui).clicked() {
                for i in 0..labels.len() {
                    let pid = format!("b{}", i + 1);
                    let before = view.inst.f64_at(&pid, view.mt);
                    if before != 0.0 {
                        edits.push(FxEdit {
                            pid,
                            event: EditEvent::set(Mixed::Same(before), 0.0, tl!("Reset").into(), None),
                            lane: true,
                            boolean: false,
                            choice: false,
                            node: None,
                        });
                    }
                }
            }
        });
    });
}

fn hosted_parametric(ui: &mut egui::Ui, view: &FxView, edits: &mut Vec<FxEdit>) {
    use craft::audio::ui::response::{PlotAxis, PlotCurve, PlotKind, PlotNode, ResponsePlot};
    use craft::behavior::{EditEvent, Mixed};
    use craft::ui::buttons::ToggleButton;
    use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _};
    use craft::ui::form::{FieldDecimals, SliderField};
    use craft::ui::layout_components::{Row, Stack};

    let value = |pid: &str| view.inst.f64_at(pid, view.mt);
    let prefix = format!("fxEditor.{}", view.inst.effect);
    let dsp = filmcraft_render::audio_fx::configured(&view.inst, view.mt, 48000);
    // the response fills the editor's width, as production's
    Stack::new().fill_width().show(ui, |ui, _| {
        let nodes = PEQ_NODES
            .iter()
            .map(|(label, band, gain)| {
                let frequency = value(&format!("{band}_freq"));
                let level = if *gain { value(&format!("{band}_gain")) } else { 0.0 };
                let node = PlotNode::new(*band, *label, Bind::given(Mixed::each([frequency, level])))
                    .automation_key(format!("{prefix}.node.{band}"))
                    .on(value(&format!("{band}_on")) >= 0.5)
                    // a drag stores whole hertz and tenths of a decibel, as production's
                    .step(1.0, 0.1);
                if *gain { node } else { node.fixed_y() }
            })
            .collect();
        // The parametric response is the editor's surface: it stands taller than a preview plot, as production's.
        let mut plot = ResponsePlot::new(tl!("Response"), PlotAxis::LogFrequency, -30.0..=30.0)
            .kind(PlotKind::Editor)
            .series(5)
            .automation_key(format!("{prefix}.plot"))
            .nodes(nodes);
        if let Some(dsp) = &dsp {
            plot = plot.curve(PlotCurve::new(|frequency| dsp.response_db(frequency), view.revision));
        }
        let out = plot.show(ui);
        for ((label, band, has_gain), node) in PEQ_NODES.into_iter().zip(out.nodes) {
            let freq_pid = format!("{band}_freq");
            let gain_pid = format!("{band}_gain");
            let range = |pid: &str| match view.inst.def().and_then(|def| def.param(pid)).map(|def| &def.kind) {
                Some(ParamKind::Float { min, max, .. }) => (*min, *max),
                _ => (f64::MIN, f64::MAX),
            };
            let (freq_min, freq_max) = range(&freq_pid);
            let (gain_min, gain_max) = range(&gain_pid);
            for event in node.edit.events {
                let frequency = event.clone().filter_map(|parts| parts[0].same().copied().map(|v| v.round().clamp(freq_min, freq_max)));
                let gain = has_gain
                    .then(|| event.filter_map(|parts| parts[1].same().copied().map(|v| ((v * 10.0).round() / 10.0).clamp(gain_min, gain_max))))
                    .flatten();
                if let Some(event) = frequency {
                    edits.push(FxEdit {
                        pid: freq_pid.clone(),
                        event,
                        lane: true,
                        boolean: false,
                        choice: false,
                        node: Some(NodeEdit { prefix: band.to_owned(), gain }),
                    });
                }
            }
            if node.toggled {
                let pid = format!("{band}_on");
                let before = value(&pid) >= 0.5;
                edits.push(FxEdit {
                    pid,
                    event: EditEvent::set(Mixed::Same(f64::from(before as u8)), f64::from((!before) as u8), label.into(), None),
                    lane: false,
                    boolean: true,
                    choice: false,
                    node: None,
                });
            }
            if has_gain && node.wheel != 0 {
                let pid = format!("{band}_q");
                let before = value(&pid);
                let (min, max) = range(&pid);
                let after = ((before * 1.1_f64.powi(node.wheel) * 100.0).round() / 100.0).clamp(min, max);
                edits.push(FxEdit {
                    pid,
                    event: EditEvent::set(Mixed::Same(before), after, label.into(), None),
                    lane: true,
                    boolean: false,
                    choice: false,
                    node: None,
                });
            }
        }
        Row::new().show(ui, |ui, _| {
            for (label, band, _) in PEQ_NODES {
                let pid = format!("{band}_on");
                let out = ToggleButton::new(label, Bind::given(value(&pid) >= 0.5)).automation_key(format!("{prefix}.toggle.{pid}")).show(ui);
                edits.extend(out.edit.events.into_iter().map(|event| FxEdit {
                    pid: pid.clone(),
                    event: event.map(|on| f64::from(on as u8)),
                    lane: false,
                    boolean: true,
                    choice: false,
                    node: None,
                }));
            }
        });
        if let Some(ParamKind::Float { min, max, unit, decimals, .. }) = view.inst.def().and_then(|def| def.param("master_gain")).map(|def| &def.kind) {
            let gain = value("master_gain");
            let field = || {
                SliderField::new(tl!("Master Gain"), Bind::given(gain), *min..=*max)
                    .select_on_focus()
                    .unit((*unit).to_owned())
                    .typed_decimals(2)
                    .field_decimals(FieldDecimals::Fixed(usize::from(*decimals)))
                    .automation_key(format!("{prefix}.param.master_gain"))
            };
            edits.extend(slider_row(ui, tl!("Master Gain"), field).into_iter().flat_map(|out| out.events).map(|event| FxEdit {
                pid: "master_gain".to_owned(),
                event,
                lane: true,
                boolean: false,
                choice: false,
                node: None,
            }));
        }
    });
}

fn hosted_generic(ui: &mut egui::Ui, view: &FxView, edits: &mut Vec<FxEdit>) {
    use craft::ui::choice::Switch;
    use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _};
    use craft::ui::display::Text;
    use craft::ui::form::{FieldDecimals, SliderField};
    use craft::ui::layout_components::{Row, Stack};
    use craft::ui::pickers::Select;

    Stack::new().show(ui, |ui, _| {
        for param in generic_params(&view.inst.effect) {
            let value = view.inst.f64_at(param.id, view.mt);
            let label = crate::i18n::t(param.label).to_owned();
            let prefix = format!("fxEditor.{}", view.inst.effect);
            match &param.kind {
                ParamKind::Float { min, max, soft_min, soft_max, unit, decimals } => {
                    let field = || {
                        SliderField::new(label.clone(), Bind::given(value), *soft_min..=*soft_max)
                            .select_on_focus()
                            .numeric_range(*min..=*max)
                            .typed_decimals(2)
                            .field_decimals(FieldDecimals::Fixed(usize::from(*decimals)))
                            .unit((*unit).to_owned())
                            .automation_key(format!("{prefix}.param.{}", param.id))
                    };
                    edits.extend(slider_row(ui, &label, field).into_iter().flat_map(|out| out.events).map(|event| FxEdit {
                        pid: param.id.to_owned(),
                        event,
                        lane: true,
                        boolean: false,
                        choice: false,
                        node: None,
                    }));
                }
                ParamKind::Bool => {
                    let out = Switch::new(Bind::given(value >= 0.5)).label(label).automation_key(format!("{prefix}.toggle.{}", param.id)).show(ui);
                    edits.extend(out.events.into_iter().map(|event| FxEdit {
                        pid: param.id.to_owned(),
                        event: event.map(|on| if on { 1.0 } else { 0.0 }),
                        lane: false,
                        boolean: true,
                        choice: false,
                        node: None,
                    }));
                }
                ParamKind::Choice(options) => {
                    let entries: Vec<Entry<u32>> =
                        options.iter().enumerate().map(|(i, option)| Entry::new(i as u32, crate::i18n::t(option).to_owned()).key(i.to_string())).collect();
                    Row::new().show(ui, |ui, _| {
                        let out = Select::new(label.clone(), Bind::given(value.max(0.0) as u32), &entries)
                            .automation_key(format!("{prefix}.choice.{}", param.id))
                            .show(ui);
                        Text::new(label.clone()).show(ui);
                        edits.extend(out.events.into_iter().map(|event| FxEdit {
                            pid: param.id.to_owned(),
                            event: event.map(f64::from),
                            lane: false,
                            boolean: false,
                            choice: true,
                            node: None,
                        }));
                    });
                }
                _ => {}
            }
        }
    });
}

/// Open the host's editors that the app holds and close the ones it dropped.
pub(crate) fn sync(app: &mut FilmcraftApp, ctx: &egui::Context) {
    // an editor that closes takes its release with it: what it reported and held is dealt with here
    let mut edits = Vec::new();
    let mut held = Vec::new();
    super::dialogs::host(ctx).with(|host| {
        for open in host.open_dialogs() {
            let Some(dialog) = host.get_dyn_mut(open.id).and_then(|dialog| dialog.downcast_mut::<FxEditorDialog>()) else {
                continue;
            };
            let resolved = follow(app, dialog).then(|| resolve(app, &dialog.target)).flatten().filter(|(inst, ..)| match dialog.target {
                FxTarget::Clip { .. } => has_editor(&inst.effect),
                FxTarget::Insert { .. } => can_edit_insert(&inst.effect),
            });
            let Some((mut inst, mt, place)) = resolved else {
                edits.extend(take_edits(dialog));
                if let (FxTarget::Insert { strip, .. }, Some(lane)) = (&dialog.target, dialog.grabbed.take()) {
                    held.push((*strip, lane));
                }
                host.close_by_id(open.id);
                continue;
            };
            if let FxTarget::Insert { strip, slot } = dialog.target {
                let effect = inst.effect.clone();
                for param in generic_params(&effect) {
                    if let Some(held) = app.session.previews.live.get(TrackId(strip), &format!("fx.{slot}.{}", param.id)) {
                        let entry = inst.params.entry(param.id.to_owned()).or_insert_with(|| filmcraft_project::Param::new(param.default.clone()));
                        entry.keyframes.clear();
                        entry.value = ParamValue::Float(held.value);
                    }
                }
            }
            // the control a clip's effect is dragged by shows its own proposal
            let mut held = false;
            if let FxTarget::Clip { clip, index } = dialog.target {
                let effect = inst.effect.clone();
                for param in generic_params(&effect) {
                    if let Some(value) = Proposed::<f64>::held(moment(app), ctx, control(clip, index, param.id)) {
                        inst.params.insert(param.id.to_owned(), filmcraft_project::Param::new(ParamValue::Float(value)));
                        held = true;
                    }
                }
            }
            let inputs = (app.session.revision, mt, app.session.previews.live.revision(), held);
            let revision = match &dialog.view {
                Some(last) if last.inputs == inputs => last.revision,
                Some(last) => last.revision.wrapping_add(1),
                None => 0,
            };
            dialog.view = Some(FxView { inst, mt, place, inputs, revision });
        }
    });
    for (target, edit) in edits {
        apply(app, ctx, &target, edit);
    }
    for (strip, lane) in held {
        if let Err(error) = app.session.execute("mixer.release", json!({"strip": strip, "lane": lane})) {
            app.ui.status = error.to_string();
        }
    }
}

/// Keep a clip editor's index on its own effect when effects before it were inserted or removed, or
/// the effects changed their order; false when that effect is gone. Insert targets are left as they are.
fn follow(app: &FilmcraftApp, dialog: &mut FxEditorDialog) -> bool {
    let FxTarget::Clip { clip, index } = &mut dialog.target else {
        return true;
    };
    let Some((_, it)) = app.session.active_sequence().and_then(|seq| seq.find_item(ClipId(*clip))) else {
        return false;
    };
    if dialog.seen != app.session.revision {
        // alike effects are told apart only by their order, so a move is followed before the anchor is looked for.
        // A move made in Effect Controls says where each went, equal ones too; undo, redo and the control channel
        // are read from the history steps
        let moved = app.key_moves.moved_effect.as_ref().filter(|m| m.clip.0 == *clip && m.revision >= dialog.seen && m.before == dialog.effects);
        let to = match moved {
            Some(m) => new_place(&m.before, m.from, m.to, *index),
            None => follow_steps(app, dialog.project.clone(), ClipId(*clip), *index)
                .or_else(|| moved_places(&dialog.effects, &it.effects).and_then(|places| places.get(*index).copied())),
        };
        if let Some(to) = to {
            *index = to;
            dialog.anchor = Anchor::of(&it.effects, to);
        }
        dialog.seen = app.session.revision;
        dialog.project = Arc::downgrade(&app.session.project);
        dialog.effects.clone_from(&it.effects);
    }
    match dialog.anchor.as_ref().and_then(|anchor| anchor.find(&it.effects)) {
        Some(at) => {
            *index = at;
            true
        }
        None => false,
    }
}

/// Where effect `index` of `clip` in the project `seen` is now, followed one history step at a time (a History panel
/// jump crosses several): by its place where a step tells it ([`places_between`]), else by the effect's [`Anchor`]. `None` when
/// `seen` has left the history or a step took the effect away.
fn follow_steps(app: &FilmcraftApp, seen: Weak<Project>, clip: ClipId, index: usize) -> Option<usize> {
    let seq = app.session.state.active_sequence?;
    let states = states_since(&app.session, &seen)?;
    let effects = |p: &'_ Project| p.sequence(seq).and_then(|q| q.find_item(clip)).map(|(_, it)| it.effects.clone());
    let mut at = index;
    for step in states.windows(2) {
        let [before, after] = step else { continue };
        let (before, after) = (effects(before)?, effects(after)?);
        if before != after {
            at = match places_between(&before, &after) {
                Some(places) => (*places.get(at)?)?,
                None => Anchor::of(&before, at)?.find(&after)?,
            };
        }
    }
    Some(at)
}

/// The id the control of `param` of effect `index` on `clip` keeps its proposals under.
fn control(clip: u64, index: usize, param: &str) -> egui::Id {
    egui::Id::unique(("fx editor", clip, index, param))
}

/// Every frame: take the editors' reported edits.
pub(crate) fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let edits = super::dialogs::host(ctx).with(|host| {
        let mut edits = Vec::new();
        for open in host.open_dialogs() {
            if let Some(dialog) = host.get_dyn_mut(open.id).and_then(|dialog| dialog.downcast_mut::<FxEditorDialog>()) {
                edits.extend(take_edits(dialog));
            }
        }
        edits
    });
    for (target, edit) in edits {
        apply(app, ctx, &target, edit);
    }
}

fn apply(app: &mut FilmcraftApp, ctx: &egui::Context, target: &FxTarget, edit: FxEdit) {
    use craft::behavior::{EditEvent, Mixed};

    let FxEdit { pid, event, lane, boolean, choice, node } = edit;
    if let Some(node) = node {
        apply_node(app, ctx, target, &pid, &event, node);
        return;
    }
    let value = match &event {
        EditEvent::Begin { before: Mixed::Same(value), .. } => Some(*value),
        _ => event.value().copied(),
    };
    let encoded = |value: f64| {
        if boolean {
            json!(value >= 0.5)
        } else if choice {
            json!(value.max(0.0) as u32)
        } else {
            json!(value)
        }
    };
    match target {
        FxTarget::Clip { clip, index } => {
            let params = json!({"clip": clip, "effect": index, "param": pid, "value": value.map(encoded)});
            let key = format!("param:{clip}:{index}:{pid}");
            if let Err(error) = crate::value_edit::run(app, &event, "effects.setParam", params, &key) {
                app.ui.status = error;
            }
            keep(app, ctx, control(*clip, *index, &pid), &event);
        }
        FxTarget::Insert { strip, slot } if lane && !matches!(event, EditEvent::Set { .. }) => {
            let lane = format!("fx.{slot}.{pid}");
            if matches!(event, EditEvent::Begin { .. }) {
                crate::value_edit::track(app, &event);
            }
            let action = match &event {
                EditEvent::Begin { .. } | EditEvent::Update { .. } => {
                    value.map(|value| ("mixer.touch", json!({"strip": strip, "lane": lane, "value": value, "begin": matches!(event, EditEvent::Begin { .. })})))
                }
                EditEvent::Commit { .. } => Some(("mixer.release", json!({"strip": strip, "lane": lane}))),
                // Escape takes the touch back, samples recorded in a running pass included
                EditEvent::Cancel { .. } => Some(("mixer.release", json!({"strip": strip, "lane": lane, "cancel": true}))),
                _ => None,
            };
            if let Some((command, params)) = action
                && let Err(error) = app.session.execute(command, params)
            {
                app.ui.status = error.to_string();
            }
            if !matches!(event, EditEvent::Begin { .. }) {
                crate::value_edit::track(app, &event);
            }
        }
        FxTarget::Insert { .. } => {
            if let EditEvent::Set { after, .. } = event {
                let (command, params) = set_cmd(target, &pid, encoded(after), lane);
                if let Err(error) = app.session.execute(&command, params) {
                    app.ui.status = error.to_string();
                }
            }
        }
    }
}

fn apply_node(app: &mut FilmcraftApp, ctx: &egui::Context, target: &FxTarget, pid: &str, event: &craft::behavior::EditEvent<f64>, node: NodeEdit) {
    use craft::behavior::{EditEvent, Mixed};

    fn value(event: &EditEvent<f64>) -> Option<f64> {
        match event {
            EditEvent::Begin { before: Mixed::Same(value), .. } => Some(*value),
            _ => event.value().copied(),
        }
    }

    let gain_pid = format!("{}_gain", node.prefix);
    match target {
        FxTarget::Clip { clip, index } => {
            let merge = format!("fxnode:{clip}:{index}:{}", node.prefix);
            let params = json!({"clip": clip, "effect": index, "param": pid, "value": value(event)});
            if let Err(error) = crate::value_edit::run(app, event, "effects.setParam", params, &merge) {
                app.ui.status = error;
            }
            if let Some(gain) = &node.gain
                && let Some(gain_value) = value(gain)
            {
                let next = match gain {
                    EditEvent::Begin { id, .. } | EditEvent::Update { id, .. } => Some(EditEvent::update(*id, gain_value)),
                    EditEvent::Set { .. } => Some(gain.clone()),
                    _ => None,
                };
                if let Some(next) = next {
                    let params = json!({"clip": clip, "effect": index, "param": gain_pid, "value": gain_value});
                    if let Err(error) = crate::value_edit::run(app, &next, "effects.setParam", params, &merge) {
                        app.ui.status = error;
                    }
                }
            }
            // once both are set: a proposal holds from the drag's last edit on
            keep(app, ctx, control(*clip, *index, pid), event);
            if let Some(gain) = &node.gain {
                keep(app, ctx, control(*clip, *index, &gain_pid), gain);
            }
        }
        FxTarget::Insert { strip, slot } => {
            let frequency_lane = format!("fx.{slot}.{pid}");
            let gain_lane = format!("fx.{slot}.{gain_pid}");
            if matches!(event, EditEvent::Begin { .. }) {
                crate::value_edit::track(app, event);
            }
            let mut command = |name: &str, params: Value| {
                if let Err(error) = app.session.execute(name, params) {
                    app.ui.status = error.to_string();
                }
            };
            match event {
                EditEvent::Begin { .. } | EditEvent::Update { .. } => {
                    if let Some(frequency) = value(event) {
                        command("mixer.touch", json!({"strip": strip, "lane": frequency_lane, "value": frequency}));
                    }
                    if let Some(gain) = node.gain.as_ref().and_then(value) {
                        command("mixer.touch", json!({"strip": strip, "lane": gain_lane, "value": gain}));
                    }
                }
                EditEvent::Commit { .. } | EditEvent::Cancel { .. } => {
                    // Escape takes both lanes' touches back, samples recorded in a running pass included
                    let cancel = matches!(event, EditEvent::Cancel { .. });
                    command("mixer.release", json!({"strip": strip, "lane": frequency_lane, "cancel": cancel}));
                    if node.gain.is_some() {
                        command("mixer.release", json!({"strip": strip, "lane": gain_lane, "cancel": cancel}));
                    }
                }
                EditEvent::Set { after, .. } => {
                    let (name, params) = set_cmd(target, pid, json!(after), true);
                    command(&name, params);
                    if let Some(gain) = node.gain.as_ref().and_then(value) {
                        let (name, params) = set_cmd(target, &gain_pid, json!(gain), true);
                        command(&name, params);
                    }
                }
                _ => {}
            }
            if !matches!(event, EditEvent::Begin { .. }) {
                crate::value_edit::track(app, event);
            }
        }
    }
}

/// Open (or raise) the editor for a target. A clip effect that has a window raises it, also after
/// it moved along; a new window is keyed by the effect's [`Anchor`].
pub fn open(app: &mut FilmcraftApp, ctx: &egui::Context, target: FxTarget) {
    let effects = match &target {
        FxTarget::Clip { clip, .. } => {
            app.session.active_sequence().and_then(|seq| seq.find_item(ClipId(*clip))).map(|(_, it)| it.effects.clone()).unwrap_or_default()
        }
        FxTarget::Insert { .. } => Vec::new(),
    };
    let anchor = match &target {
        FxTarget::Clip { index, .. } => Anchor::of(&effects, *index),
        FxTarget::Insert { .. } => None,
    };
    let seen = app.session.revision;
    let project = Arc::downgrade(&app.session.project);
    let key = match (&target, &anchor) {
        (FxTarget::Clip { clip, .. }, Some(anchor)) => format!("clip-{clip}-{}-{}-{}", anchor.effect, anchor.essential, anchor.nth),
        _ => key(&target),
    };
    super::dialogs::host(ctx).with(|host| {
        // the window of this target keeps the key it opened with; another effect's window may hold the key this
        // one would get, when the two changed places since
        let (mut own, mut taken) = (None, Vec::new());
        for open in host.open_dialogs() {
            if let Some(dialog) = host.get_dyn_mut(open.id).and_then(|dialog| dialog.downcast_mut::<FxEditorDialog>()) {
                if dialog.target == target {
                    own = Some(dialog.key.clone());
                }
                taken.push(dialog.key.clone());
            }
        }
        let key = own.unwrap_or_else(|| {
            let mut key = key;
            while taken.contains(&key) {
                key.push('+');
            }
            key
        });
        host.open(FxEditorDialog { target, key, anchor, effects, seen, project, view: None, edits: Vec::new(), grabbed: None });
    });
}

/// The edited effect instance (current project state), its media time at the playhead, and a
/// display label.
fn resolve(app: &FilmcraftApp, target: &FxTarget) -> Option<(EffectInstance, Tick, String)> {
    let seq = app.session.active_sequence()?;
    let ph = app.session.playhead();
    match target {
        FxTarget::Clip { clip, index } => {
            let (tid, it) = seq.find_item(ClipId(*clip))?;
            let e = it.effects.get(*index)?.clone();
            let track = seq.track(tid).map(|t| t.name.clone()).unwrap_or_default();
            let mt = it.effect_time_at(ph.clamp(it.start, it.end() - Tick(1)));
            Some((e, mt, format!("{track}, {}", it.name)))
        }
        FxTarget::Insert { strip, slot } => {
            let tr = seq.strip(TrackId(*strip))?;
            let e = tr.effects.get(*slot)?.clone();
            Some((e, ph, tr.name.clone()))
        }
    }
}

fn key(target: &FxTarget) -> String {
    match target {
        FxTarget::Clip { clip, index } => format!("clip-{clip}-{index}"),
        FxTarget::Insert { strip, slot } => format!("insert-{strip}-{slot}"),
    }
}

/// Command that sets one parameter on the target. A number on an insert goes through its mixer
/// lane (`fx.<slot>.<param>`), which writes a keyframe at the playhead when the lane is automated
/// and read, and sets the value otherwise; switches and choices are plain settings.
fn set_cmd(target: &FxTarget, pid: &str, v: Value, lane: bool) -> (String, Value) {
    match target {
        FxTarget::Clip { clip, index } => ("effects.setParam".into(), json!({"clip": clip, "effect": index, "param": pid, "value": v})),
        FxTarget::Insert { strip, slot } if lane => ("mixer.setValue".into(), json!({"strip": strip, "lane": format!("fx.{slot}.{pid}"), "value": v})),
        FxTarget::Insert { strip, slot } => ("mixer.setInsert".into(), json!({"strip": strip, "slot": slot, "params": {pid: v}})),
    }
}

const PEQ_NODES: [(&str, &str, bool); 9] = [
    ("HP", "hp", false),
    ("L", "low", true),
    ("1", "b1", true),
    ("2", "b2", true),
    ("3", "mid", true),
    ("4", "b4", true),
    ("5", "b5", true),
    ("H", "high", true),
    ("LP", "lp", false),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The clip targets of the open editor windows.
    fn windows(ctx: &egui::Context) -> Vec<FxTarget> {
        super::super::dialogs::host(ctx).with(|host| {
            let mut targets = Vec::new();
            for open in host.open_dialogs() {
                if let Some(dialog) = host.get_dyn_mut(open.id).and_then(|dialog| dialog.downcast_mut::<FxEditorDialog>()) {
                    targets.push(dialog.target.clone());
                }
            }
            targets
        })
    }

    /// A window keeps the key it opened with. Once its effect has changed places with an alike one, opening it again
    /// raises that window, and opening the other one gives the other its own.
    #[test]
    fn a_moved_effect_raises_its_own_window_and_the_other_gets_one() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let clip = session.active_sequence().unwrap().audio_tracks[0].items[0].id;
        for _ in 0..2 {
            session.execute("effects.apply", json!({"clips": [clip.0], "effect": "parametric_eq"})).unwrap();
        }
        let effects = session.active_sequence().unwrap().find_item(clip).unwrap().1.effects.clone();
        let places: Vec<usize> = effects.iter().enumerate().filter(|(_, e)| e.effect == "parametric_eq").map(|(i, _)| i).collect();
        let (first, second) = (places[0], places[1]);
        session.execute("effects.setParam", json!({"clip": clip.0, "effect": first, "param": "master_gain", "value": -3.0})).unwrap();
        let ctx = egui::Context::default();
        let mut app = FilmcraftApp::new(session, &ctx);
        let at = |index| FxTarget::Clip { clip: clip.0, index };
        open(&mut app, &ctx, at(first));
        app.session.execute("effects.reorder", json!({"clip": clip.0, "from": first, "to": second})).unwrap();
        sync(&mut app, &ctx);
        assert_eq!(windows(&ctx), [at(second)], "the window went with its effect");
        open(&mut app, &ctx, at(second));
        assert_eq!(windows(&ctx), [at(second)], "raised, not opened twice");
        open(&mut app, &ctx, at(first));
        let shown = windows(&ctx);
        assert!(shown.len() == 2 && shown.contains(&at(first)) && shown.contains(&at(second)), "{shown:?}");
    }

    /// A History jump can undo a value change and a move between two frames: the window goes back, and forward again,
    /// to the effect it was opened on, not to the alike one.
    #[test]
    fn a_jump_over_a_move_and_a_value_change_keeps_the_window_on_its_effect() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let clip = session.active_sequence().unwrap().audio_tracks[0].items[0].id;
        for _ in 0..2 {
            session.execute("effects.apply", json!({"clips": [clip.0], "effect": "parametric_eq"})).unwrap();
        }
        let effects = session.active_sequence().unwrap().find_item(clip).unwrap().1.effects.clone();
        let places: Vec<usize> = effects.iter().enumerate().filter(|(_, e)| e.effect == "parametric_eq").map(|(i, _)| i).collect();
        let (first, second) = (places[0], places[1]);
        session.execute("effects.setParam", json!({"clip": clip.0, "effect": first, "param": "master_gain", "value": -3.0})).unwrap();
        let ctx = egui::Context::default();
        let mut app = FilmcraftApp::new(session, &ctx);
        let at = |index| FxTarget::Clip { clip: clip.0, index };
        open(&mut app, &ctx, at(first));
        app.session.execute("effects.reorder", json!({"clip": clip.0, "from": first, "to": second})).unwrap();
        sync(&mut app, &ctx);
        app.session.execute("effects.setParam", json!({"clip": clip.0, "effect": second, "param": "master_gain", "value": -5.0})).unwrap();
        sync(&mut app, &ctx);
        assert_eq!(windows(&ctx), [at(second)], "premise");
        app.session.undo().unwrap();
        app.session.undo().unwrap();
        sync(&mut app, &ctx);
        assert_eq!(windows(&ctx), [at(first)], "back with its effect");
        app.session.redo().unwrap();
        app.session.redo().unwrap();
        sync(&mut app, &ctx);
        assert_eq!(windows(&ctx), [at(second)], "and forward with it");
    }
}
