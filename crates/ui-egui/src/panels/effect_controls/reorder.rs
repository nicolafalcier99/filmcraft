//! Dragging an effect's header row up or down Effect Controls moves the effect in its clip's stack
//! (`effects.reorder`), so the picture is drawn in the new order. A line across the list shows where the effect lands
//! while the button is held; the release moves it in one undo step, and Escape or a release where it already is moves
//! nothing. Only the clip's standard effects move, among themselves: Motion, Opacity, Volume and the other fixed
//! effects keep their places, and so do graphic layers. Move Up and Move Down in the effect's menu do the same by
//! keyboard.
//!
//! An effect or preset held over the panel from the Effects panel shows the same line, and its drop puts it there
//! ([`aim_drop`]).

use craft::behavior::{Cursor, CursorIcon, CursorPriority};
use craft::timeline::ui::RowKey;
use craft::ui::contract::ShownRow;
use egui::{Id, Pos2, Rect};
use filmcraft_project::{ClipId, TrackItem, TrackKind};
use serde_json::json;

use super::rows::{RowContent, RowsBuild};
use crate::FilmcraftApp;

/// How far the pointer moves up or down from the press before the press becomes a drag.
const START_DISTANCE: f32 = 6.0;

/// A press on an effect's header, and once it is a drag, where the effect would land.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    clip: ClipId,
    from: usize,
    press: Pos2,
    active: bool,
    /// The effect whose place the dragged one takes, and the height of the line that shows it; `None` where the
    /// release would leave the effect where it is.
    target: Option<(usize, f32)>,
}

/// An effect's rows as the list shows them this pass.
struct Shown {
    clip: ClipId,
    effect: usize,
    movable: bool,
    /// The header row.
    head: Rect,
    /// The header row and the rows of its parameters.
    span: Rect,
}

fn drag_id() -> Id {
    Id::unique("effectControls.effectDrag")
}

/// Which clip and content row `key` shows.
fn content_of<'a>(clips: &[(ClipId, TrackItem, TrackKind)], builds: &'a [RowsBuild], key: RowKey) -> Option<(ClipId, &'a RowContent)> {
    clips.iter().zip(builds).find_map(|((clip, _, _), build)| {
        let at = build.infos.iter().position(|row| row.key == key)?;
        Some((*clip, build.content.get(at)?))
    })
}

fn effect_of(content: &RowContent) -> Option<usize> {
    match content {
        RowContent::Heading(_) => None,
        RowContent::Group { effect }
        | RowContent::ParamGroup { effect, .. }
        | RowContent::CustomSetup { effect }
        | RowContent::MaskTools { effect }
        | RowContent::MaskGroup { effect, .. }
        | RowContent::MaskInverted { effect, .. }
        | RowContent::Param { effect, .. }
        | RowContent::Detail { effect, .. } => Some(*effect),
    }
}

/// The effects the list shows this pass, top to bottom, with the rects of their rows.
fn shown_effects(clips: &[(ClipId, TrackItem, TrackKind)], builds: &[RowsBuild], rows: &[ShownRow<RowKey>]) -> Vec<Shown> {
    let mut out: Vec<Shown> = Vec::new();
    for row in rows.iter().filter(|row| row.rect.is_finite() && row.rect.height() > 0.0) {
        let Some((clip, content)) = content_of(clips, builds, row.key) else { continue };
        let Some(effect) = effect_of(content) else { continue };
        if let Some(seen) = out.iter_mut().find(|s| s.clip == clip && s.effect == effect) {
            seen.span = seen.span.union(row.rect);
        } else if matches!(content, RowContent::Group { .. }) {
            let item = clips.iter().find(|(c, _, _)| *c == clip).map(|(_, item, _)| item);
            let movable = item.and_then(|item| item.effects.get(effect)).is_some_and(filmcraft_engine::effect_order::movable);
            out.push(Shown { clip, effect, movable, head: row.rect, span: row.rect });
        }
    }
    out
}

/// Where a drag of effect `from` of `clip` with the pointer at height `y` lands: the effect whose place it takes and
/// the height of the line between headers; `None` where the release would leave it where it is.
fn target(shown: &[Shown], clip: ClipId, from: usize, y: f32) -> Option<(usize, f32)> {
    let order: Vec<&Shown> = shown.iter().filter(|s| s.clip == clip && s.movable).collect();
    let at = order.iter().position(|s| s.effect == from)?;
    // the gap the pointer is nearest: before the first header whose middle is below it
    let gap = order.iter().filter(|s| s.head.center().y < y).count();
    if gap == at || gap == at + 1 {
        return None;
    }
    let line = order.get(gap).map_or_else(|| order.last().map_or(y, |s| s.span.bottom()), |s| s.head.top());
    let takes = if gap > at { gap - 1 } else { gap };
    Some((order.get(takes)?.effect, line))
}

/// Moves effect `from` of `clip` to the place of effect `to` (`effects.reorder`), for the drag and the menu. The
/// selected keyframes and the rows' kept states (closed, open graphs, graph range) name their effect by its index, so
/// they go with it; an open effect editor is told of the move.
pub(super) fn move_effect(app: &mut FilmcraftApp, clip: ClipId, from: usize, to: usize) {
    // follow what came before, so that this move is all that is left to follow
    app.key_moves.restore(&app.session, &mut app.ui);
    let before = app.session.active_sequence().and_then(|q| q.find_item(clip)).map(|(_, item)| item.effects.clone()).unwrap_or_default();
    let revision = app.session.revision;
    if let Err(err) = app.session.execute("effects.reorder", json!({"clip": clip.0, "from": from, "to": to})) {
        app.ui.status = err.to_string();
        return;
    }
    let mut moved = app.ui.keyframe_selection.clone();
    for key in moved.iter_mut().filter(|key| key.clip == clip.0) {
        if let Some(place) = filmcraft_engine::effect_order::new_place(&before, from, to, key.effect) {
            key.effect = place;
        }
    }
    // equal effects leave the list of effects as it was, so the rows are told of the move here
    super::keys::follow_rows(&mut app.ui, |of, effect| match filmcraft_engine::effect_order::new_place(&before, from, to, effect) {
        Some(place) if of == clip.0 => super::keys::Place::At(place),
        _ => super::keys::Place::Kept,
    });
    app.key_moves.record(&app.session, &mut app.ui.keyframe_selection, moved);
    app.key_moves.seen(&app.session);
    app.key_moves.moved_effect = Some(super::keys::EffectMove { revision, clip, from, to, before });
}

/// The line across the list, from `left` and `list` wide, at the height where an effect lands.
fn landing_line(ui: &egui::Ui, left: f32, list: f32, y: f32) {
    use craft::ui::runtime::env::Env;
    use craft::ui::style::StyleCx;
    let env = Env::of(ui);
    let sx = StyleCx::of_env(ui.ctx(), &env);
    let stroke = egui::Stroke::new(sx.tokens.stroke.heavy, sx.color(sx.tokens.color.accent.solid).egui());
    ui.painter().hline(left..=left + list, y, stroke);
}

/// Where a drop from the Effects panel puts its effect: in front of effect `before` of `clip`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Landing {
    pub clip: ClipId,
    pub before: usize,
}

fn landing_id() -> Id {
    Id::unique("effectControls.effectLanding")
}

/// Where the line stood in the last pass; `None` without a line, or with one below the clip's last effect.
pub(super) fn landing(ctx: &egui::Context) -> Option<Landing> {
    ctx.data(|d| d.get_temp(landing_id()))
}

/// The kind of clip that takes `effect` of the Effects panel as a standard effect. `None` for one that is not placed
/// among them, such as a preset of Motion alone.
fn taken_by(app: &FilmcraftApp, effect: &str) -> Option<TrackKind> {
    use filmcraft_project::EffectKind;
    if effect.starts_with(crate::drag::LUMETRI_PRESET_PREFIX) {
        return Some(TrackKind::Video);
    }
    let of = |kinds: &[(EffectKind, bool)]| {
        // a preset with effects of both kinds goes on the picture
        let video = kinds.iter().any(|(kind, _)| *kind != EffectKind::Audio);
        let placed = kinds.iter().any(|(kind, intrinsic)| !intrinsic && (*kind != EffectKind::Audio) == video);
        placed.then_some(if video { TrackKind::Video } else { TrackKind::Audio })
    };
    if let Some(name) = effect.strip_prefix(crate::drag::PRESET_PREFIX) {
        let preset = app.session.presets.find(name)?;
        return of(&preset.effects.iter().filter_map(|e| e.def()).map(|d| (d.kind, d.intrinsic)).collect::<Vec<_>>());
    }
    let def = filmcraft_project::find_effect(effect)?;
    of(&[(def.kind, def.intrinsic)])
}

/// While an effect or preset of the Effects panel is held over the panel: the line where the drop puts it, among the
/// standard effects of the clip that takes it, at the pointer's height. In front of the header the pointer is above the
/// middle of, behind the effect whose rows it is over, and last below them all.
pub(crate) fn aim_drop(
    app: &FilmcraftApp,
    ui: &egui::Ui,
    clips: &[(ClipId, TrackItem, TrackKind)],
    builds: &[RowsBuild],
    rows: &[ShownRow<RowKey>],
    list: f32,
) {
    use crate::drag::DragPayload;
    let held = craft::ui::sections::DropAction::<DragPayload>::accepting(ui).then(|| craft::ui::runtime::drag::dragging::<DragPayload>(ui.ctx())).flatten();
    let aimed = held.and_then(|(payload, pos)| {
        let DragPayload::Effect(effect) = &*payload else { return None };
        let kind = taken_by(app, effect)?;
        let (clip, item, _) = clips.iter().find(|(_, _, of)| *of == kind)?;
        let own: Vec<(usize, bool, Rect)> = rows
            .iter()
            .filter(|row| row.rect.is_finite() && row.rect.height() > 0.0)
            .filter_map(|row| {
                let (_, content) = content_of(clips, builds, row.key).filter(|(of, _)| of == clip)?;
                Some((effect_of(content)?, matches!(content, RowContent::Group { .. }), row.rect))
            })
            .collect();
        let movable = |i: &usize| item.effects.get(*i).is_some_and(filmcraft_engine::effect_order::movable);
        let places = || (0..item.effects.len()).filter(&movable);
        let above = own.iter().rfind(|(i, head, rect)| movable(i) && if *head { rect.center().y < pos.y } else { rect.top() <= pos.y });
        let before = match above {
            Some((above, _, _)) => places().find(|i| i > above),
            None => own.iter().map(|(i, _, _)| *i).find(|i| movable(i)).or_else(|| places().next()),
        };
        let head = own.iter().find(|(i, head, _)| *head && Some(*i) == before).map(|(_, _, rect)| rect.top());
        let last = own.last()?.2;
        Some((before.map(|before| Landing { clip: *clip, before }), last.left(), head.unwrap_or(last.bottom())))
    });
    if let Some((_, left, y)) = aimed {
        landing_line(ui, left, list, y.min(ui.clip_rect().bottom() - 1.0));
    }
    ui.ctx().data_mut(|d| match aimed.and_then(|(landing, _, _)| landing) {
        Some(landing) => {
            d.insert_temp(landing_id(), landing);
        }
        None => d.remove::<Landing>(landing_id()),
    });
}

/// Runs the header drag of one pass of Effect Controls: `rows` is where the list showed its rows, `list` the width of
/// its name column (a press in the lanes beside it is theirs).
pub(crate) fn drag_effects(
    app: &mut FilmcraftApp,
    ui: &egui::Ui,
    clips: &[(ClipId, TrackItem, TrackKind)],
    builds: &[RowsBuild],
    rows: &[ShownRow<RowKey>],
    list: f32,
) {
    let shown = shown_effects(clips, builds, rows);
    let (pressed, down, released, pos, escape) = ui.input(|i| {
        let p = &i.pointer;
        (p.primary_pressed(), p.primary_down(), p.primary_released(), p.interact_pos(), i.key_pressed(egui::Key::Escape))
    });
    let mut state: Option<Drag> = ui.ctx().data(|d| d.get_temp(drag_id()));
    if pressed {
        state = pos.and_then(|pos| {
            let hit = shown.iter().find(|s| s.movable && s.head.contains(pos) && pos.x <= s.head.left() + list)?;
            Some(Drag { clip: hit.clip, from: hit.effect, press: pos, active: false, target: None })
        });
    }
    if let Some(drag) = state.as_mut() {
        if escape {
            state = None;
        } else if down {
            if let Some(pos) = pos {
                drag.active |= (pos.y - drag.press.y).abs() >= START_DISTANCE;
                // a pass whose list showed no rows (one that only measures) keeps what the last one found
                if drag.active && !shown.is_empty() {
                    drag.target = target(&shown, drag.clip, drag.from, pos.y);
                }
            }
        } else {
            // released: a drag that ends over a new place moves the effect; a press that never moved was a click, and a
            // button let go while the panel was not shown moves nothing
            if let (true, true, Some((to, _))) = (released, drag.active, drag.target) {
                move_effect(app, drag.clip, drag.from, to);
            }
            state = None;
        }
    }
    if let Some(Drag { active: true, target, .. }) = state {
        // through the cursor service, which draws the closed hand of every other drag in its place
        craft::ui::runtime::cursor::request(ui.ctx(), Cursor::System(CursorIcon::Grabbing), CursorPriority::Drag);
        if let (Some((_, y)), Some(first)) = (target, shown.first()) {
            landing_line(ui, first.head.left(), list, y);
        }
    }
    ui.ctx().data_mut(|d| match state {
        Some(drag) => {
            d.insert_temp(drag_id(), drag);
        }
        None => d.remove::<Drag>(drag_id()),
    });
}
