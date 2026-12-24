//! The `PropertyRows` rows of the Effect Controls panel.

use craft::timeline::ui::RowEvent;
use craft::timeline::ui::{NavigatorState, PropertyRowInfo, PropertyRowsOutput, RowKey, RowKind};
use craft::ui::contract::CollectionEvent;
use filmcraft_project::{ClipId, ParamValue, TrackItem, TrackKind};
use filmcraft_time::Tick;
use serde_json::json;
use std::hash::{Hash, Hasher};

use super::ParamAt;
use super::keys::LaneKeys;
use crate::FilmcraftApp;

/// What a row's cells show.
#[derive(Clone, Debug, Hash, PartialEq)]
pub(crate) enum RowContent {
    /// The heading over one clip's rows: Video or Audio.
    Heading(TrackKind),
    /// An effect's group row.
    Group { effect: usize },
    /// A disclosure for parameters sharing a group within this effect.
    ParamGroup { effect: usize, group: &'static str },
    /// The button opening an effect's custom editor.
    CustomSetup { effect: usize },
    /// The mask creation tools for an effect.
    MaskTools { effect: usize },
    /// A mask's group row.
    MaskGroup { effect: usize, mask: usize },
    /// A mask's inverted control.
    MaskInverted { effect: usize, mask: usize },
    /// A parameter's value row.
    Param { effect: usize, mask: Option<usize>, param: &'static str },
    /// A parameter's detail row with its list and lane.
    Detail { effect: usize, mask: Option<usize>, param: &'static str, speed: bool },
}

pub(crate) fn row_key(clip: ClipId, content: &RowContent) -> RowKey {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    clip.0.hash(&mut hash);
    content.hash(&mut hash);
    RowKey::new(hash.finish())
}

/// The rows of one pass: the row infos, what each row shows, and each row's lane keys, in row order.
#[derive(Default)]
pub(crate) struct RowsBuild {
    /// The rows, without keys: the keys live in `lanes` and are attached when the rows are shown.
    pub infos: Vec<PropertyRowInfo<'static>>,
    /// What each row shows.
    pub content: Vec<RowContent>,
    /// The keys of each row's lane.
    pub lanes: Vec<LaneKeys>,
    /// Whether a pointer button is down, or was let go in this pass: a drag in a graph may run.
    pub held: bool,
}

/// Adds the group row of every effect of `it` and the rows of its parameters to `b`.
pub(crate) fn effect_rows(app: &mut FilmcraftApp, b: &mut RowsBuild, clip: ClipId, it: &TrackItem, mt: Tick) {
    let mut order: Vec<usize> = (0..it.effects.len()).collect();
    order.sort_by_key(|i| !it.effects[*i].def().is_some_and(|d| d.intrinsic));
    let mut after_fixed = false;
    for idx in order {
        let e = &it.effects[idx];
        let Some(def) = e.def() else { continue };
        let separator = if def.intrinsic {
            after_fixed = true;
            false
        } else {
            std::mem::take(&mut after_fixed)
        };
        let open = !app.ui.collapsed_fx.contains(&format!("{}:{idx}", clip.0));
        let selected = app.session.state.selected_effect.as_ref().is_some_and(|s| s.clip == clip && s.index(&it.effects) == Some(idx));
        let content = RowContent::Group { effect: idx };
        b.infos.push(
            PropertyRowInfo::new(row_key(clip, &content), RowKind::group(open, Some(e.enabled), None, true), crate::i18n::t(def.name).to_owned())
                .selected(selected)
                .separator_above(separator)
                .automation_key(format!("effectControls.effect.{}", e.effect)),
        );
        b.content.push(content);
        b.lanes.push(LaneKeys::default());
        if !open {
            continue;
        }
        if crate::panels::audio_fx_editor::has_editor(&e.effect) {
            let content = RowContent::CustomSetup { effect: idx };
            b.infos.push(PropertyRowInfo::new(row_key(clip, &content), RowKind::Plain, tl!("Custom Setup").to_owned()).depth(1));
            b.content.push(content);
            b.lanes.push(LaneKeys::default());
        }
        // Emit each group at its first member. Extensions can append more members after other groups.
        let mut seen = std::collections::HashSet::new();
        for pd in &def.params {
            let Some(group) = pd.group else {
                param_row(app, b, ParamAt { clip, it, idx, e, mask: None, pd }, mt);
                continue;
            };
            if !e.params.contains_key(pd.id) || !seen.insert(group) {
                continue;
            }
            let open = !app.ui.collapsed_fx.contains(&group_key(clip, idx, group));
            let content = RowContent::ParamGroup { effect: idx, group };
            b.infos.push(
                PropertyRowInfo::new(row_key(clip, &content), RowKind::group(open, None, None, false), crate::i18n::t(group).to_owned())
                    .depth(1)
                    .automation_key(format!("effectControls.{}.group.{}", e.effect, pd.id)),
            );
            b.content.push(content);
            b.lanes.push(LaneKeys::default());
            if open {
                for member in def.params.iter().filter(|p| p.group == Some(group)) {
                    param_row(app, b, ParamAt { clip, it, idx, e, mask: None, pd: member }, mt);
                }
            }
        }
        if crate::panels::masks::maskable(e) {
            crate::panels::masks::mask_rows(app, b, clip, it, idx, e, mt);
        }
    }
}

fn group_key(clip: ClipId, idx: usize, group: &str) -> String {
    format!("group:{}:{idx}:{group}", clip.0)
}

/// Keep the visible property name first, including when the group heading has scrolled away.
pub(super) fn param_label(pd: &filmcraft_project::ParamDef) -> String {
    let label = crate::i18n::t(pd.label);
    match pd.group {
        Some(group) => format!("{label} ({})", crate::i18n::t(group)),
        None => label.to_owned(),
    }
}

/// Adds the row of parameter `at` to `b`.
pub(crate) fn param_row(app: &mut FilmcraftApp, b: &mut RowsBuild, at: ParamAt<'_>, mt: Tick) {
    let ParamAt { clip, it, idx, e, mask, pd } = at;
    // As far as `effects.moveKeyframes` moves a keyframe: the clip's first and last frames, not its end a frame later.
    let (first, last) = it.frame_span(app.session.sequence_rate());
    let Some((_, param)) = super::shown_param(e, mask, pd.id) else { return };
    let param = param.as_ref();
    let coordinate = super::COORDINATES.iter().any(|(id, ..)| *id == pd.id);
    let pkey = mask.map_or_else(|| super::row_id(pd.id).into_owned(), |m| format!("mask{m}.{}", pd.id));
    let graph = graph_key(clip, idx, &pkey);
    let graphable = is_graphable(&param.value);
    let enabled = mask.is_some() || !super::keys::param_disabled(it, e, pd.id, mt);
    let animated = param.is_animated();
    // the arrow of a Position opens the rows of its X and Y, and while they are linked the curve of its speed
    let axes = mask.is_none() && pd.id == "position" && pd.animatable && matches!(param.value, ParamValue::Vec2(_));
    let opens = axes || animated && graphable;
    let open = app.ui.expanded_fx.contains(&graph);
    let navigator = (pd.animatable && animated).then(|| {
        let nav = super::key_nav(app, it, param);
        NavigatorState::new(nav.previous.is_some(), nav.next.is_some(), nav.here.is_some())
    });
    let content = RowContent::Param { effect: idx, mask, param: pd.id };
    let key = row_key(clip, &content);
    let row = PropertyRowInfo::new(
        key,
        RowKind::property(pd.animatable.then_some(animated), opens.then_some(open), navigator, mask.is_none() && !coordinate),
        param_label(pd),
    )
    // A mask's properties stand at its effect's property indent, as production's did, under the mask's own row.
    .depth(if coordinate || pd.group.is_some() { 2 } else { 1 })
    .enabled(enabled)
    .bounds(craft::timeline::time::TimeRange::from_bounds(first, last))
    .automation_key(format!("effectControls.{}.{pkey}", e.effect));
    b.infos.push(row);
    b.content.push(content);
    b.lanes.push(super::keys::lane_keys(clip, it, idx, mask, pd.id, param));
    if opens && open {
        // A drag in the graph of X or Y gives the two their own keyframes: the speed's row above it goes when the drag
        // ends, or the graph would jump away under the pointer.
        let dragged = b.held && app.graph_drag.as_ref().is_some_and(|drag| drag.began_linked(clip, idx));
        let graphs: &[bool] = match axes {
            true if animated && (dragged || !param.is_separated()) => &[true],
            true => &[],
            false => &[false, true],
        };
        for &speed in graphs {
            let content = RowContent::Detail { effect: idx, mask, param: pd.id, speed };
            b.infos.push(PropertyRowInfo::new(row_key(clip, &content), RowKind::Detail, "").enabled(enabled));
            b.content.push(content);
            b.lanes.push(LaneKeys::default());
        }
        for (id, ..) in super::COORDINATES.into_iter().filter(|_| axes) {
            if let Some((pd, _)) = super::shown_param(e, mask, id) {
                param_row(app, b, ParamAt { pd: pd.as_ref(), ..at }, mt);
            }
        }
    }
}

/// Whether a value has a graph: the one statement of which values are graphable.
pub(crate) fn is_graphable(value: &ParamValue) -> bool {
    matches!(value, ParamValue::Float(_) | ParamValue::Vec2(_))
}

/// The expansion key shared by effect and mask parameter graphs.
pub(crate) fn graph_key(clip: ClipId, idx: usize, pid: &str) -> String {
    format!("graph:{}:{idx}:{pid}", clip.0)
}

/// Shows the control for opening an effect's custom editor.
pub(crate) fn custom_setup_row(app: &mut FilmcraftApp, ui: &mut egui::Ui, clip: ClipId, idx: usize, effect: &str) {
    use craft::ui::buttons::Button;
    use craft::ui::contract::{Props as _, Show as _};

    if Button::new(tl!("Edit…")).automation_key(format!("effectControls.effect.{effect}.edit")).show(ui).clicked() {
        crate::panels::audio_fx_editor::open(app, ui.ctx(), crate::panels::audio_fx_editor::FxTarget::Clip { clip: clip.0, index: idx });
    }
}

/// Shows the menu requested for an effect group in the collection.
pub(crate) fn effect_menu(app: &mut FilmcraftApp, ui: &mut egui::Ui, clip: ClipId, it: &TrackItem, out: &PropertyRowsOutput, build: &RowsBuild) {
    use craft::ui::contract::{Props as _, Show as _, ShowContainer as _};
    use craft::ui::menu::{Menu, MenuItem};

    let Some(request) = &out.items.menu else { return };
    let Some(pos) = build.infos.iter().position(|row| row.key == request.key) else { return };
    let Some(content) = build.content.get(pos) else { return };
    if let RowContent::MaskGroup { effect, mask } = content {
        let mut remove = false;
        Menu::context(tl!("Mask"), &out.items.response).show(ui, |ui, _| {
            remove = MenuItem::new(tl!("Delete Mask")).show(ui).ran;
        });
        if remove && let Err(err) = app.session.execute("masks.remove", json!({"clip": clip.0, "effect": effect, "mask": mask})) {
            app.ui.status = err.to_string();
        }
        return;
    }
    if let RowContent::Param { effect, mask: None, param } = content {
        point_menu(app, ui, clip, it, *effect, param, &out.items.response);
        return;
    }
    let RowContent::Group { effect: idx } = content else { return };
    let Some(effect) = it.effects.get(*idx) else { return };
    let Some(def) = effect.def() else { return };
    let mut save = false;
    let mut clear = false;
    let mut reset = false;
    let mut apply_preset: Option<String> = None;
    // Move Up and Move Down: the place among the clip's other effects it takes, shown only where there is one
    let above = filmcraft_engine::effect_order::neighbour(&it.effects, *idx, -1);
    let below = filmcraft_engine::effect_order::neighbour(&it.effects, *idx, 1);
    let mut moved_to: Option<usize> = None;
    let fx_id = effect.effect.clone();
    let presets: Vec<String> = app.session.presets.all().into_iter().filter(|p| p.effects.iter().any(|x| x.effect == fx_id)).map(|p| p.name).collect();
    Menu::context(crate::i18n::t(def.name).to_owned(), &out.items.response).show(ui, |ui, _| {
        save = MenuItem::new(tl!("Save Preset…")).automation_key(format!("effectControls.effect.{}.savePreset", effect.effect)).show(ui).ran;
        // Presets that configure this effect: choosing one replaces this instance's settings in
        // place instead of adding a duplicate effect below it.
        Menu::submenu_row_keyed(ui, tl!("Apply Preset"), format!("effectControls.effect.{fx_id}.applyPreset"), true, None, |ui, _| {
            if presets.is_empty() {
                let _ = MenuItem::new(tl!("No Presets for This Effect")).show(ui);
            }
            for name in &presets {
                let item = MenuItem::new(crate::i18n::t(name).to_owned()).automation_key(format!("effectControls.effect.{fx_id}.applyPreset.{name}"));
                if item.show(ui).ran {
                    apply_preset = Some(name.clone());
                }
            }
        });
        reset = MenuItem::new(tl!("Reset Effect")).automation_key(format!("effectControls.effect.{}.resetEffect", effect.effect)).show(ui).ran;
        if above.is_some() || below.is_some() {
            ui.separator();
        }
        for (to, label, key) in [(above, tl!("Move Up"), "moveUp"), (below, tl!("Move Down"), "moveDown")] {
            if let Some(to) = to
                && MenuItem::new(label).automation_key(format!("effectControls.effect.{fx_id}.{key}")).show(ui).ran
            {
                moved_to = Some(to);
            }
        }
        if !def.intrinsic {
            ui.separator();
            clear = MenuItem::new(tl!("Clear")).show(ui).ran;
        }
    });
    if save {
        crate::panels::presets::open_save(app, ui.ctx(), clip.0, vec![*idx], def.name);
    }
    if let Some(name) = apply_preset
        && let Err(err) = app.session.execute("presets.applyEffect", json!({"clip": clip.0, "index": idx, "preset": name}))
    {
        app.ui.status = err.to_string();
    }
    if reset && let Err(err) = app.session.execute("effects.reset", json!({"clip": clip.0, "index": idx})) {
        app.ui.status = err.to_string();
    }
    if clear && let Err(err) = app.session.execute("effects.remove", json!({"clip": clip.0, "index": idx})) {
        app.ui.status = err.to_string();
    }
    if let Some(to) = moved_to {
        super::reorder::move_effect(app, clip, *idx, to);
    }
}

/// The menu of a point's row, and of the rows of its X and Y: it links the two again when they have their own keyframes.
fn point_menu(app: &mut FilmcraftApp, ui: &mut egui::Ui, clip: ClipId, it: &TrackItem, effect: usize, param: &str, opener: &egui::Response) {
    use craft::ui::contract::{Props as _, Show as _, ShowContainer as _};
    use craft::ui::menu::{Menu, MenuItem};

    let Some(e) = it.effects.get(effect) else { return };
    let point = filmcraft_project::Axis::split_id(param).map_or(param, |(point, _)| point);
    let Some(def) = e.def().and_then(|d| d.param(point)) else { return };
    let Some(p) = e.params.get(point).filter(|p| def.animatable && matches!(p.value, ParamValue::Vec2(_))) else { return };
    let mut link = false;
    Menu::context(crate::i18n::t(def.label).to_owned(), opener).show(ui, |ui, _| {
        link = MenuItem::new(tl!("Link X and Y")).enabled(p.is_separated()).automation_key("effectControls.rowMenu.linkCoordinates").show(ui).ran;
    });
    if link && let Err(err) = app.session.execute("effects.linkCoordinates", json!({"clip": clip.0, "effect": effect, "param": point})) {
        app.ui.status = err.to_string();
    }
}

/// Runs the row events of `out` (twirl, gate, stopwatch, navigator, reset) on `clip`.
pub(crate) fn handle_events(app: &mut FilmcraftApp, ui: &mut egui::Ui, clip: ClipId, it: &TrackItem, out: &PropertyRowsOutput, build: &RowsBuild) {
    effect_menu(app, ui, clip, it, out, build);
    for event in &out.items.events {
        let CollectionEvent::Item(key, event) = event else { continue };
        let Some(pos) = build.infos.iter().position(|row| row.key == *key) else { continue };
        let Some(content) = build.content.get(pos) else { continue };
        // A press on a row is a press in this panel, whether a pointer or an access click made it: the panel takes the
        // focus, as a press in any panel body does.
        if matches!(event, RowEvent::Pressed) {
            app.ui.focused = crate::dock::PanelKind::EffectControls;
        }
        let command = match content {
            RowContent::Group { effect: idx } => match event {
                RowEvent::Open(open) => {
                    let key = format!("{}:{idx}", clip.0);
                    app.ui.collapsed_fx.retain(|k| k != &key);
                    if !open {
                        app.ui.collapsed_fx.push(key);
                    }
                    None
                }
                RowEvent::Gate(_) => Some(("effects.toggleEnabled", json!({"clip": clip.0, "index": idx}))),
                RowEvent::Reset => Some(("effects.reset", json!({"clip": clip.0, "index": idx}))),
                RowEvent::Pressed => Some(("effects.select", json!({"clip": clip.0, "effect": idx}))),
                _ => None,
            },
            RowContent::ParamGroup { effect, group } => {
                if let RowEvent::Open(open) = event {
                    let key = group_key(clip, *effect, group);
                    app.ui.collapsed_fx.retain(|k| k != &key);
                    if !open {
                        app.ui.collapsed_fx.push(key);
                    }
                }
                None
            }
            RowContent::MaskGroup { effect, mask } => match event {
                RowEvent::Open(open) => {
                    let key = format!("mask:{}:{effect}:{mask}", clip.0);
                    app.ui.collapsed_fx.retain(|k| k != &key);
                    if !open {
                        app.ui.collapsed_fx.push(key);
                    }
                    None
                }
                RowEvent::Pressed => {
                    let selected = app.session.state.selected_mask == Some(filmcraft_engine::masks::MaskSel { clip, effect: *effect, mask: *mask });
                    Some(("masks.select", if selected { json!({"none": true}) } else { json!({"clip": clip.0, "effect": effect, "mask": mask}) }))
                }
                _ => None,
            },
            RowContent::Param { effect: idx, mask, param } => {
                let Some(e) = it.effects.get(*idx) else { continue };
                let p = filmcraft_engine::param_target::read(e, *mask, param);
                let mut args = json!({"clip": clip.0, "effect": idx, "param": param});
                if let Some(mask) = mask {
                    args["mask"] = json!(mask);
                }
                match event {
                    RowEvent::Animate(_) => Some(("effects.toggleAnimation", args)),
                    RowEvent::Graphs(open) => {
                        let pkey = mask.map_or_else(|| super::row_id(param).into_owned(), |m| format!("mask{m}.{param}"));
                        let key = graph_key(clip, *idx, &pkey);
                        app.ui.expanded_fx.retain(|k| k != &key);
                        if *open {
                            app.ui.expanded_fx.push(key);
                        }
                        None
                    }
                    RowEvent::Previous | RowEvent::Next => {
                        let nav = p.map(|p| super::key_nav(app, it, &p));
                        let at = nav.and_then(|nav| if matches!(event, RowEvent::Previous) { nav.previous } else { nav.next });
                        at.map(|at| ("playhead.set", json!({"time": at.0})))
                    }
                    // the command finds the key on the playhead's frame itself
                    RowEvent::ToggleKey => Some(("effects.addKeyframe", args)),
                    RowEvent::Reset | RowEvent::LabelDoubleClicked if mask.is_none() && !param.contains('.') => Some(("effects.resetParam", args)),
                    RowEvent::Pressed if mask.is_none() => Some(("effects.select", json!({"clip": clip.0, "effect": idx}))),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some((name, args)) = command
            && let Err(err) = app.session.execute(name, args)
        {
            app.ui.status = err.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_vr_gradients_keep_inactive_points_visible_and_protect_their_keys() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let seq = session.state.active_sequence.unwrap();
        let clip = session.active_sequence().unwrap().video_tracks[0].items[0].id;
        let item = std::sync::Arc::make_mut(&mut session.project).sequence_mut(seq).unwrap().find_item_mut(clip).unwrap().1;
        let mut old = filmcraft_project::find_effect("vr_color_gradients").unwrap().instance();
        let start = item.start;
        let mid = item.effect_time_at(start + Tick::from_seconds_f64(0.5));
        old.params.remove("point_count");
        for ids in &filmcraft_project::effect::VR_GRADIENT_POINTS[3..] {
            for &id in ids {
                old.params.remove(id);
            }
        }
        item.effects = vec![old];
        session.execute("timeline.select", json!({"clips": [clip.0]})).unwrap();
        let mut app = FilmcraftApp::new(session, &egui::Context::default());
        app.ui.focused = crate::dock::PanelKind::EffectControls;
        let enabled = |app: &mut FilmcraftApp, id: &str| {
            let (_, item, _) = super::super::selected_clips(app).remove(0);
            let mut rows = RowsBuild::default();
            effect_rows(app, &mut rows, clip, &item, Tick::ZERO);
            let index = rows.content.iter().position(|row| matches!(row, RowContent::Param { param, .. } if *param == id)).unwrap();
            rows.infos[index].enabled
        };
        assert!(enabled(&mut app, "point_count"));
        assert!(enabled(&mut app, "c3"));
        assert!(!enabled(&mut app, "p4_lon"));
        assert!(app.session.active_sequence().unwrap().find_item(clip).unwrap().1.effects[0].param("point_count").is_none());
        let count = |app: &mut FilmcraftApp, value: &str| {
            app.session.execute("effects.setParam", json!({"clip":clip.0,"effect":0,"param":"point_count","value":value})).unwrap();
        };
        count(&mut app, "8");
        assert!(enabled(&mut app, "p8_lon"));
        for (time, value) in [(start, 20.0), (start + Tick::from_seconds_f64(1.0), 80.0)] {
            let params = json!({"clip":clip.0,"effect":0,"param":"p4_lon","value":value,"keyframe":true,"time":time.0});
            app.session.execute("effects.setParam", params).unwrap();
        }
        let midpoint = |app: &FilmcraftApp| app.session.active_sequence().unwrap().find_item(clip).unwrap().1.effects[0].f64_at("p4_lon", mid);
        count(&mut app, "1");
        assert!(!enabled(&mut app, "p8_lon"));
        assert!(!enabled(&mut app, "c2"));
        assert!(enabled(&mut app, "p1_lat"));
        assert!(super::super::select_all_keyframes(&mut app));
        assert!(app.ui.keyframe_selection.is_empty());
        assert_eq!(midpoint(&app), 50.0);
        app.session.execute("effects.resetParam", json!({"clip":clip.0,"effect":0,"param":"point_count"})).unwrap();
        assert!(enabled(&mut app, "c3"));
        assert!(!enabled(&mut app, "c4"));
        app.session.execute("edit.undo", json!({})).unwrap();
        assert!(!enabled(&mut app, "c3"));
        app.session.execute("edit.redo", json!({})).unwrap();
        assert!(enabled(&mut app, "c3"));
        count(&mut app, "8");
        assert_eq!(midpoint(&app), 50.0);
        assert!(super::super::select_all_keyframes(&mut app));
        assert_eq!(app.ui.keyframe_selection.len(), 2);
        assert!(app.ui.keyframe_selection.iter().all(|k| k.param == "p4_lon"));
    }

    #[test]
    fn a_color_key_saved_without_remove_fringe_offers_it_switched_off() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let seq = session.state.active_sequence.unwrap();
        let clip = session.active_sequence().unwrap().video_tracks[0].items[0].id;
        let item = std::sync::Arc::make_mut(&mut session.project).sequence_mut(seq).unwrap().find_item_mut(clip).unwrap().1;
        let mut old = filmcraft_project::find_effect("color_key").unwrap().instance();
        old.params.remove("fringe");
        item.effects = vec![old];
        session.execute("timeline.select", json!({"clips": [clip.0]})).unwrap();
        let mut app = FilmcraftApp::new(session, &egui::Context::default());
        let row = |app: &mut FilmcraftApp, id: &str| {
            let (_, item, _) = super::super::selected_clips(app).remove(0);
            let mut rows = RowsBuild::default();
            effect_rows(app, &mut rows, clip, &item, Tick::ZERO);
            let index = rows.content.iter().position(|row| matches!(row, RowContent::Param { param, .. } if *param == id)).unwrap();
            (item.effects[0].param("fringe").unwrap().value.clone(), rows.infos[index].enabled)
        };
        assert_eq!(row(&mut app, "fringe"), (ParamValue::Bool(false), true));
        assert!(!row(&mut app, "thin").1);
        app.session.execute("effects.setParam", json!({"clip":clip.0,"effect":0,"param":"fringe","value":true})).unwrap();
        assert!(row(&mut app, "thin").1);
    }

    #[test]
    fn a_key_saved_without_its_newer_switch_offers_it_switched_off() {
        for (effect, switch) in [("luma_key", "fringe"), ("logo_cutout", "keep_colors")] {
            let mut session = filmcraft_engine::Session::default();
            session.execute("file.openDemoProject", json!({})).unwrap();
            let seq = session.state.active_sequence.unwrap();
            let clip = session.active_sequence().unwrap().video_tracks[0].items[0].id;
            let item = std::sync::Arc::make_mut(&mut session.project).sequence_mut(seq).unwrap().find_item_mut(clip).unwrap().1;
            let mut old = filmcraft_project::find_effect(effect).unwrap().instance();
            old.params.remove(switch);
            item.effects = vec![old];
            session.execute("timeline.select", json!({"clips": [clip.0]})).unwrap();
            let app = FilmcraftApp::new(session, &egui::Context::default());
            let (_, item, _) = super::super::selected_clips(&app).remove(0);
            assert_eq!(item.effects[0].param(switch).map(|p| p.value.clone()), Some(ParamValue::Bool(false)));
        }
    }

    #[test]
    fn folding_one_group_keeps_every_other_property_and_its_row_key() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let mut item = session.active_sequence().unwrap().video_tracks[0].items[0].clone();
        let mut app = FilmcraftApp::new(session, &egui::Context::default());
        for def in filmcraft_project::effect_defs().iter().filter(|d| d.params.iter().any(|p| p.group.is_some())) {
            item.effects = vec![def.instance()];
            let build = |app: &mut FilmcraftApp| {
                let mut rows = RowsBuild::default();
                effect_rows(app, &mut rows, item.id, &item, Tick::ZERO);
                rows
            };
            let open = build(&mut app);
            let mut group = None;
            let mut headings = std::collections::HashSet::new();
            let mut params = std::collections::HashSet::new();
            for row in &open.content {
                match *row {
                    RowContent::ParamGroup { group: name, .. } => {
                        assert!(headings.insert(name), "{} repeats {name}", def.id);
                        group = Some(name);
                    }
                    RowContent::Param { param, mask: None, .. } => {
                        assert!(params.insert(param));
                        let pd = def.param(param).unwrap();
                        if pd.group.is_some() {
                            assert_eq!(pd.group, group, "{}.{param}", def.id);
                        }
                    }
                    _ => {}
                }
            }
            assert_eq!(params.len(), def.params.len(), "{}", def.id);
            for name in headings {
                app.ui.collapsed_fx.push(group_key(item.id, 0, name));
                let folded = build(&mut app);
                app.ui.collapsed_fx.clear();
                let expected: Vec<_> = open
                    .infos
                    .iter()
                    .zip(&open.content)
                    .filter_map(|(info, row)| {
                        if let RowContent::Param { param, mask: None, .. } = row
                            && def.param(param).unwrap().group == Some(name)
                        {
                            return None;
                        }
                        Some(info.key)
                    })
                    .collect();
                assert_eq!(folded.infos.iter().map(|r| r.key).collect::<Vec<_>>(), expected, "{} / {name}", def.id);
            }
        }
    }
}
