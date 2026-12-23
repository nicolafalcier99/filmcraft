//! What the Timeline does with a hovering and a released drop: the preview rule per payload
//! type, the command a release runs, and the empty state's drop target.

use std::any::Any;
use std::sync::{Arc, OnceLock};

use craft::behavior::{DropOperation, IconId};
use craft::timeline::ui::{DropBand, DropHover, DropPreview, TimelineDrop};
use craft::timeline::{TrackId as LaneId, TrackKind as LaneKind};
use craft::ui::runtime::drag::{DropMark, DropTarget, OsFiles};
use egui::{Pos2, Rect};
use filmcraft_project::{ClipId, ItemId, Sequence, TrackId, TrackKind};
use filmcraft_time::{Tick, TimeRange};
use serde_json::{Value, json};

use crate::FilmcraftApp;
use crate::drag::DragPayload;
use crate::panels::source_drag::SourceDrag;

/// Where a drop is, as the hover and the release both report it.
struct Spot {
    track: Option<LaneId>,
    new_track: Option<LaneKind>,
    at: Tick,
    /// Cmd (Ctrl off macOS) is held: the drop inserts.
    cmd: bool,
}

impl Spot {
    fn of_hover<P>(hover: &DropHover<'_, P>) -> Self {
        Spot { track: hover.track, new_track: hover.new_track, at: hover.at, cmd: hover.mods.cmd }
    }

    fn of_drop<P>(drop: &TimelineDrop<P>) -> Self {
        Spot { track: drop.track, new_track: drop.new_track, at: drop.at, cmd: drop.mods.cmd }
    }
}

fn kind_of(kind: LaneKind) -> Option<TrackKind> {
    match kind {
        LaneKind::Video => Some(TrackKind::Video),
        LaneKind::Audio => Some(TrackKind::Audio),
        _ => None,
    }
}

fn lane_kind(kind: TrackKind) -> LaneKind {
    match kind {
        TrackKind::Video => LaneKind::Video,
        TrackKind::Audio => LaneKind::Audio,
    }
}

fn lane_id(id: TrackId) -> LaneId {
    LaneId(id.0)
}

/// Where a dropped item lands: on a row, or on a new track below the rows.
enum Dest {
    Row { kind: TrackKind, index: usize, id: u64 },
    New(TrackKind),
}

/// The destination of `item` at `spot`, refusing a row or a new track of a kind the item (or the
/// source selection) does not carry.
fn destination(app: &FilmcraftApp, seq: &Sequence, spot: &Spot, item: ItemId, source: Option<SourceDrag>) -> Option<Dest> {
    let carries = |kind: TrackKind| {
        source.is_none_or(|s| match kind {
            TrackKind::Video => s.video,
            TrackKind::Audio => s.audio,
        })
    };
    if let Some(id) = spot.track {
        let track = seq.track(TrackId(id.0))?;
        let index = seq.tracks(track.kind).iter().position(|t| t.id == track.id)?;
        if !carries(track.kind) {
            // A drag that carries only the other stream (Option or Control changed it while it was over this row, or
            // its own button asked for it) goes to that stream's track of the same number, so the pointer need not move.
            let other = match track.kind {
                TrackKind::Video => TrackKind::Audio,
                TrackKind::Audio => TrackKind::Video,
            };
            if !carries(other) || source.is_none() {
                return None;
            }
            let rows = seq.tracks(other);
            let paired = rows.get(index).or(rows.first())?;
            let index = rows.iter().position(|t| t.id == paired.id)?;
            return Some(Dest::Row { kind: other, index, id: paired.id.0 });
        }
        return Some(Dest::Row { kind: track.kind, index, id: track.id.0 });
    }
    let kind = kind_of(spot.new_track?)?;
    // a subclip carries its parent media's streams
    let (has_video, has_audio) = app.session.project.source_streams(item);
    let has = if kind == TrackKind::Video { has_video } else { has_audio };
    (has && carries(kind)).then_some(Dest::New(kind))
}

/// `source` as the keys held now make it, so a drag can change streams after it has started and show the change as it
/// goes: Option takes the sound alone, Control the picture alone, and with neither (or both) the drag is what it
/// started as. A stream the media lacks is not asked for. Command is not read here: it makes the drop insert.
fn held_streams(app: &FilmcraftApp, source: SourceDrag, mods: craft::keymap::Mods) -> SourceDrag {
    let (has_video, has_audio) = app.session.project.source_streams(source.item);
    match (mods.alt, mods.ctrl) {
        (true, false) if has_audio => SourceDrag { video: false, audio: true, ..source },
        (false, true) if has_video => SourceDrag { video: true, audio: false, ..source },
        _ => source,
    }
}

/// The streams Option (the sound alone) or Control (the picture alone) ask of dragged Project items, as `(video, audio)`;
/// `None` with neither or both held, the items go as they are.
fn held_item_streams(mods: craft::keymap::Mods) -> Option<(bool, bool)> {
    match (mods.alt, mods.ctrl) {
        (true, false) => Some((false, true)),
        (false, true) => Some((true, false)),
        _ => None,
    }
}

/// The icons the pointer carries during a drag towards the timeline `rect`: a film strip for the picture and a
/// waveform for the sound a drop would take with the keys held now. A Source drag shows them everywhere, as only the
/// timeline takes it; Project items show them over the timeline alone, as elsewhere the keys do not pick a stream.
pub(crate) fn pointer_icons(app: &FilmcraftApp, ctx: &egui::Context, rect: Rect) {
    use craft::ui::runtime::drag;
    let Some((payload, at)) = drag::dragging::<DragPayload>(ctx) else { return };
    let mods = drag::drop_modifiers(ctx);
    let (video, audio) = match &*payload {
        DragPayload::Source(source) => {
            let held = held_streams(app, *source, mods);
            (held.video, held.audio)
        }
        DragPayload::Item(items) if rect.contains(at) => {
            let (video, audio) = held_item_streams(mods).unwrap_or((true, true));
            let has = items.iter().map(|item| app.session.project.source_streams(*item));
            let (has_video, has_audio) = has.fold((false, false), |all, one| (all.0 || one.0, all.1 || one.1));
            (video && has_video, audio && has_audio)
        }
        _ => (false, false),
    };
    let icons = [(video, "film"), (audio, "audio")];
    drag::set_pointer_icons(ctx, icons.into_iter().filter(|(shown, _)| *shown).map(|(_, icon)| IconId::new(icon)).collect());
}

/// The `(video, audio)` destination track ids of a drop on the row `index` of `kind`: the other kind
/// goes on the track of the same number, else the first.
fn pair(seq: &Sequence, kind: TrackKind, index: usize, id: u64) -> (Value, Value) {
    match kind {
        TrackKind::Video => (json!(id), json!(seq.audio_tracks.get(index).or(seq.audio_tracks.first()).map(|t| t.id.0))),
        TrackKind::Audio => (json!(seq.video_tracks.get(index).or(seq.video_tracks.first()).map(|t| t.id.0)), json!(id)),
    }
}

/// #1887: the rows a Project drop fills, as bands named `dropPreview.<V or A><n>`: the picture from
/// the video destination up, the sound from the audio destination down. Of several files or Project
/// items dropped together, the `file`th (counted from 0) names its bands
/// `dropPreview.<V or A><n>.<file + 1>`, so no two bands share an automation key.
fn bands(seq: &Sequence, dest: &Dest, (vlanes, alanes): (usize, usize), range: TimeRange, cmd: bool, file: usize) -> Vec<DropBand> {
    let part = |letter: char, number: usize| {
        if file == 0 { format!("dropPreview.{letter}{number}") } else { format!("dropPreview.{letter}{number}.{}", file.saturating_add(1)) }
    };
    // first track index of each kind, `None` = a new track the drop adds
    let (video_first, audio_first) = match dest {
        Dest::Row { kind: TrackKind::Video, index, .. } => (Some(*index), Some(if *index < seq.audio_tracks.len() { *index } else { 0 })),
        Dest::Row { kind: TrackKind::Audio, index, .. } => (Some(if *index < seq.video_tracks.len() { *index } else { 0 }), Some(*index)),
        Dest::New(TrackKind::Video) => (None, (seq.video_tracks.len() < seq.audio_tracks.len()).then_some(seq.video_tracks.len())),
        Dest::New(TrackKind::Audio) => ((seq.audio_tracks.len() < seq.video_tracks.len()).then_some(seq.audio_tracks.len()), None),
    };
    let mut bands = Vec::new();
    for (kind, first, lanes, letter) in [(TrackKind::Video, video_first, vlanes, 'V'), (TrackKind::Audio, audio_first, alanes, 'A')] {
        for lane in 0..lanes {
            let band = match first {
                Some(i) => {
                    let at = i.saturating_add(lane);
                    seq.tracks(kind).get(at).map(|t| DropBand::new(range, part(letter, at.saturating_add(1))).track(lane_id(t.id)))
                }
                None => (lane == 0 && matches!(dest, Dest::New(k) if *k == kind))
                    .then(|| DropBand::new(range, part(letter, seq.tracks(kind).len().saturating_add(1))).new_track(lane_kind(kind))),
            };
            if let Some(band) = band {
                bands.push(if bands.is_empty() && cmd { band.tag(tl!("Insert").to_string()) } else { band });
            }
        }
    }
    bands
}

/// The bands a clip move past the outer row shows, one per moved clip named `newTrackPreview.<clip>`, each over the
/// track of its kind the move adds.
pub(crate) fn move_bands(ghosts: &[(ClipId, TrackKind, Tick, Tick)]) -> Vec<DropBand> {
    ghosts
        .iter()
        .map(|(clip, kind, start, duration)| {
            DropBand::new(TimeRange::new(*start, *duration), format!("newTrackPreview.{}", clip.0)).new_track(lane_kind(*kind))
        })
        .collect()
}

/// The source range a drop of the item places, which placement also counts lanes over: the
/// Source monitor's dragged range, else the range `timeline.place` takes of the item (its In to
/// Out marks, where it has them).
fn source_span(app: &FilmcraftApp, seq: &Sequence, item: ItemId, source: Option<SourceDrag>) -> TimeRange {
    let still = app.session.prefs.timeline.still_duration(seq.settings.frame_rate);
    source.map(|s| s.range).or_else(|| app.session.placed_range(item).filter(|r| r.duration.0 > 0)).unwrap_or(TimeRange::new(Tick::ZERO, still))
}

/// Where a drop at `cursor` puts a clip of `dur` of media that has `room` left from its In: the engine's own
/// calculation, at least a frame long.
fn drop_bounds(seq: &Sequence, cursor: Tick, dur: Tick, sound_only: bool, room: Tick) -> TimeRange {
    let rate = seq.settings.frame_rate;
    let (start, end) = filmcraft_engine::commands::placed_bounds(rate, cursor, dur, sound_only, room);
    TimeRange::from_bounds(start, end.max(start + rate.frame_duration()))
}

/// Where a drop at `cursor` puts `range` of `item`, which fills `vlanes` video tracks (none: a sound alone). An
/// unnested sequence's clips go in as long as they are.
fn item_bounds(app: &FilmcraftApp, seq: &Sequence, item: ItemId, range: TimeRange, cursor: Tick, vlanes: usize) -> TimeRange {
    match unnested_length(app, item, range) {
        Some(length) => TimeRange::new(seq.settings.frame_rate.snap_nearest(cursor), length),
        None => drop_bounds(seq, cursor, range.duration, vlanes == 0, filmcraft_engine::commands::media_room(&app.session, item, range.start)),
    }
}

fn item_preview(app: &FilmcraftApp, seq: &Sequence, spot: &Spot, item: ItemId, source: Option<SourceDrag>) -> Option<DropPreview> {
    let dest = destination(app, seq, spot, item, source)?;
    let range = source_span(app, seq, item, source);
    let lanes = app.session.placement_lanes(item, range, source.is_none_or(|s| s.video), source.is_none_or(|s| s.audio));
    let bands = bands(seq, &dest, lanes, item_bounds(app, seq, item, range, spot.at, lanes.0), spot.cmd, 0);
    (!bands.is_empty()).then_some(DropPreview::Bands(bands))
}

/// The preview of several Project items dropped together: the rows of each, one item after the other from the drop
/// time on, as `timeline.place` lays them. They all go to the rows of the first, whose bands keep their names; the
/// bands of the others end in the item's place in the drag (`dropPreview.A1.2`).
fn items_preview(app: &FilmcraftApp, seq: &Sequence, spot: &Spot, items: &[ItemId], held: Option<(bool, bool)>) -> Option<DropPreview> {
    let first = *items.first()?;
    // the streams the held keys ask of the first item stand for the drop's destination, as a Source drag's do
    let carried = held.map(|(video, audio)| SourceDrag { item: first, range: source_span(app, seq, first, None), video, audio });
    let dest = destination(app, seq, spot, first, carried)?;
    let (video, audio) = held.unwrap_or((true, true));
    let mut all = Vec::new();
    let mut cursor = spot.at;
    for (n, item) in items.iter().enumerate() {
        let range = source_span(app, seq, *item, None);
        let lanes = app.session.placement_lanes(*item, range, video, audio);
        // the next item starts where the previous clip ended
        let span = item_bounds(app, seq, *item, range, cursor, lanes.0);
        cursor = span.end();
        all.extend(bands(seq, &dest, lanes, span, spot.cmd && n == 0, n));
    }
    (!all.is_empty()).then_some(DropPreview::Bands(all))
}

/// With the nest toggle off a sequence goes in as its picture and sound clips, not as one clip: the length from the
/// start of `range` to where the last of them ends, as captions past them are left out. `None` for any other item.
fn unnested_length(app: &FilmcraftApp, item: ItemId, range: TimeRange) -> Option<Tick> {
    let q = app.session.project.item(item)?.as_sequence().filter(|q| q.multicam.is_none() && app.session.state.sequences_as_clips)?;
    let media = q.video_tracks.iter().chain(&q.audio_tracks).map(|t| t.end()).max().unwrap_or(Tick::ZERO);
    Some(Tick(media.min(range.end()).0.saturating_sub(range.start.0).max(0)))
}

/// The video track under the drop, for a template.
fn video_row<'s>(seq: &'s Sequence, spot: &Spot) -> Option<&'s filmcraft_project::Track> {
    seq.track(TrackId(spot.track?.0)).filter(|t| t.kind == TrackKind::Video)
}

fn template_preview(app: &FilmcraftApp, seq: &Sequence, spot: &Spot) -> Option<DropPreview> {
    // A rule has no time axis, so the outline covers the default still duration
    let span = TimeRange::new(spot.at, app.session.prefs.timeline.still_duration(seq.settings.frame_rate));
    Some(match video_row(seq, spot) {
        Some(track) => DropPreview::outline(lane_id(track.id), span),
        None => DropPreview::placeholder(None, spot.at, tl!("Graphics template").to_string()),
    })
}

/// The clip under a drop on a track.
struct Landing {
    clip: ClipId,
    start: Tick,
    end: Tick,
    track: LaneId,
    kind: TrackKind,
    locked: bool,
}

// The drop reports a row and a frame-snapped time, not a clip; the clip is the one on the row at that time
fn landing(seq: &Sequence, spot: &Spot) -> Option<Landing> {
    let track = seq.track(TrackId(spot.track?.0))?;
    let it = track.items.iter().find(|i| i.start <= spot.at && spot.at < i.end())?;
    Some(Landing { clip: it.id, start: it.start, end: it.end(), track: lane_id(track.id), kind: track.kind, locked: track.locked })
}

fn transition_kind(effect: &str) -> Option<TrackKind> {
    filmcraft_project::find_effect(effect).and_then(|d| match d.kind {
        filmcraft_project::EffectKind::VideoTransition => Some(TrackKind::Video),
        filmcraft_project::EffectKind::AudioTransition => Some(TrackKind::Audio),
        _ => None,
    })
}

/// A transition dropped over a clip's edge: the command parameters and what the preview shows.
struct TransitionPlan {
    command: &'static str,
    params: Value,
    range: TimeRange,
    cut: Tick,
    label: String,
}

/// Snaps the drop to the cut: Start at Cut, Center at Cut or End at Cut, by where the drop is
/// relative to it (beyond half the transition's span). `None` on a wrong-kind or locked track.
fn transition_plan(app: &FilmcraftApp, seq: &Sequence, effect: &str, l: &Landing, at: Tick) -> Option<TransitionPlan> {
    let kind = transition_kind(effect)?;
    if kind != l.kind || l.locked {
        return None;
    }
    // Hit-test the existing span before inferring the nearest edge. A custom
    // transition can extend past the middle of a short clip.
    let track = seq.track(TrackId(l.track.0))?;
    // Picture-only multicam cuts can split the audio under a single fade.
    // The fade still names only its first or last piece.
    let mut hits = track.transitions.iter().filter(|tr| {
        tr.range().contains(at) && (tr.from == Some(l.clip) || tr.to == Some(l.clip) || track.multicam_fade_span(tr).is_some_and(|span| span.contains(at)))
    });
    if let Some(tr) = hits.next() {
        if hits.next().is_some() {
            return None;
        }
        let (_, cut, _) = filmcraft_edit::transitions::bounds(track, tr)?;
        let sample = super::audio_grid(app, seq, track.id).map(|g| g.frame_duration());
        let alignment = filmcraft_edit::transitions::alignment_between(tr, cut, seq.settings.frame_rate.frame_duration(), sample);
        return Some(TransitionPlan {
            command: "sequence.setTransition",
            params: json!({"transition":tr.id.0,"effect":effect}),
            range: tr.range(),
            cut,
            label: crate::i18n::I18N.t(crate::i18n::lang(), alignment.label()).to_string(),
        });
    }
    let edge = if at - l.start < l.end - at { "in" } else { "out" };
    let mut params = json!({"effect": effect, "clip": l.clip.0, "edge": edge});
    let (_, tr) = filmcraft_engine::commands::preview_transition(&app.session, &params, kind).ok()?;
    let cut = if edge == "in" { l.start } else { l.end };
    let half = tr.duration.mul_ratio(1, 2);
    let align = if at < cut - half {
        filmcraft_edit::transitions::Alignment::End
    } else if at > cut + half {
        filmcraft_edit::transitions::Alignment::Start
    } else {
        filmcraft_edit::transitions::Alignment::Center
    };
    params["align"] = json!(align.id());
    let (_, tr) = filmcraft_engine::commands::preview_transition(&app.session, &params, kind).ok()?;
    let sample = super::audio_grid(app, seq, track.id).map(|g| g.frame_duration());
    let label = crate::i18n::I18N
        .t(crate::i18n::lang(), filmcraft_edit::transitions::alignment_between(&tr, cut, seq.settings.frame_rate.frame_duration(), sample).label())
        .to_string();
    Some(TransitionPlan { command: "effects.apply", params, range: TimeRange::new(tr.start, tr.duration), cut, label })
}

fn effect_preview(app: &FilmcraftApp, seq: &Sequence, spot: &Spot, effect: &str) -> Option<DropPreview> {
    let l = landing(seq, spot)?;
    if transition_kind(effect).is_some() {
        let plan = transition_plan(app, seq, effect, &l, spot.at)?;
        return Some(DropPreview::span(l.track, plan.range, plan.cut, plan.label));
    }
    // nothing it can change is on an unlocked track: no outline and no drop, as for a transition
    drop_changes(app, effect, l.clip)?;
    Some(DropPreview::outline(l.track, TimeRange::new(l.start, l.end - l.start)))
}

/// The preview rule of the items, sources, templates, effects and Media Browser files dragged over
/// the Timeline; bins are refused.
pub(crate) fn rule(app: &FilmcraftApp) -> impl Fn(&DropHover<'_, DragPayload>) -> Option<DropPreview> + '_ {
    move |hover| {
        let seq = app.session.active_sequence()?;
        let spot = Spot::of_hover(hover);
        match hover.payload {
            DragPayload::Item(items) => items_preview(app, seq, &spot, items, held_item_streams(hover.mods)),
            DragPayload::Source(source) => item_preview(app, seq, &spot, source.item, Some(held_streams(app, *source, hover.mods))),
            DragPayload::Template(_) => template_preview(app, seq, &spot),
            DragPayload::Effect(effect) => effect_preview(app, seq, &spot, effect),
            DragPayload::Files(paths) if !paths.is_empty() => {
                let paths: Vec<String> = paths.iter().map(|p| p.to_string_lossy().to_string()).collect();
                Some(files_preview(app, seq, &spot, &paths, true))
            }
            _ => None,
        }
    }
}

/// The length of the movie a dragged numbered still would import as (Settings ▸ Media ▸ Import
/// image sequences), found on a background thread.
pub(crate) struct SequenceProbe {
    path: String,
    /// Unset while the thread runs; `None`: the file imports as a single still.
    length: Arc<OnceLock<Option<Tick>>>,
}

impl SequenceProbe {
    fn start(app: &FilmcraftApp, path: String) -> Self {
        let length = Arc::new(OnceLock::new());
        let (services, slot, first) = (app.session.services.clone(), length.clone(), path.clone());
        let rate = filmcraft_engine::settings::timebase_rate(&app.session.prefs.media.indeterminate_timebase);
        let find = move || {
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                filmcraft_engine::media_pool::image_sequence_frames(&first, &*services).ok().filter(|f| f.len() > 1)?;
                filmcraft_engine::media_pool::open_image_sequence(&first, &*services, rate, &first).ok().map(|src| src.info().duration)
            }));
            let _ = slot.set(found.ok().flatten());
        };
        if cfg!(target_arch = "wasm32") {
            find();
        } else if std::thread::Builder::new().name("filmcraft-drop-sequence".into()).spawn(find).is_err() {
            let _ = length.set(None);
        }
        SequenceProbe { path, length }
    }
}

/// The one file a drag would import by itself, which `file.import` may take for an image sequence:
/// the only OS or Media Browser file not yet in the project.
fn lone_import(app: &FilmcraftApp, os_paths: &[String], browser_paths: &[String]) -> Option<String> {
    let fresh: Vec<&String> =
        os_paths.iter().chain(browser_paths).filter(|p| filmcraft_engine::media_browser::item_for_path(&app.session, p).is_none()).collect();
    match fresh.as_slice() {
        [one] => Some((*one).clone()),
        _ => None,
    }
}

/// Start non-blocking probes for the files being dragged, so the Timeline drop preview knows their
/// video/audio streams and durations without stalling the UI thread.
pub(crate) fn pump_probes(app: &mut FilmcraftApp, ctx: &egui::Context) {
    // every OS file is probed; one the project holds already previews as its item all the same
    let os_paths: Vec<String> = if app.session.prefs.timeline.drop_import_to_timeline {
        ctx.input(|i| i.raw.hovered_files.iter().filter_map(|f| f.path.as_ref().map(|p| p.to_string_lossy().into_owned())).collect())
    } else {
        Vec::new()
    };
    // A cached probe may describe an older file at the path (re-rendered, or still being written
    // when last hovered): each file of a drag is probed afresh, once.
    // A probe still running from before the drag is waited out and its result dropped.
    app.tl.drag_probed.retain(|p| os_paths.contains(p));
    let mut pending = false;
    for path in &os_paths {
        if !app.tl.drag_probed.contains(path) {
            if !filmcraft_engine::media_browser::forget_probe(&mut app.session, path) {
                pending = true;
                continue;
            }
            app.tl.drag_probed.insert(path.clone());
        }
        if filmcraft_engine::media_browser::probe_background(&mut app.session, path).is_none() {
            pending = true;
        }
    }
    let browser_paths: Vec<String> = match craft::ui::runtime::drag::active::<DragPayload>(ctx).as_deref() {
        Some(DragPayload::Files(paths)) => paths.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        _ => Vec::new(),
    };
    let lone = lone_import(app, &os_paths, &browser_paths)
        .filter(|p| app.session.prefs.media.import_image_sequences && filmcraft_media::sequence::Numbered::parse(p).is_some());
    // kept only while its file is dragged: the next drag sees the folder as it is then
    app.tl.sequence_probe = match (lone, app.tl.sequence_probe.take()) {
        (Some(path), Some(probe)) if probe.path == path => Some(probe),
        (Some(path), _) => Some(SequenceProbe::start(app, path)),
        (None, _) => None,
    };
    pending |= app.tl.sequence_probe.as_ref().is_some_and(|p| p.length.get().is_none());
    if pending {
        ctx.request_repaint_after(crate::panels::media_browser::PROBE_POLL);
    }
}

fn files_dest(seq: &Sequence, spot: &Spot) -> Option<Dest> {
    let track = spot.track.and_then(|id| seq.track(TrackId(id.0))).or_else(|| seq.video_tracks.first())?;
    let index = seq.tracks(track.kind).iter().position(|t| t.id == track.id)?;
    Some(Dest::Row { kind: track.kind, index, id: track.id.0 })
}

/// The `(video, audio)` lane counts, the duration of the file at `path` as a drop places it and the media it has for
/// it. A file already in the project counts as its item does. Any other is imported: it counts as the image sequence
/// it starts, else by its probe, else by its
/// extension (a probe still running, or one that failed, as `timeline.place` imports such files
/// anyway). `browser`: a Media Browser drag, whose cached probe counts as it stands.
fn file_lanes_and_duration(app: &FilmcraftApp, seq: &Sequence, path: &str, browser: bool) -> Option<((usize, usize), Tick, Tick)> {
    if let Some(item) = filmcraft_engine::media_browser::item_for_path(&app.session, path) {
        let range = source_span(app, seq, item, None);
        let lanes = app.session.placement_lanes(item, range, true, true);
        let room = filmcraft_engine::commands::media_room(&app.session, item, range.start);
        return (lanes != (0, 0)).then_some((lanes, range.duration, room));
    }
    if let Some(probe) = app.tl.sequence_probe.as_ref().filter(|p| p.path == path)
        && let Some(&Some(length)) = probe.length.get()
    {
        return Some(((1, 0), length, length));
    }
    let still = app.session.prefs.timeline.still_duration(seq.settings.frame_rate);
    // an OS file's cached probe counts only once this drag has refreshed it
    if (browser || app.tl.drag_probed.contains(path))
        && let Some(Some(info)) = app.session.browser.probes.get(path)
    {
        let vlanes = usize::from(info.video.is_some() || info.kind == filmcraft_media::MediaKind::Still);
        let alanes = info.audio_streams.len().min(filmcraft_media::MAX_AUDIO_STREAMS);
        if vlanes == 0 && alanes == 0 {
            return None;
        }
        let dur = if info.kind == filmcraft_media::MediaKind::Still || info.duration.0 <= 0 { still } else { info.duration };
        return Some(((vlanes, alanes), dur, dur));
    }
    match filmcraft_engine::media_browser::kind_of(path) {
        Some("video") => Some(((1, 1), still, still)),
        Some("audio") => Some(((0, 1), still, still)),
        Some("image") => Some(((1, 0), still, still)),
        _ => None,
    }
}

/// Preview every video and audio track each hovered file will fill, sized to its probed duration
/// and laid out end to end as `timeline.place` places them; falls back to a placeholder for
/// folders or unrecognized files.
fn files_preview(app: &FilmcraftApp, seq: &Sequence, spot: &Spot, paths: &[String], browser: bool) -> DropPreview {
    let Some(dest) = files_dest(seq, spot) else {
        return files_placeholder(seq, spot, paths.len());
    };
    let mut cursor = spot.at;
    let mut all_bands = Vec::new();
    for (file, path) in paths.iter().enumerate() {
        let Some((lanes, dur, room)) = file_lanes_and_duration(app, seq, path, browser) else {
            continue;
        };
        // the next file starts where the previous clip ended. Files always overwrite, so no band is tagged Insert.
        let span = drop_bounds(seq, cursor, dur, lanes.0 == 0, room);
        cursor = span.end();
        all_bands.extend(bands(seq, &dest, lanes, span, false, file));
    }
    if all_bands.is_empty() { files_placeholder(seq, spot, paths.len()) } else { DropPreview::Bands(all_bands) }
}

/// A placeholder where `count` dropped files would start: on the hovered row, else the first
/// video track.
fn files_placeholder(seq: &Sequence, spot: &Spot, count: usize) -> DropPreview {
    let track = spot.track.or_else(|| seq.video_tracks.first().map(|t| lane_id(t.id)));
    let label = if count == 1 { tl!("1 file").to_string() } else { tlf!("{n} files", n = count) };
    DropPreview::placeholder(track, spot.at, label)
}

/// The paths of the OS files that have one; a handle-only file reaches the window intake instead.
fn paths_of(files: &OsFiles) -> Vec<String> {
    files.files.iter().filter_map(|f| f.path.as_ref()).map(|p| p.to_string_lossy().to_string()).collect()
}

/// The preview rule of OS files over the Timeline: previews every video and audio track they will
/// fill, only while dropping imports to the Timeline and at least one file has a path.
pub(crate) fn files_rule(app: &FilmcraftApp) -> impl Fn(&DropHover<'_, OsFiles>) -> Option<DropPreview> + '_ {
    move |hover| {
        if !app.session.prefs.timeline.drop_import_to_timeline {
            return None;
        }
        let paths = paths_of(hover.payload);
        if paths.is_empty() {
            return None;
        }
        let seq = app.session.active_sequence()?;
        Some(files_preview(app, seq, &Spot::of_hover(hover), &paths, false))
    }
}

/// Runs a released drop: places items, sources and OS files, applies templates and effects.
pub(crate) fn apply(app: &mut FilmcraftApp, ctx: &egui::Context, drop: &TimelineDrop<Arc<dyn Any + Send + Sync>>) {
    let spot = Spot::of_drop(drop);
    if let Some(payload) = drop.payload.downcast_ref::<DragPayload>() {
        match payload {
            DragPayload::Item(items) => place_items(app, ctx, &spot, items, None, held_item_streams(drop.mods)),
            DragPayload::Source(source) => place_items(app, ctx, &spot, &[source.item], Some(held_streams(app, *source, drop.mods)), None),
            DragPayload::Template(template) => apply_template(app, &spot, template),
            DragPayload::Effect(effect) => apply_effect(app, &spot, effect),
            DragPayload::Files(paths) => place_browser_files(app, ctx, &spot, paths),
            DragPayload::Bin(_) => {}
        }
    } else if let Some(files) = drop.payload.downcast_ref::<OsFiles>() {
        place_files(app, ctx, &spot, files);
    }
}

fn fail(app: &mut FilmcraftApp, e: impl ToString) {
    app.ui.status = e.to_string();
}

/// Places the dropped items as one edit: several selected items go back to back.
fn place_items(app: &mut FilmcraftApp, ctx: &egui::Context, spot: &Spot, items: &[ItemId], source: Option<SourceDrag>, held: Option<(bool, bool)>) {
    let Some(first) = items.first() else { return };
    let params = {
        let Some(seq) = app.session.active_sequence() else { return };
        // the streams the held keys ask of dragged Project items stand for the drop's destination, as a Source drag's do
        let carried = source.or_else(|| held.map(|(video, audio)| SourceDrag { item: *first, range: source_span(app, seq, *first, None), video, audio }));
        let Some(dest) = destination(app, seq, spot, *first, carried) else { return };
        let (video, audio) = match dest {
            Dest::Row { kind, index, id } => pair(seq, kind, index, id),
            // the other stream goes on the track of the same number, or on a new one as well
            Dest::New(TrackKind::Video) => (json!("new"), seq.audio_tracks.get(seq.video_tracks.len()).map_or(json!("new"), |t| json!(t.id.0))),
            Dest::New(TrackKind::Audio) => (seq.video_tracks.get(seq.audio_tracks.len()).map_or(json!("new"), |t| json!(t.id.0)), json!("new")),
        };
        let mut params = json!({"track": video, "audioTrack": audio, "time": spot.at.0, "insert": spot.cmd});
        match items {
            [one] => params["item"] = json!(one.0),
            many => params["items"] = json!(many.iter().map(|i| i.0).collect::<Vec<_>>()),
        }
        if let Some(source) = source {
            params["sourceIn"] = json!(source.range.start.0);
            params["duration"] = json!(source.range.duration.0);
            params["video"] = json!(source.video);
            params["audio"] = json!(source.audio);
        } else if let Some((video, audio)) = held {
            params["video"] = json!(video);
            params["audio"] = json!(audio);
        }
        params
    };
    if let Err(e) = crate::panels::clip_mismatch::execute(app, ctx, "timeline.place", params) {
        fail(app, e);
    }
}

fn apply_template(app: &mut FilmcraftApp, spot: &Spot, template: &str) {
    let mut params = json!({"template": template, "time": spot.at.0});
    if let Some(seq) = app.session.active_sequence()
        && let Some(track) = video_row(seq, spot)
        && let Some(index) = seq.video_tracks.iter().position(|t| t.id == track.id)
    {
        params["track"] = json!(index);
    }
    if let Err(e) = app.session.execute("graphics.template.apply", params) {
        fail(app, e);
    }
}

/// `None` when an effect or preset dropped on `clip` could change nothing on `clip` itself, so the rest of the selection
/// is not changed in its place. An audio effect changes the linked sound of a picture, so the sound's track decides; a
/// picture without one stands for itself, so the command can say what is missing.
fn drop_changes(app: &FilmcraftApp, effect: &str, clip: ClipId) -> Option<()> {
    let audio = filmcraft_project::find_effect(effect).is_some_and(|d| d.kind == filmcraft_project::EffectKind::Audio);
    let sounds = if audio { filmcraft_engine::commands::audio_effect_targets(&app.session, &[clip]) } else { Vec::new() };
    let targets = if sounds.is_empty() { vec![clip] } else { sounds };
    filmcraft_engine::commands::unlocked_effect_targets(&app.session, &targets).ok()?;
    Some(())
}

/// The clips an effect or preset dropped on `clip` goes on, and whether they are the whole selection: it is, when
/// `clip` is one of the selected clips. `None` as for [`drop_changes`].
fn dropped_on(app: &FilmcraftApp, effect: &str, clip: ClipId) -> Option<(Vec<ClipId>, bool)> {
    drop_changes(app, effect, clip)?;
    let selection = &app.session.state.selection;
    let whole = selection.contains(&clip);
    // an id of a clip that is gone may still be selected, and the engine refuses one that is named
    if !whole {
        return Some((vec![clip], false));
    }
    let there: std::collections::HashSet<ClipId> = app.session.active_sequence()?.all_tracks().flat_map(|t| &t.items).map(|i| i.id).collect();
    Some((selection.iter().copied().filter(|c| there.contains(c)).collect(), true))
}

/// Applies a dropped effect or preset to the clip under the pointer and selects that clip; dropped
/// on one of the selected clips, it goes to the whole selection, as a double-click on its row does,
/// and the selection stays. A transition goes on the edge under the pointer.
fn apply_effect(app: &mut FilmcraftApp, spot: &Spot, effect: &str) {
    let (clip, transition) = {
        let Some(seq) = app.session.active_sequence() else { return };
        let Some(l) = landing(seq, spot) else { return };
        let transition = if transition_kind(effect).is_some() {
            let Some(plan) = transition_plan(app, seq, effect, &l, spot.at) else { return };
            Some((plan.command, plan.params))
        } else {
            None
        };
        (l.clip, transition)
    };
    // a clip that can take nothing is sent alone, so the engine's refusal names the lock
    let (clips, whole) = transition.is_none().then(|| dropped_on(app, effect, clip)).flatten().unwrap_or_else(|| (vec![clip], false));
    let clips: Vec<u64> = clips.iter().map(|c| c.0).collect();
    let result = if let Some(name) = effect.strip_prefix("preset:") {
        app.session.execute("presets.apply", json!({"preset": name, "clips": clips}))
    } else if let Some(name) = effect.strip_prefix(crate::drag::LUMETRI_PRESET_PREFIX) {
        app.session.execute("lumetri.applyPreset", json!({"name": name, "clips": clips}))
    } else if let Some((command, params)) = transition {
        app.session.execute(command, params)
    } else {
        app.session.execute("effects.apply", json!({"effect": effect, "clips": clips}))
    };
    match result {
        Ok(_) if whole => {}
        Ok(_) => {
            if let Err(e) = app.session.execute("timeline.select", json!({"clips": [clip.0]})) {
                fail(app, e);
            }
        }
        Err(e) => fail(app, e),
    }
}

/// Places the dropped files that have a path end to end from the drop point, as one edit: a file already in the
/// project as its item, the others imported first.
fn place_files(app: &mut FilmcraftApp, ctx: &egui::Context, spot: &Spot, files: &OsFiles) {
    let paths = paths_of(files);
    if paths.is_empty() {
        return;
    }
    // Craft Link: an EffectCraft project opens Import EffectCraft Composition, whose chosen compositions are placed
    // at the drop point; a `.craftlink` among the rest imports and places as any media file
    let (projects, paths) = crate::craft_link_clipboard::split_projects(paths);
    if let Some(project) = projects.first() {
        let place = place_params(app, spot);
        let bin = app.import_bin().0;
        match crate::panels::craft_link::open_import_placed(app, ctx, project, Some(bin), place) {
            Ok(_) => app.say_projects_left_out(projects.len()),
            Err(e) => fail(app, e),
        }
    }
    if paths.is_empty() {
        return;
    }
    let items = dragged_items(app, ctx, &paths);
    place_imported(app, ctx, spot, &items);
}

/// Places Media Browser files: a file already in the project as its item, the others imported
/// first, so a drag imports only what is new (#1360).
fn place_browser_files(app: &mut FilmcraftApp, ctx: &egui::Context, spot: &Spot, paths: &[std::path::PathBuf]) {
    let paths: Vec<String> = paths.iter().map(|p| p.to_string_lossy().to_string()).collect();
    let items = dragged_items(app, ctx, &paths);
    place_imported(app, ctx, spot, &items);
}

/// Dragged OS or Media Browser files as items, in the order they were dragged: a file already in the project as
/// its item, the others imported first. A file that does not import is left out; an import its path
/// does not lead back to still goes in, after the rest.
fn dragged_items(app: &mut FilmcraftApp, ctx: &egui::Context, paths: &[String]) -> Vec<ItemId> {
    let known = |app: &FilmcraftApp, path: &String| filmcraft_engine::media_browser::item_for_path(&app.session, path.as_str());
    let fresh: Vec<String> = paths.iter().filter(|p| known(app, p).is_none()).cloned().collect();
    // a project file among them opens instead, and nothing of the drag goes into either project; with none held
    // already the import's own order stands
    let opens = paths.iter().any(|p| std::path::Path::new(p).extension().is_some_and(|e| e.eq_ignore_ascii_case("fcproj")));
    if opens || fresh.len() == paths.len() {
        return app.import_paths(ctx, paths.to_vec());
    }
    let imported = if fresh.is_empty() { Vec::new() } else { app.import_paths(ctx, fresh) };
    let mut items: Vec<ItemId> = paths.iter().filter_map(|p| known(app, p)).collect();
    for item in imported {
        if !items.contains(&item) {
            items.push(item);
        }
    }
    items
}

/// Places `items` back to back from the drop, over the dropped-on row and its pair.
fn place_imported(app: &mut FilmcraftApp, ctx: &egui::Context, spot: &Spot, items: &[ItemId]) {
    if items.is_empty() {
        return;
    }
    let Some(mut params) = place_params(app, spot) else { return };
    params["items"] = json!(items.iter().map(|i| i.0).collect::<Vec<_>>());
    if let Err(e) = crate::panels::clip_mismatch::execute(app, ctx, "timeline.place", params) {
        fail(app, e);
    }
}

/// The `timeline.place` params of a drop at `spot`, over the dropped-on row and its pair, without `items`; none
/// without a sequence or a track.
fn place_params(app: &FilmcraftApp, spot: &Spot) -> Option<Value> {
    let seq = app.session.active_sequence()?;
    let track = spot.track.and_then(|id| seq.track(TrackId(id.0))).or_else(|| seq.video_tracks.first())?;
    let index = seq.tracks(track.kind).iter().position(|t| t.id == track.id)?;
    let (video, audio) = pair(seq, track.kind, index, track.id.0);
    Some(json!({"track": video, "audioTrack": audio, "time": spot.at.0, "insert": false}))
}

/// What a drop on the empty Timeline carries.
pub(crate) enum EmptyDrop {
    /// Project items: they make the sequence.
    Items(Vec<ItemId>),
    /// OS files: those already in the project go in as their items, the others are imported.
    Paths(Vec<String>),
    /// Media Browser files: those already in the project go in as their items, the others are imported.
    BrowserFiles(Vec<String>),
}

/// The empty Timeline's drop target over `rect`; `import` is the "drop imports to the timeline"
/// setting, which OS files need.
pub(crate) struct EmptyTarget {
    rect: Rect,
    import: bool,
}

/// The empty state's drop target.
pub(crate) fn empty_rule(rect: Rect, import: bool) -> EmptyTarget {
    EmptyTarget { rect, import }
}

impl DropTarget<DragPayload> for EmptyTarget {
    type Drop = EmptyDrop;

    fn accept(&self, payload: &DragPayload, _at: Pos2, _op: DropOperation) -> Option<EmptyDrop> {
        match payload {
            DragPayload::Item(items) if !items.is_empty() => Some(EmptyDrop::Items(items.clone())),
            DragPayload::Files(paths) if !paths.is_empty() => Some(EmptyDrop::BrowserFiles(paths.iter().map(|p| p.to_string_lossy().to_string()).collect())),
            _ => None,
        }
    }

    fn mark(&self, _drop: &EmptyDrop) -> DropMark {
        DropMark::Into(self.rect)
    }
}

impl DropTarget<OsFiles> for EmptyTarget {
    type Drop = EmptyDrop;

    fn accept(&self, payload: &OsFiles, _at: Pos2, _op: DropOperation) -> Option<EmptyDrop> {
        let paths = paths_of(payload);
        (self.import && !paths.is_empty()).then_some(EmptyDrop::Paths(paths))
    }

    fn mark(&self, _drop: &EmptyDrop) -> DropMark {
        DropMark::Into(self.rect)
    }
}

/// Makes the first sequence from a drop on the empty Timeline: project items in selection order in one
/// undo step; of files, those not in the project yet are imported, the first makes the sequence and the rest follow it back to back.
pub(crate) fn empty_apply(app: &mut FilmcraftApp, ctx: &egui::Context, drop: EmptyDrop) {
    match drop {
        EmptyDrop::Items(items) => {
            let ids: Vec<u64> = items.iter().map(|i| i.0).collect();
            if let Err(e) = app.session.execute("file.newSequence", json!({"fromItems": ids})) {
                fail(app, e);
            }
        }
        EmptyDrop::Paths(paths) => {
            // Craft Link: an EffectCraft project opens Import EffectCraft Composition; Import makes a sequence from
            // the chosen compositions
            let (projects, paths) = crate::craft_link_clipboard::split_projects(paths);
            if let Some(project) = projects.first() {
                let bin = app.import_bin().0;
                match crate::panels::craft_link::open_import_placed(app, ctx, project, Some(bin), Some(json!({}))) {
                    Ok(_) => app.say_projects_left_out(projects.len()),
                    Err(e) => fail(app, e),
                }
            }
            if paths.is_empty() {
                return;
            }
            let items = dragged_items(app, ctx, &paths);
            sequence_from(app, &items);
        }
        EmptyDrop::BrowserFiles(paths) => {
            let items = dragged_items(app, ctx, &paths);
            sequence_from(app, &items);
        }
    }
}

/// Makes a sequence from the first of `items` and places the rest back to back after it, each from
/// the end of what is placed so far: the length the placement gave a clip (a still's is the Still
/// Image Default Duration), not its media's.
fn sequence_from(app: &mut FilmcraftApp, items: &[ItemId]) {
    let Some((first, rest)) = items.split_first() else { return };
    if let Err(e) = app.session.execute("file.newSequence", json!({"fromItem": first.0})) {
        fail(app, e);
        return;
    }
    let end = |app: &FilmcraftApp| app.session.active_sequence().map_or(Tick::ZERO, |q| q.duration());
    for item in rest {
        let params = json!({"item": item.0, "time": end(app).0, "insert": false});
        if let Err(e) = app.session.execute("timeline.place", params) {
            fail(app, e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review on storytold/filmcraft#6616: a Source monitor drag previews the length its drop places, on the sequence's
    /// frame grid and at least one frame long, also for a range under half a sequence frame or between two frames.
    #[test]
    fn a_source_drag_previews_the_length_its_drop_places() {
        for tenths in [3, 26] {
            let mut s = filmcraft_engine::Session::default();
            s.execute("file.newSequence", json!({"name": "Drop", "width": 1280, "height": 720, "fps": 10})).unwrap();
            let item = ItemId(s.execute("file.newBarsAndTone", json!({"seconds": 5.0})).unwrap()["item"].as_u64().unwrap());
            let frame = s.sequence_rate().frame_duration();
            let range = TimeRange::new(Tick::ZERO, Tick(frame.0 * tenths / 10));
            let mut app = FilmcraftApp::new(s, &egui::Context::default());
            let seq = app.session.active_sequence().unwrap().clone();
            let span = source_span(&app, &seq, item, Some(SourceDrag { item, range, video: true, audio: false }));
            let previewed = item_bounds(&app, &seq, item, span, Tick::ZERO, 1).duration;
            let params = json!({"item": item.0, "track": "V1", "time": 0, "sourceIn": 0, "duration": range.duration.0, "video": true, "audio": false});
            let placed = ClipId(app.session.execute("timeline.place", params).unwrap()["clips"][0].as_u64().unwrap());
            let placed = app.session.active_sequence().unwrap().find_item(placed).unwrap().1.duration;
            assert_eq!(previewed, placed, "{tenths} tenths of a frame: the preview is as long as the clip the drop places");
        }
    }

    /// An effect dropped on a selected clip goes to the selection's clips; a selected id the sequence no longer holds is
    /// left out, as the engine refuses a clip id that is named and unknown.
    #[test]
    fn a_drop_on_the_selection_leaves_out_a_clip_that_is_gone() {
        let mut s = filmcraft_engine::Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let clip = s.active_sequence().unwrap().video_tracks[0].items[0].id;
        s.state.selection = vec![clip, ClipId(999_999)];
        let app = FilmcraftApp::new(s, &egui::Context::default());
        assert_eq!(dropped_on(&app, "gaussian_blur", clip), Some((vec![clip], true)));
    }

    /// A Source monitor drag takes its streams from the keys held now, as the pointer moves and at the release: Option
    /// drags the sound alone, Control the picture alone, and with neither the drag is what it started as. A stream the
    /// media lacks is not asked for.
    #[test]
    fn a_source_drag_takes_its_streams_from_the_held_keys() {
        use craft::keymap::Mods;
        let mut s = filmcraft_engine::Session::default();
        s.execute("file.newSequence", json!({"name": "Drop", "width": 1280, "height": 720, "fps": 10})).unwrap();
        let item = ItemId(s.execute("file.newBarsAndTone", json!({"seconds": 5.0})).unwrap()["item"].as_u64().unwrap());
        assert_eq!(s.project.source_streams(item), (true, true), "setup: the item has picture and sound");
        let app = FilmcraftApp::new(s, &egui::Context::default());
        let range = TimeRange::new(Tick::ZERO, Tick(100));
        let drag = |video, audio| SourceDrag { item, range, video, audio };
        let streams = |source: SourceDrag, mods| {
            let held = held_streams(&app, source, mods);
            (held.video, held.audio)
        };
        let alt = Mods { alt: true, ..Mods::NONE };
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        assert_eq!(streams(drag(true, true), Mods::NONE), (true, true), "no key: as started");
        assert_eq!(streams(drag(true, true), alt), (false, true), "Option: sound alone");
        assert_eq!(streams(drag(true, true), ctrl), (true, false), "Control: picture alone");
        assert_eq!(streams(drag(true, true), Mods { alt: true, ctrl: true, ..Mods::NONE }), (true, true), "both keys cancel");
        assert_eq!(streams(drag(false, true), ctrl), (true, false), "a drag started as sound alone turns to picture alone");
        assert_eq!(streams(drag(true, false), alt), (false, true), "and the other way round");
        assert_eq!(streams(drag(false, true), Mods::NONE), (false, true), "letting go brings back what the drag started as");
        assert_eq!(held_streams(&app, drag(true, true), alt).range, range, "the range is the drag's own");
    }
}
