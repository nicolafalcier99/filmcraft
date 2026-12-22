//! The live gesture preview the model reads.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use craft::behavior::EditEvent;
use craft::timeline::ui::{LineOwner, TimelineEdit, ValueLineEdit};
use craft::timeline::{ClipEdge, ClipEdit, ClipId as FwClip, TrimKind};
use filmcraft_project::mixer::{FADER_MIN_DB, LANE_VOLUME};
use filmcraft_project::{ClipId, ItemId, Sequence, TrackId, TrackItem, TrackKind, Transition, TransitionId};
use filmcraft_time::Tick;
use serde_json::Value;

use crate::FilmcraftApp;
use crate::panels::mixer::{FADER_RANGE, FADER_SCALE, FLOOR_LABEL};
use crate::panels::timeline_volume::VolumesDrag;
use crate::panels::{slip_monitor, timeline_automation};

/// The previewed clips, transitions and lines of the gesture that runs.
#[derive(Clone, Default)]
pub struct Preview {
    clip: ClipGesture,
    line: Option<LineGesture>,
    /// The sequence the gestures run on.
    sequence: Option<ItemId>,
}

/// What a running clip drag shows.
#[derive(Clone, Default)]
struct ClipGesture {
    running: bool,
    items: HashMap<ClipId, TrackItem>,
    spans: HashMap<ClipId, (Tick, Tick, Option<TrackId>)>,
    transitions: HashMap<TransitionId, (Tick, Tick, TrackId)>,
    /// The transitions the release drops, because the gesture moves their two clips apart.
    removed: HashSet<TransitionId>,
    /// The move copies: the carried transitions stay at home and their copies show as ghosts where they land.
    copy: bool,
    deltas: Vec<(ClipId, Tick)>,
    slip: Option<Arc<Value>>,
    tip: Option<String>,
    /// The clips of a move past the outer row, each as it would stand on the track it adds: kind, start, duration.
    new_tracks: Vec<(ClipId, TrackKind, Tick, Tick)>,
    /// A running Rate Stretch: its last update, the dragged clip, and whether it shows the selection as a block.
    stretch: Option<(ClipEdit, ClipId, bool)>,
}

/// Where the release of an edge drag leaves `trn`, a transition between two clips: on their cut and within the two
/// (`edit`'s `transitions_follow_cuts`). `shown` are the two clips as the drag shows them (start, end, changed),
/// `was` as they are. `None` where the drag changed neither, or opens a gap at the cut.
fn on_cut(
    trn: &Transition,
    (f, t): ((Tick, Tick, bool), (Tick, Tick, bool)),
    (was_from, was_to): (&TrackItem, &TrackItem),
    beside: Beside,
) -> Option<(Tick, Tick)> {
    // the room of the two clips and their cut, as the release leaves them
    let (lo, cut, hi) = match beside {
        _ if !f.2 && !t.2 => return None,
        _ if f.1 == t.0 => (f.0, t.0, t.1),
        Beside::Stays => return None,
        Beside::Ripples if f.1 != was_from.end() => (f.0, f.1, f.1 + was_to.duration),
        Beside::Slides if f.2 => (f.0, f.1, was_to.end()),
        Beside::Ripples | Beside::Slides => (was_from.start, t.0, t.1),
    };
    let mut start = trn.start + (cut - was_to.start);
    let mut duration = trn.duration;
    if start < lo || start + duration > hi {
        duration = duration.min(hi - lo);
        start = start.clamp(lo, hi - duration);
    }
    Some((start, start + duration))
}

/// What the release of an edge drag does with the clip on the other side of a cut the drag moves: the preview shows
/// only the dragged clips.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    /// It stays as it is: a plain trim, a rate stretch, a roll (which names both clips).
    Stays,
    /// It moves along whole: a ripple.
    Ripples,
    /// Its edge on the cut moves along: a slide.
    Slides,
}

/// What a running value-line drag shows: its tip. The drag runs its command live, so the line
/// itself needs no preview.
#[derive(Clone)]
struct LineGesture {
    tip: Option<String>,
}

/// The track `delta` rows from `tid` in `seq`, if there is one: the one copy read by the Move
/// preview and the Move commit. `delta` counts away from the video/audio divider, as the
/// track vectors are ordered.
pub(super) fn shift_track(seq: &Sequence, tid: TrackId, delta: i32) -> Option<TrackId> {
    if delta == 0 {
        return Some(tid);
    }
    for tracks in [&seq.video_tracks, &seq.audio_tracks] {
        if let Some(i) = tracks.iter().position(|t| t.id == tid) {
            let ni = (i as i32 + delta).clamp(0, tracks.len() as i32 - 1) as usize;
            return Some(tracks[ni].id);
        }
    }
    Some(tid)
}

/// What a move does, read by its preview, its permission check and its commit.
pub(super) struct CarriedMove {
    /// Every clip the move takes (captions too), with its destination track; `None` for a caption.
    pub clips: Vec<(ClipId, Option<TrackId>)>,
    /// The time offset of all of them.
    pub delta: Tick,
    /// Partners of the named clips go too, which the widget did not limit the move by.
    partners: bool,
}

impl CarriedMove {
    /// Whether two of the clips would land on top of each other: the drop would delete one. The clips the widget
    /// names keep clear of each other by its own limits, so only a move that takes partners is checked.
    pub(super) fn collides(&self, seq: &Sequence) -> bool {
        let span = |&(clip, to): &(ClipId, Option<TrackId>)| seq.find_item(clip).and_then(|(_, it)| Some((to?.0, it.start, it.end())));
        self.partners && overlap(self.clips.iter().filter_map(span).collect())
    }
}

/// Whether two of `spans` (track, start, end) overlap on one track. Where no span reaches past the start of the next
/// one on its track, none reaches a later one, so each is compared with its neighbour alone.
fn overlap(mut spans: Vec<(u64, Tick, Tick)>) -> bool {
    spans.sort_unstable();
    spans.array_windows().any(|[a, b]| a.0 == b.0 && b.1 < a.2)
}

/// The move of the clips a drag names, by `delta` and `track_delta` rows.
///
/// A drag selects the clip it starts on, so the widget names the whole selection; with Shift held it
/// selects nothing, and the clip it names still takes its group and linked partners, as selecting it
/// would have. A copy (Alt) takes only what is named. The widget limits the move by the clips it
/// names, so the partners' own limits are applied here: none goes before zero, which would shift it
/// against the others, and the clips of a kind go no further than the one nearest the outer track.
pub(super) fn carried_move(app: &FilmcraftApp, seq: &Sequence, named: &[ClipId], delta: Tick, track_delta: i32, copy: bool) -> CarriedMove {
    let land = |c: ClipId, rows: i32| seq.find_item(c).and_then(|(tid, _)| shift_track(seq, tid, rows));
    let partners: Vec<ClipId> = if copy || named.iter().any(|c| app.session.state.selection.contains(c)) {
        Vec::new()
    } else {
        filmcraft_engine::commands::with_groups_and_links(&app.session, named).into_iter().filter(|c| !named.contains(c)).collect()
    };
    if partners.is_empty() {
        let clips: Vec<(ClipId, Option<TrackId>)> = named.iter().map(|&c| (c, land(c, track_delta))).collect();
        let delta = on_frames(seq, &clips, delta);
        return CarriedMove { clips, delta, partners: false };
    }
    // (clip, whether it is on a video track, its row, the rows there are)
    let place = |c: ClipId| {
        let (tid, _) = seq.find_item(c)?;
        let video = seq.video_tracks.iter().position(|t| t.id == tid).map(|row| (true, row, seq.video_tracks.len()));
        video.or_else(|| seq.audio_tracks.iter().position(|t| t.id == tid).map(|row| (false, row, seq.audio_tracks.len())))
    };
    let places: Vec<(ClipId, Option<(bool, usize, usize)>)> = named.iter().chain(&partners).map(|&c| (c, place(c))).collect();
    // the clips of a kind go as many rows as all of them can, so they keep their rows to each other
    let rows = |video: bool| {
        places.iter().filter_map(|(_, at)| *at).filter(|at| at.0 == video).fold(track_delta, |delta, (_, row, rows)| {
            let last = rows.saturating_sub(1) as i32;
            delta.clamp(-(row as i32), last - row as i32)
        })
    };
    let (video_rows, audio_rows) = (rows(true), rows(false));
    let clips: Vec<(ClipId, Option<TrackId>)> =
        places.iter().map(|&(c, at)| (c, land(c, if at.is_some_and(|(video, ..)| video) { video_rows } else { audio_rows }))).collect();
    let first = clips.iter().filter(|(_, to)| to.is_some()).filter_map(|(c, _)| seq.find_item(*c)).map(|(_, it)| it.start).min().unwrap_or(Tick::ZERO);
    let delta = on_frames(seq, &clips, delta.max(-first));
    CarriedMove { clips, delta, partners: true }
}

/// `delta`, changed so the first picture clip of the move lands on the nearest frame, as
/// `timeline.move` puts it: the preview then shows where the drop lands. A move that only changes
/// track keeps every time.
fn on_frames(seq: &Sequence, clips: &[(ClipId, Option<TrackId>)], delta: Tick) -> Tick {
    if delta == Tick::ZERO {
        return delta;
    }
    let video = |to: &Option<TrackId>| to.is_some_and(|t| seq.video_tracks.iter().any(|v| v.id == t));
    let Some(start) = clips.iter().filter(|(_, to)| video(to)).filter_map(|(c, _)| seq.find_item(*c)).map(|(_, it)| it.start).min() else {
        return delta;
    };
    let rate = seq.settings.frame_rate;
    (rate.snap_nearest(start + delta) - start).max(-start)
}

/// The app's id of a framework clip id: both wrap the same number.
fn app_clip(c: FwClip) -> ClipId {
    ClipId(c.0)
}

fn engine_edge(edge: ClipEdge) -> filmcraft_edit::Edge {
    match edge {
        ClipEdge::In => filmcraft_edit::Edge::In,
        ClipEdge::Out => filmcraft_edit::Edge::Out,
    }
}

/// The delta the release of a trim of `clip`'s `edge` by `delta` applies, `mode` a regular trim or a ripple, and why the
/// release refuses it (a ripple that would break sync): a refused trim leaves the edge where it is. A caption is no
/// clip of the sequence and keeps the delta asked.
/// The selection a Rate Stretch drag of `clip` stretches as a block: with Shift held and `clip` among several selected
/// clips (more than it and its linked partners). `None` stretches the clip alone.
pub(crate) fn stretch_group(app: &FilmcraftApp, clip: ClipId) -> Option<Vec<ClipId>> {
    let selection = &app.session.state.selection;
    if !app.stretch_selection_held || !selection.contains(&clip) {
        return None;
    }
    let own = filmcraft_engine::commands::with_links(&app.session, &[clip]);
    selection.iter().any(|c| !own.contains(c)).then(|| selection.clone())
}

/// Points of extra pull before an edge goes over the clip it has reached.
const STICK: f64 = 20.0;

/// What a drag of one edge of `clip` trims, and by how much: the whole selection when `clip` is one of several selected
/// clips, else `clip`. With `linked` the partners go along; without (Option held) only the clips on the same kind of
/// track as `clip`. The edge sticks at each clip it reaches before going over it.
pub(crate) fn edge_drag(app: &FilmcraftApp, clip: ClipId, edge: ClipEdge, delta: Tick, linked: bool) -> (Vec<ClipId>, Tick) {
    let selection = &app.session.state.selection;
    let mut clips = if selection.contains(&clip) { selection.clone() } else { vec![clip] };
    let Some(seq) = app.session.active_sequence() else { return (clips, delta) };
    if linked {
        clips = filmcraft_engine::commands::with_links(&app.session, &clips);
    } else {
        let kind = |c: ClipId| seq.find_item(c).and_then(|(t, _)| seq.track(t)).map(|t| t.kind);
        let own = kind(clip);
        clips.retain(|c| kind(*c) == own);
    }
    let stick = Tick::from_seconds_f64(STICK / app.ui.timeline.time.points_per_second);
    let grow = if edge == ClipEdge::Out { delta } else { -delta };
    // the distance to every clip outside the set that the edge would reach, on any of the set's tracks
    let reached = clips.iter().filter_map(|c| seq.find_item(*c).and_then(|(t, it)| Some((seq.track(t)?, it)))).flat_map(|(track, it)| {
        track.items.iter().filter(|o| !clips.contains(&o.id)).filter_map(move |o| match edge {
            ClipEdge::Out => (o.start >= it.end()).then(|| o.start - it.end()),
            ClipEdge::In => (o.end() <= it.start).then(|| it.start - o.end()),
        })
    });
    let held = reached.filter(|room| grow > *room && grow - *room < stick).max();
    let grow = held.unwrap_or(grow);
    (clips, if edge == ClipEdge::Out { grow } else { -grow })
}

fn released_trim(app: &FilmcraftApp, clip: ClipId, edge: ClipEdge, mode: filmcraft_edit::TrimMode, delta: Tick, linked: bool) -> (Tick, Option<String>) {
    match filmcraft_engine::commands::trim_delta_linked(&app.session, clip, engine_edge(edge), mode, delta, linked) {
        Ok(applied) => (applied, None),
        Err(e) if app.session.active_sequence().is_some_and(|seq| seq.find_item(clip).is_some()) => (Tick::ZERO, Some(e.to_string())),
        Err(_) => (delta, None),
    }
}

impl Preview {
    /// Keeps the preview only while `sequence` (the active one) is the sequence it was made on: a switch to
    /// another sequence ends what the gesture showed, the Slip Monitor's frames and the tip included.
    pub(crate) fn keep_for(&mut self, sequence: Option<ItemId>) {
        if self.sequence != sequence {
            *self = Preview { sequence, ..Preview::default() };
        }
    }

    /// Whether the preview was made on `sequence`.
    pub(crate) fn is_of(&self, sequence: Option<ItemId>) -> bool {
        self.sequence == sequence
    }

    /// The preview after folding this frame's `edits` into it: an `Update` sets the preview of its
    /// gesture, a `Commit`, `Cancel` or one-step `Set` ends it. A pass without gesture edits
    /// leaves it as it was, except that a running Rate Stretch follows Shift. The caller assigns `app.tl.preview = app.tl.preview.next(app, &edits)`.
    pub(crate) fn next(&self, app: &FilmcraftApp, edits: &[TimelineEdit]) -> Preview {
        let mut next = self.clone();
        for edit in edits {
            match edit {
                TimelineEdit::Clip(event) => match event {
                    EditEvent::Update { value, .. } => next.clip = ClipGesture::of(app, value),
                    EditEvent::Commit { .. } | EditEvent::Cancel { .. } | EditEvent::Set { .. } => next.clip = ClipGesture::default(),
                    _ => {}
                },
                TimelineEdit::Line { owner, edit, .. } => match edit {
                    EditEvent::Update { value, .. } => next.line = Some(LineGesture::of(app, *owner, value, edit.id())),
                    EditEvent::Commit { .. } | EditEvent::Cancel { .. } | EditEvent::Set { .. } => next.line = None,
                    _ => {}
                },
                // Transition drags are drawn by the framework's span part from its own proposal.
                _ => {}
            }
        }
        // Shift pressed or let go with the pointer still brings no `Update`: the Rate Stretch shows the block, or the
        // clip alone, as the release will stretch it
        let updated = edits.iter().any(|edit| matches!(edit, TimelineEdit::Clip(EditEvent::Update { .. })));
        if !updated
            && let Some((edit, clip, block)) = next.clip.stretch.clone()
            && stretch_group(app, clip).is_some() != block
        {
            next.clip = ClipGesture::of(app, &edit);
        }
        next
    }

    /// Whether a running Rate Stretch shows the selection as a block: `None` when none runs.
    pub(crate) fn stretch_block(&self) -> Option<bool> {
        self.clip.stretch.as_ref().map(|(_, _, block)| *block)
    }

    /// The clips of a running move past the outer row: each with the kind of track it adds, its start and duration.
    pub(crate) fn new_tracks(&self) -> &[(ClipId, TrackKind, Tick, Tick)] {
        &self.clip.new_tracks
    }

    /// The text `next` stored as the tip of the running gesture.
    pub(crate) fn tip(&self) -> Option<String> {
        self.clip.tip.clone().or_else(|| self.line.as_ref().and_then(|l| l.tip.clone()))
    }

    /// Lines affected by a gesture belong to that pass alone. The same id
    /// can have both a replacement item and a new span.
    pub(super) fn changed_clips(&self) -> impl Iterator<Item = ClipId> + '_ {
        self.clip.items.keys().chain(self.clip.spans.keys()).copied()
    }

    /// The previewed clip `clip`.
    pub(crate) fn item(&self, clip: ClipId) -> Option<&TrackItem> {
        self.clip.items.get(&clip)
    }

    /// The previewed start, duration and track of `clip`.
    pub(crate) fn span(&self, clip: ClipId) -> Option<(Tick, Tick, Option<TrackId>)> {
        self.clip.spans.get(&clip).copied()
    }

    /// Where the running move carries a transition: start, end and track.
    pub(crate) fn transition(&self, id: TransitionId) -> Option<(Tick, Tick, TrackId)> {
        self.clip.transitions.get(&id).copied()
    }

    /// Whether the running gesture's release drops transition `id`, so it is not drawn.
    pub(crate) fn removes(&self, id: TransitionId) -> bool {
        self.clip.removed.contains(&id)
    }

    /// Whether the running move copies, so a carried transition stays at home and its copy lands where
    /// [`transition`](Self::transition) says.
    pub(crate) fn copying(&self) -> bool {
        self.clip.copy
    }

    /// The engine slip preview of the running Slip gesture, `None` when none runs.
    pub fn slip(&self) -> Option<&Arc<Value>> {
        self.clip.slip.as_ref()
    }

    /// The running Trim, Stretch, Roll, Remix, Slip or Slide delta of `clip`.
    pub fn delta(&self, clip: ClipId) -> Option<Tick> {
        self.clip.deltas.iter().find(|(c, _)| *c == clip).map(|(_, d)| *d)
    }

    /// Whether a gesture runs.
    pub fn is_running(&self) -> bool {
        self.clip.running || self.line.is_some()
    }
}

impl LineGesture {
    /// `gesture` is the id of the drag `edit` is of.
    fn of(app: &FilmcraftApp, owner: LineOwner, edit: &ValueLineEdit, gesture: Option<craft::behavior::GestureId>) -> Self {
        let position = match edit {
            ValueLineEdit::Level { position, .. } | ValueLineEdit::MoveKey { position, .. } | ValueLineEdit::AddKey { position, .. } => Some(*position),
            _ => None,
        };
        // several clips moved together each keep a level of their own: the tip reads what they all change by
        let change = |drag: &VolumesDrag, p: f32| {
            let db = drag.change(FADER_SCALE.value_at(&FADER_RANGE, f64::from(p)));
            tlf!("{db} dB", db = format!("{db:+.2}"))
        };
        LineGesture {
            // only the drag that moves several clips reads so: one left from a drag that never ended (its lane went
            // away under the pointer) says nothing about this one
            tip: position.and_then(|p| match app.volumes_drag.as_ref().filter(|drag| gesture == Some(drag.id) && drag.together) {
                Some(drag) => Some(change(drag, p)),
                None => line_tip(app, owner, p),
            }),
        }
    }
}

/// The tip of a drag on `owner`'s line at `position`: the value there, in the line's own mapping. A clip's volume line
/// and a track's level lanes (volume, sends) read in dB with two decimals and the fader's floor label; a track's other
/// lanes read the lane's value with two decimals, as production's lane tip did.
fn line_tip(app: &FilmcraftApp, owner: LineOwner, position: f32) -> Option<String> {
    let level = |db: f64| {
        let db = if db <= FADER_MIN_DB { FLOOR_LABEL.to_owned() } else { format!("{db:+.2}") };
        tlf!("{db} dB", db)
    };
    match owner {
        LineOwner::Clip(_) => Some(level(FADER_SCALE.value_at(&FADER_RANGE, f64::from(position)))),
        LineOwner::Track(track) => {
            let tr = app.session.active_sequence()?.track(TrackId(track.0))?;
            let lane = app.ui.timeline.track_lanes.get(&track.0).cloned().unwrap_or_else(|| LANE_VOLUME.to_owned());
            let value = timeline_automation::denorm(tr, &lane, position);
            Some(if timeline_automation::on_fader(&lane) { level(value) } else { format!("{value:.2}") })
        }
        _ => None,
    }
}

impl ClipGesture {
    /// The preview of one `Update` of a clip drag.
    fn of(app: &FilmcraftApp, edit: &ClipEdit) -> Self {
        let edit = &super::audio_units::held(app, edit);
        let mut g = ClipGesture { running: true, ..ClipGesture::default() };
        let Some(seq) = app.session.active_sequence() else { return g };
        match edit {
            // a drop past the last track shows the track it adds, in the panel's gesture bands
            ClipEdit::Move { clips, delta, new_track: true, copy, .. } => {
                let named: Vec<ClipId> = clips.iter().map(|c| app_clip(*c)).collect();
                let CarriedMove { clips, delta, .. } = carried_move(app, seq, &named, *delta, 0, *copy);
                for (c, _) in clips {
                    if let Some((tid, it)) = seq.find_item(c)
                        && let Some(track) = seq.track(tid)
                    {
                        g.new_tracks.push((c, track.kind, (it.start + delta).max(Tick::ZERO), it.duration));
                    }
                }
            }
            ClipEdit::Move { clips, delta, track_delta, copy, .. } => {
                g.copy = *copy;
                let named: Vec<ClipId> = clips.iter().map(|c| app_clip(*c)).collect();
                let CarriedMove { clips, delta, .. } = carried_move(app, seq, &named, *delta, *track_delta, *copy);
                for &(c, dest) in &clips {
                    if let Some((_, it)) = seq.find_item(c) {
                        g.spans.insert(c, ((it.start + delta).max(Tick::ZERO), it.duration, dest));
                    }
                }
                g.carry_transitions(seq, &clips, delta);
            }
            ClipEdit::Trim { clip, edge, kind: TrimKind::Remix, delta, .. } => {
                let _ = edge;
                let clip = &app_clip(*clip);
                if let Some((_, it)) = seq.find_item(*clip) {
                    // the commit keeps start and source_in and only changes duration, so the
                    // edited item carries the same: the waveform stays anchored (#1424)
                    let mut e = it.clone();
                    e.duration = (e.duration + *delta).max(Tick(1));
                    g.spans.insert(*clip, (e.start, e.duration, None));
                    g.items.insert(*clip, e);
                }
                // the remix's commit changes only the clip's length and leaves its fades where they are
                g.deltas.push((*clip, *delta));
            }
            ClipEdit::Trim { clip, edge, kind: TrimKind::Stretch, delta, linked } if stretch_group(app, app_clip(*clip)).is_some() => {
                let clip = app_clip(*clip);
                // Shift: the selection stretches as a block, every clip where the release puts it
                let group = stretch_group(app, clip).unwrap_or_default();
                let stretched = filmcraft_engine::commands::rate_stretch_group_preview(&app.session, &group, clip, engine_edge(*edge), *delta, *linked);
                if let Ok(after) = stretched {
                    let moved = if *linked { filmcraft_engine::commands::with_links(&app.session, &group) } else { group };
                    for c in moved {
                        if let Some((_, it)) = after.find_item(c) {
                            g.spans.insert(c, (it.start, it.duration, None));
                        }
                    }
                    g.transitions_as_released(seq, &after);
                }
                g.deltas.push((clip, *delta));
                g.stretch = Some((edit.clone(), clip, true));
            }
            ClipEdit::Trim { clip, edge, kind: TrimKind::Stretch, delta, linked } => {
                let clip = &app_clip(*clip);
                g.stretch = Some((edit.clone(), *clip, false));
                // a rate stretch keeps the same media in a new length: that one squeezes
                for c in Self::partners(app, *clip, *linked) {
                    if let Some((_, it)) = seq.find_item(c) {
                        let v = match edge {
                            ClipEdge::In => (it.start + *delta, it.duration - *delta, None),
                            ClipEdge::Out => (it.start, it.duration + *delta, None),
                        };
                        g.spans.insert(c, v);
                    }
                }
                g.deltas.push((*clip, *delta));
                g.follow_edges(seq, Beside::Stays);
            }
            // an edge drag: the selection with it, and over the clips it reaches, which the drag shows giving way
            ClipEdit::Trim { clip, edge, kind: TrimKind::Trim, delta, linked } if seq.find_item(app_clip(*clip)).is_some() => {
                g.edge_dragged(app, seq, app_clip(*clip), *edge, *delta, *linked);
            }
            ClipEdit::Trim { clip, edge, kind: TrimKind::InPlace, delta, linked } if seq.find_item(app_clip(*clip)).is_some() => {
                let clip = app_clip(*clip);
                let (clips, _) = edge_drag(app, clip, *edge, Tick::ZERO, *linked);
                let shown = filmcraft_engine::commands::in_place_trim_preview(&app.session, &clips, clip, engine_edge(*edge), *delta);
                g.trimmed(seq, clip, &clips, shown);
            }
            ClipEdit::Trim { clip, edge, kind, delta, linked } => {
                let clip = &app_clip(*clip);
                // a trim stops where the engine's trim does, as the commit: at a neighbour, at the media's end, and on a
                // whole frame for a picture
                let mode = match kind {
                    TrimKind::Trim => Some(filmcraft_edit::TrimMode::Regular),
                    TrimKind::Ripple => Some(filmcraft_edit::TrimMode::Ripple),
                    _ => None,
                };
                let (applied, refused) = match mode {
                    Some(mode) => released_trim(app, *clip, *edge, mode, *delta, *linked),
                    None => (*delta, None),
                };
                let delta = &applied;
                g.tip = refused;
                for c in Self::partners(app, *clip, *linked) {
                    if let Some((_, it)) = seq.find_item(c) {
                        g.edge_moved(it, engine_edge(*edge), *delta);
                    }
                }
                g.deltas.push((*clip, *delta));
                g.follow_edges(seq, if *kind == TrimKind::Ripple { Beside::Ripples } else { Beside::Stays });
            }
            ClipEdit::Roll { left, right, delta } => {
                let (left, right) = (&app_clip(*left), &app_clip(*right));
                // a roll stops where the engine's roll does, as the commit
                let delta = &filmcraft_engine::commands::roll_delta(&app.session, *left, *right, *delta).unwrap_or(*delta);
                let pairs = filmcraft_engine::commands::linked_roll_pairs(seq, *left, *right, app.session.state.linked_selection);
                for (pl, pr) in pairs {
                    if let Some((_, l)) = seq.find_item(pl) {
                        g.edge_moved(l, filmcraft_edit::Edge::Out, *delta);
                    }
                    if let Some((_, r)) = seq.find_item(pr) {
                        g.edge_moved(r, filmcraft_edit::Edge::In, *delta);
                    }
                }
                g.deltas.push((*left, *delta));
                g.deltas.push((*right, *delta));
                g.follow_edges(seq, Beside::Stays);
            }
            ClipEdit::Slide { clip, delta } => {
                let clip = &app_clip(*clip);
                // a slide stops where the engine's slide does, as the commit, and shows what it leaves: the clip and
                // its linked clips moved, the neighbours' edges on their cuts following them
                let Ok((delta, slid)) = filmcraft_engine::commands::slide_preview(&app.session, *clip, *delta) else { return g };
                for it in slid.all_tracks().flat_map(|t| &t.items) {
                    if let Some((_, was)) = seq.find_item(it.id)
                        && (was.start, was.duration, was.source_in) != (it.start, it.duration, it.source_in)
                    {
                        g.spans.insert(it.id, (it.start, it.duration, None));
                        g.items.insert(it.id, it.clone());
                    }
                }
                g.deltas.push((*clip, delta));
                g.follow_edges(seq, Beside::Slides);
            }
            // a slip keeps every clip where it is and shows other media in it: its sound is drawn
            // from the source In the Slip Monitor shows, so the waveform slides under the pointer;
            // the picture's thumbnails would be a decode per position, so they wait for the release
            ClipEdit::Slip { clip, delta } => {
                let clip = &app_clip(*clip);
                g.deltas.push((*clip, *delta));
                g.slip = slip_monitor::preview(app, *clip, *delta);
                if let Some(info) = &g.slip {
                    g.tip = Some(slip_monitor::offset_timecode(app, info));
                    for c in info["clips"].as_array().into_iter().flatten() {
                        let (Some(id), Some(source_in)) = (c["clip"].as_u64(), c["sourceIn"].as_i64()) else { continue };
                        if let Some((tid, it)) = seq.find_item(ClipId(id))
                            && seq.track(tid).is_some_and(|t| t.kind == TrackKind::Audio)
                        {
                            let mut e = it.clone();
                            e.source_in = Tick(source_in);
                            g.items.insert(e.id, e);
                        }
                    }
                }
            }
            _ => {}
        }
        g
    }

    /// What an edge drag of `clip` shows: every clip of the drag as the release trims it, and those it goes over.
    fn edge_dragged(&mut self, app: &FilmcraftApp, seq: &Sequence, clip: ClipId, edge: ClipEdge, delta: Tick, linked: bool) {
        let (clips, asked) = edge_drag(app, clip, edge, delta, linked);
        let shown = filmcraft_engine::commands::overwrite_trim_preview(&app.session, &clips, clip, engine_edge(edge), asked);
        self.trimmed(seq, clip, &clips, shown);
    }

    /// The sequence a trim of `clips` leaves, drawn over `seq`, and the delta of `clip`; a refused trim shows why.
    fn trimmed(&mut self, seq: &Sequence, clip: ClipId, clips: &[ClipId], shown: filmcraft_engine::Result<(Tick, Sequence)>) {
        let (delta, over) = match shown {
            Ok(shown) => shown,
            Err(e) => {
                self.tip = Some(e.to_string());
                return;
            }
        };
        for was in seq.all_tracks().flat_map(|t| &t.items) {
            match over.find_item(was.id) {
                // a clip of the drag is drawn from its edited item even where it cannot move
                Some((_, it)) if clips.contains(&was.id) || (was.start, was.duration, was.source_in) != (it.start, it.duration, it.source_in) => {
                    self.spans.insert(it.id, (it.start, it.duration, None));
                    self.items.insert(it.id, it.clone());
                }
                Some(_) => {}
                // covered whole: it takes no room while the drag holds
                None => {
                    self.spans.insert(was.id, (was.start, Tick::ZERO, None));
                }
            }
        }
        self.deltas.push((clip, delta));
        self.follow_edges(seq, Beside::Stays);
    }

    fn partners(app: &FilmcraftApp, clip: ClipId, linked: bool) -> Vec<ClipId> {
        if linked { filmcraft_engine::commands::with_links(&app.session, &[clip]) } else { vec![clip] }
    }

    /// The item as the edge move leaves it, and its place in the preview.
    fn edge_moved(&mut self, it: &TrackItem, edge: filmcraft_edit::Edge, delta: Tick) {
        let mut e = it.clone();
        filmcraft_edit::move_edge(&mut e, edge, delta, true);
        self.spans.insert(e.id, (e.start, e.duration, None));
        self.items.insert(e.id, e);
    }

    /// The transitions as the release leaves `seq` when it gives `after`: those on the moved cuts go with them, and one
    /// whose two clips the edit pulls apart is dropped by the release, so it is not drawn.
    fn transitions_as_released(&mut self, seq: &Sequence, after: &Sequence) {
        let mut kept = HashSet::new();
        for tr in after.all_tracks() {
            for trn in &tr.transitions {
                kept.insert(trn.id);
                let was = seq.track(tr.id).and_then(|old| old.transitions.iter().find(|x| x.id == trn.id));
                if was.is_none_or(|was| was.range() != trn.range()) {
                    self.transitions.insert(trn.id, (trn.start, trn.end(), tr.id));
                }
            }
        }
        for trn in seq.all_tracks().flat_map(|t| &t.transitions) {
            if !kept.contains(&trn.id) {
                self.removed.insert(trn.id);
            }
        }
    }

    /// The transitions on the edges this drag moves, drawn where the release leaves them (Nick: a transition follows
    /// the change of its clip's length at once). A fade from or to nothing stays on its clip's edge, no longer than
    /// the clip (`edit`'s `fades_follow_edges`). A transition between two clips goes with their cut and stays within
    /// the two (`transitions_follow_cuts`); `beside` says what the release does with the clip on the cut's other
    /// side, which the preview leaves where it is. Where a plain trim opens a gap at the cut, the transition stays.
    fn follow_edges(&mut self, seq: &Sequence, beside: Beside) {
        for track in seq.all_tracks() {
            for trn in &track.transitions {
                // a clip as the drag shows it: start, end, and whether the drag changed it
                let shown = |c: ClipId| {
                    let it = track.item(c)?;
                    Some(match self.spans.get(&c) {
                        Some(&(start, duration, _)) => (start, start + duration, (start, duration) != (it.start, it.duration)),
                        None => (it.start, it.end(), false),
                    })
                };
                let span = match (trn.from, trn.to) {
                    (None, Some(to)) => shown(to).filter(|s| s.2).map(|(start, end, _)| (start, start + trn.duration.min(end - start))),
                    (Some(from), None) => shown(from).filter(|s| s.2).map(|(start, end, _)| (end - trn.duration.min(end - start), end)),
                    (Some(from), Some(to)) => match (shown(from), shown(to), track.item(from), track.item(to)) {
                        (Some(f), Some(t), Some(was_from), Some(was_to)) => on_cut(trn, (f, t), (was_from, was_to), beside),
                        _ => None,
                    },
                    (None, None) => None,
                };
                if let Some((start, end)) = span.filter(|span| *span != (trn.start, trn.end())) {
                    self.transitions.insert(trn.id, (start, end, track.id));
                }
            }
        }
    }

    /// The transitions a clip move carries, by the rule `edit::move_items` applies: a transition
    /// travels when every clip it sits on moves, to one track by one (zero-clamped) offset; with
    /// only some of its clips moving it stays where it is.
    fn carry_transitions(&mut self, seq: &Sequence, clips: &[(ClipId, Option<TrackId>)], offset: Tick) {
        for trn in seq.all_tracks().flat_map(|t| &t.transitions) {
            let endpoints: Vec<ClipId> = [trn.from, trn.to].into_iter().flatten().collect();
            let lands: Vec<(TrackId, Tick)> = endpoints
                .iter()
                .filter_map(|c| {
                    let dest = clips.iter().find(|(moved, _)| moved == c)?.1?;
                    let (_, it) = seq.find_item(*c)?;
                    Some((dest, (it.start + offset).max(Tick::ZERO) - it.start))
                })
                .collect();
            if lands.is_empty() || lands.len() != endpoints.len() {
                continue;
            }
            let (dest, delta) = lands[0];
            if lands.iter().all(|l| *l == (dest, delta)) {
                self.transitions.insert(trn.id, (trn.start + delta, trn.end() + delta, dest));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use craft::behavior::{GestureId, Mixed};
    use filmcraft_time::TICKS_PER_SECOND;

    use super::*;

    /// The framework's id of an app clip id.
    fn fw_clip(c: ClipId) -> FwClip {
        FwClip(c.0)
    }

    fn demo() -> (FilmcraftApp, Sequence) {
        let mut s = filmcraft_engine::Session::default();
        s.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let seq = s.active_sequence().unwrap().clone();
        (FilmcraftApp::new(s, &egui::Context::default()), seq)
    }

    fn music(seq: &Sequence) -> TrackItem {
        seq.audio_tracks.iter().flat_map(|t| &t.items).find(|i| i.name.contains("Ambient")).unwrap().clone()
    }

    fn update(app: &FilmcraftApp, edit: ClipEdit) -> Preview {
        Preview::default().next(app, &[TimelineEdit::Clip(EditEvent::update(GestureId::new(1), edit))])
    }

    /// A group of two thousand clips, end to end on two tracks and in no order, lands clear of itself. One more clip is
    /// found wherever it overlaps one of them, and not on another track or right after the last.
    #[test]
    fn a_large_group_lands_on_itself_only_where_two_clips_of_a_track_overlap() {
        const CLIPS: i64 = 1000;
        const LONG: i64 = 10;
        let clip = |track: u64, at: i64, long: i64| (track, Tick(at), Tick(at + long));
        // 7 and CLIPS share no factor, so each place comes once, out of order
        let group: Vec<_> = (0..CLIPS).map(|i| i * 7 % CLIPS * LONG).flat_map(|at| [clip(1, at, LONG), clip(2, at, LONG)]).collect();
        let overlaps_with = |one| overlap(group.iter().copied().chain([one]).collect());
        assert!(!overlap(group.clone()), "clips that touch, and the same times on two tracks");
        let middle = CLIPS / 2 * LONG;
        for (at, long) in [(middle, LONG), (middle + 1, 1), (middle - 1, 2), (middle, 3 * LONG)] {
            assert!(overlaps_with(clip(1, at, long)), "{long} ticks from {at}");
            assert!(!overlaps_with(clip(3, at, long)), "{long} ticks from {at} on a track of its own");
        }
        assert!(!overlaps_with(clip(2, CLIPS * LONG, LONG)), "right after the last clip");
    }

    #[test]
    fn the_preview_of_an_unselected_move_shows_the_linked_audio_going_too() {
        let (mut app, seq) = demo();
        app.session.state.selection.clear();
        let video = seq.video_tracks[0].items.iter().find(|i| i.link.is_some()).unwrap();
        let audio = seq.audio_tracks[0].items.iter().find(|i| i.link == video.link).unwrap();
        let edit = ClipEdit::Move {
            clips: vec![fw_clip(video.id)],
            delta: Tick::ZERO,
            origin_track: None,
            track_delta: 1,
            new_track: false,
            copy: false,
            insert: false,
        };
        let preview = update(&app, edit);
        assert_eq!(preview.span(audio.id), Some((audio.start, audio.duration, Some(seq.audio_tracks[1].id))));
    }

    fn assert_same_media(before: &TrackItem, after: &TrackItem) {
        let mut t = after.start.max(before.start);
        while t < after.end().min(before.end()) {
            assert!((before.source_time_at(t) - after.source_time_at(t)).0.abs() <= 1, "{}: media moved at {t:?}", before.name);
            t += Tick(TICKS_PER_SECOND / 10);
        }
    }

    #[test]
    fn trimming_the_music_keeps_its_waveform_in_place() {
        let (app, seq) = demo();
        let music = music(&seq);
        for (edge, delta) in [(ClipEdge::In, 5), (ClipEdge::Out, -5), (ClipEdge::In, -1)] {
            let asked = Tick(delta * TICKS_PER_SECOND);
            let p = update(&app, ClipEdit::Trim { clip: fw_clip(music.id), edge, kind: TrimKind::Trim, delta: asked, linked: true });
            let shown = p.item(music.id).expect("the trimmed clip is drawn from its edited item");
            // The preview shows the trim the release makes: the music starts the sequence, so its In edge stops at 0.
            let delta =
                filmcraft_engine::commands::trim_delta_linked(&app.session, music.id, engine_edge(edge), filmcraft_edit::TrimMode::Regular, asked, true)
                    .unwrap();
            assert!(edge == ClipEdge::Out || music.start + delta >= Tick::ZERO, "the release keeps the clip inside the sequence");
            let want = match edge {
                ClipEdge::In => (music.start + delta, music.duration - delta, None),
                ClipEdge::Out => (music.start, music.duration + delta, None),
            };
            assert_eq!(p.span(music.id), Some(want));
            assert_eq!((shown.start, shown.duration), (want.0, want.1));
            assert_same_media(&music, shown);
            if edge == ClipEdge::In {
                assert_eq!(shown.source_in, music.source_in + delta, "5 s into the music, not the music squeezed");
            }
            assert_eq!(p.delta(music.id), Some(delta));
        }
    }

    /// b13-clip-drags#3: a ripple the release refuses (the demo's sync-locked music bed is in the way of a shorter first
    /// clip) is drawn as the release leaves it, the clip and its linked sound unchanged, and its tip gives the reason the
    /// release gives.
    #[test]
    fn a_ripple_the_release_refuses_is_drawn_unchanged_with_its_reason() {
        let (mut app, seq) = demo();
        let first = seq.video_tracks[0].items[0].clone();
        let delta = Tick(-12 * seq.settings.frame_rate.frame_duration().0);
        let p = update(&app, ClipEdit::Trim { clip: fw_clip(first.id), edge: ClipEdge::Out, kind: TrimKind::Ripple, delta, linked: true });
        let params = serde_json::json!({"clip": first.id.0, "edge": "out", "mode": "ripple", "delta": delta.0, "linked": true});
        let refused = app.session.execute("timeline.trim", params).expect_err("premise: the release refuses the ripple");
        let partners = filmcraft_engine::commands::with_links(&app.session, &[first.id]);
        assert!(partners.len() > 1, "premise: the clip has linked sound");
        for c in partners {
            let was = seq.find_item(c).unwrap().1;
            let shown = p.span(c).map(|(start, duration, _)| (start, duration));
            assert!(shown.is_none_or(|shown| shown == (was.start, was.duration)), "{} is drawn where the release leaves it", was.name);
        }
        assert_eq!(p.tip(), Some(refused.to_string()), "the tip says why the release refuses it");
        assert_eq!(p.delta(first.id), Some(Tick::ZERO), "the running delta is the one the release applies");
    }

    /// The transitions of the active sequence: their clips and their span.
    fn transition_spans(app: &FilmcraftApp) -> HashMap<TransitionId, ([Option<ClipId>; 2], (Tick, Tick))> {
        let seq = app.session.active_sequence().unwrap();
        seq.all_tracks().flat_map(|t| &t.transitions).map(|t| (t.id, ([t.from, t.to], (t.start, t.end())))).collect()
    }

    /// Checks that the preview of `edit` draws every transition the release moves where `command` leaves it, and
    /// carries no other: all of them, or with `of` those on that clip (a ripple also shifts what comes later, which
    /// its preview does not show).
    fn assert_transitions_follow(app: &mut FilmcraftApp, edit: ClipEdit, command: &str, params: serde_json::Value, of: Option<ClipId>, what: &str) {
        let before = transition_spans(app);
        let p = update(app, edit);
        app.session.execute(command, params).unwrap_or_else(|e| panic!("premise, {what}: the edit works: {e}"));
        let after = transition_spans(app);
        let mut moved = 0;
        for (id, (clips, span)) in &after {
            if of.is_some_and(|c| !clips.contains(&Some(c))) {
                continue;
            }
            let shown = p.transition(*id).map(|(start, end, _)| (start, end));
            if before.get(id).map(|b| b.1) == Some(*span) {
                assert!(shown.is_none_or(|shown| shown == *span), "{what}: a transition the release leaves in place stays there");
            } else {
                moved += 1;
                assert_eq!(shown, Some(*span), "{what}: the transition is drawn where the release leaves it");
            }
        }
        assert!(moved > 0, "premise, {what}: the edit moves a transition");
    }

    /// Nick: the transition of a clip follows the change of its length at once, not at the release.
    #[test]
    fn a_fade_follows_the_edge_of_its_clip_while_the_edge_is_trimmed() {
        let half = Tick(TICKS_PER_SECOND / 2);
        for (edge, name, delta) in [(ClipEdge::In, "in", half), (ClipEdge::Out, "out", -half)] {
            let (mut app, seq) = demo();
            let music = music(&seq);
            for end in ["in", "out"] {
                app.session.execute("sequence.applyAudioTransition", serde_json::json!({"clip": music.id.0, "edge": end, "frames": 12})).unwrap();
            }
            let edit = ClipEdit::Trim { clip: fw_clip(music.id), edge, kind: TrimKind::Trim, delta, linked: false };
            let params = serde_json::json!({"clip": music.id.0, "edge": name, "mode": "regular", "delta": delta.0, "linked": false});
            assert_transitions_follow(&mut app, edit, "timeline.trim", params, None, &format!("a trim of the {name} edge"));
        }
    }

    /// Three clips in a row on the first video track, with a transition on both cuts of the middle one.
    fn three_in_a_row() -> (FilmcraftApp, [TrackItem; 3]) {
        let (mut app, seq) = demo();
        let row = seq.video_tracks[0].items.array_windows().find(|[a, b, c]| a.end() == b.start && b.end() == c.start).expect("three clips in a row").clone();
        for end in ["in", "out"] {
            app.session.execute("sequence.applyVideoTransition", serde_json::json!({"clip": row[1].id.0, "edge": end, "frames": 6})).unwrap();
        }
        (app, row)
    }

    #[test]
    fn a_transition_follows_the_cut_while_a_roll_a_ripple_or_a_slide_moves_it() {
        let step = Tick(TICKS_PER_SECOND / 4);
        let (mut app, [_, b, c]) = three_in_a_row();
        let edit = ClipEdit::Roll { left: fw_clip(b.id), right: fw_clip(c.id), delta: -step };
        assert_transitions_follow(&mut app, edit, "timeline.roll", serde_json::json!({"left": b.id.0, "right": c.id.0, "delta": -step.0}), None, "a roll");

        let (mut app, [_, b, _]) = three_in_a_row();
        // the demo's other tracks have clips over this cut: with sync lock they would refuse the ripple
        let active = app.session.state.active_sequence.unwrap();
        for track in Arc::make_mut(&mut app.session.project).sequence_mut(active).unwrap().all_tracks_mut() {
            track.sync_lock = false;
        }
        let edit = ClipEdit::Trim { clip: fw_clip(b.id), edge: ClipEdge::Out, kind: TrimKind::Ripple, delta: -step, linked: true };
        let params = serde_json::json!({"clip": b.id.0, "edge": "out", "mode": "ripple", "delta": -step.0, "linked": true});
        assert_transitions_follow(&mut app, edit, "timeline.trim", params, Some(b.id), "a ripple of the out edge");

        let (mut app, [_, b, _]) = three_in_a_row();
        let edit = ClipEdit::Slide { clip: fw_clip(b.id), delta: -step };
        assert_transitions_follow(&mut app, edit, "timeline.slide", serde_json::json!({"clip": b.id.0, "delta": -step.0}), Some(b.id), "a slide");
    }

    /// A slide pulled far past what its neighbours allow is drawn where the release leaves it: the clip stops, the
    /// neighbours' edges on its cuts follow it and its linked sound goes along.
    #[test]
    fn a_slide_past_its_neighbours_is_drawn_where_the_release_leaves_it() {
        for far in [-1000, 1000] {
            let (mut app, seq) = demo();
            let [_, b, _] = seq.video_tracks[0]
                .items
                .array_windows()
                .find(|[a, b, c]| a.end() == b.start && b.end() == c.start && b.link.is_some())
                .expect("three clips in a row, the middle one linked")
                .clone();
            let delta = Tick(far * TICKS_PER_SECOND);
            let p = update(&app, ClipEdit::Slide { clip: fw_clip(b.id), delta });
            app.session.execute("timeline.slide", serde_json::json!({"clip": b.id.0, "delta": delta.0})).unwrap();
            let after = app.session.active_sequence().unwrap().clone();
            let mut changed = Vec::new();
            for it in after.all_tracks().flat_map(|t| &t.items) {
                let was = seq.find_item(it.id).unwrap().1;
                let shown = p.span(it.id).map(|(start, duration, _)| (start, duration));
                if (was.start, was.duration) == (it.start, it.duration) {
                    assert!(shown.is_none_or(|shown| shown == (was.start, was.duration)), "{far} s: {} is drawn where it stays", it.name);
                } else {
                    assert_eq!(shown, Some((it.start, it.duration)), "{far} s: {} is drawn where the release leaves it", it.name);
                    changed.push(it.id);
                }
            }
            let moved = after.find_item(b.id).unwrap().1.start - b.start;
            assert!(moved != Tick::ZERO && moved.abs() < delta.abs(), "premise, {far} s: the slide stops short of the pointer");
            assert_eq!(p.delta(b.id), Some(moved), "{far} s: the running delta is the one the release applies");
            let partners = filmcraft_engine::commands::with_links(&app.session, &[b.id]);
            assert!(partners.len() > 1, "premise: the clip has linked sound");
            for c in partners {
                assert!(changed.contains(&c), "{far} s: the linked clip {c:?} moves with it");
            }
        }
    }

    #[test]
    fn rolling_an_edit_keeps_both_sides_in_place_but_a_stretch_still_squeezes() {
        let (app, seq) = demo();
        let (left, right) = seq.audio_tracks[0].items.windows(2).find(|w| w[0].end() == w[1].start).map(|w| (w[0].clone(), w[1].clone())).unwrap();
        let delta = Tick(TICKS_PER_SECOND / 2);
        let p = update(&app, ClipEdit::Roll { left: fw_clip(left.id), right: fw_clip(right.id), delta });
        assert_same_media(&left, p.item(left.id).unwrap());
        assert_same_media(&right, p.item(right.id).unwrap());
        // the demo's sound is linked to pictures, so the roll stops on the whole frame inside the half second
        let frame = seq.settings.frame_rate.frame_duration();
        assert_eq!(p.item(right.id).unwrap().start, right.start + Tick(delta.0 / frame.0 * frame.0));
        // Rate Stretch keeps the same media in a new length: drawn from the original item
        let p = update(&app, ClipEdit::Trim { clip: fw_clip(left.id), edge: ClipEdge::Out, kind: TrimKind::Stretch, delta, linked: true });
        assert!(p.item(left.id).is_none() && p.span(left.id).is_some());
    }

    /// Shift let go, or pressed, while the pointer stands still brings no new `Update`: the Rate Stretch preview still
    /// follows the key, as the release reads it, instead of showing a block the release no longer stretches.
    #[test]
    fn a_rate_stretch_preview_follows_shift_without_a_pointer_move() {
        let (mut app, seq) = demo();
        let (left, right) = seq.video_tracks.iter().find_map(|t| t.items.windows(2).find(|w| w[0].end() == w[1].start).map(|w| (w[0].id, w[1].id))).unwrap();
        app.session.execute("timeline.select", serde_json::json!({"clips": [left.0, right.0]})).unwrap();
        app.stretch_selection_held = true;
        let delta = Tick(-TICKS_PER_SECOND / 2);
        let p = update(&app, ClipEdit::Trim { clip: fw_clip(left), edge: ClipEdge::Out, kind: TrimKind::Stretch, delta, linked: false });
        assert!(p.span(right).is_some(), "fixture: with Shift the block carries the second clip");
        app.stretch_selection_held = false;
        let p = p.next(&app, &[]);
        assert_eq!(p.span(right), None, "Shift let go: the dragged clip stretches alone");
        assert!(p.span(left).is_some() && p.is_running(), "the drag still runs");
        app.stretch_selection_held = true;
        let p = p.next(&app, &[]);
        assert!(p.span(right).is_some(), "Shift again: the block");
    }

    /// Rate Stretch with Shift that shortens a selection of two touching clips: each keeps its start, so the cut between
    /// them opens; the release drops the transition on it, and the preview stops drawing it before the release.
    #[test]
    fn a_group_rate_stretch_that_opens_the_cut_between_its_clips_drops_the_transition_in_the_preview() {
        let (mut app, seq) = demo();
        let (left, right) = seq.video_tracks.iter().find_map(|t| t.items.windows(2).find(|w| w[0].end() == w[1].start).map(|w| (w[0].id, w[1].id))).unwrap();
        let applied = app.session.execute("sequence.applyVideoTransition", serde_json::json!({"clip": left.0, "edge": "out", "frames": 6})).unwrap();
        let id = TransitionId(applied["transition"].as_u64().unwrap());
        app.session.execute("timeline.select", serde_json::json!({"clips": [left.0, right.0]})).unwrap();
        app.stretch_selection_held = true;
        let delta = Tick(-TICKS_PER_SECOND / 2);
        let p = update(&app, ClipEdit::Trim { clip: fw_clip(left), edge: ClipEdge::Out, kind: TrimKind::Stretch, delta, linked: false });
        let group = stretch_group(&app, left).unwrap();
        let after = filmcraft_engine::commands::rate_stretch_group_preview(&app.session, &group, left, filmcraft_edit::Edge::Out, delta, false).unwrap();
        assert!(!after.all_tracks().any(|t| t.transitions.iter().any(|x| x.id == id)), "fixture: the release drops the transition on the opened cut");
        assert!(p.removes(id) && p.transition(id).is_none(), "the preview no longer draws the transition the release drops");
    }

    /// Rate Stretch with Shift that shortens a block pulls its last clip away from the unselected clip it touched: the
    /// release drops the transition on that cut, and the preview stops drawing it before the release.
    #[test]
    fn a_group_rate_stretch_that_opens_a_cut_drops_its_transition_in_the_preview_as_on_release() {
        let (mut app, seq) = demo();
        let (a, b, c) = seq
            .video_tracks
            .iter()
            .find_map(|t| t.items.windows(3).find(|w| w[0].end() == w[1].start && w[1].end() == w[2].start).map(|w| (w[0].id, w[1].id, w[2].id)))
            .unwrap();
        let applied = app.session.execute("sequence.applyVideoTransition", serde_json::json!({"clip": b.0, "edge": "out", "frames": 6})).unwrap();
        let id = TransitionId(applied["transition"].as_u64().unwrap());
        app.session.execute("timeline.select", serde_json::json!({"clips": [a.0, b.0]})).unwrap();
        app.stretch_selection_held = true;
        let delta = Tick(-TICKS_PER_SECOND / 2);
        let p = update(&app, ClipEdit::Trim { clip: fw_clip(a), edge: ClipEdge::Out, kind: TrimKind::Stretch, delta, linked: false });
        assert!(
            p.span(b).is_some_and(|(start, duration, _)| start + duration < seq.find_item(c).unwrap().1.start),
            "fixture: the block pulls away from the next clip"
        );
        app.session
            .execute("timeline.rateStretch", serde_json::json!({"clip": a.0, "edge": "out", "delta": delta.0, "linked": false, "clips": [a.0, b.0]}))
            .unwrap();
        let kept = app.session.active_sequence().unwrap().all_tracks().any(|t| t.transitions.iter().any(|x| x.id == id));
        assert!(!kept, "fixture: the release drops the transition on the opened cut");
        assert!(p.removes(id) && p.transition(id).is_none(), "the preview no longer draws the transition the release drops");
    }

    #[test]
    fn a_slip_draws_the_clip_and_its_partners_from_the_slipped_media_in_place() {
        let (app, seq) = demo();
        let clip = seq.video_tracks[0].items.iter().find(|i| i.link.is_some()).unwrap().clone();
        let delta = Tick(TICKS_PER_SECOND / 5);
        let info = slip_monitor::preview(&app, clip.id, delta);
        let applied = Tick(info.as_ref().unwrap()["delta"].as_i64().unwrap());
        assert_ne!(applied, Tick::ZERO, "the demo clip has media to slip into");
        let p = update(&app, ClipEdit::Slip { clip: fw_clip(clip.id), delta });
        assert!(p.slip().is_some() && p.tip().is_some());
        assert!(p.span(clip.id).is_none(), "nothing moves or changes length");
        let partners = filmcraft_engine::commands::with_links(&app.session, &[clip.id]);
        let sound: Vec<ClipId> = partners.iter().copied().filter(|c| seq.audio_tracks.iter().any(|t| t.item(*c).is_some())).collect();
        assert!(!sound.is_empty(), "the demo clip has linked sound");
        for c in &sound {
            let was = seq.find_item(*c).unwrap().1;
            let shown = p.item(*c).unwrap();
            assert_eq!((shown.start, shown.duration), (was.start, was.duration));
            assert_eq!(shown.source_in, was.source_in + applied, "the sound's waveform follows the slip");
        }
        // the picture's thumbnails would be a decode per position: they keep the clip's media
        assert!(p.item(clip.id).is_none());
    }

    #[test]
    fn remix_drag_keeps_the_waveform_anchored() {
        // #1424: the previewed item keeps media per pixel, whatever width the span gets
        let (app, seq) = demo();
        let music = music(&seq);
        let delta = Tick(-8 * TICKS_PER_SECOND);
        let p = update(&app, ClipEdit::Trim { clip: fw_clip(music.id), edge: ClipEdge::Out, kind: TrimKind::Remix, delta, linked: false });
        let (_, span, _) = p.span(music.id).unwrap();
        assert!(span < music.duration, "the preview shortens the clip");
        let item = p.item(music.id).unwrap();
        assert_eq!((item.start, item.source_in), (music.start, music.source_in), "the waveform stays anchored at its start");
        assert_eq!(item.duration, span, "the item spans exactly the previewed body, so no media is squeezed");
        assert_same_media(&music, item);
    }

    /// A remix's release changes only the clip's length and leaves its fades where they are, so its preview draws them
    /// there too, not moved along with the dragged edge.
    #[test]
    fn a_remix_preview_leaves_the_clips_fades_where_the_release_leaves_them() {
        // 32 s of generated 120 BPM music on A1, so the release finds the beats it remixes on
        const SR: u32 = 48_000;
        let (m, _) = filmcraft_audio_dsp::remix::test_music(SR, 120.0, 16, 5);
        let mut s = filmcraft_engine::Session::default();
        s.execute("file.newSequence", serde_json::json!({"name": "remix", "audio": 2, "video": 1})).unwrap();
        let inter: Vec<f32> = (0..m[0].len()).flat_map(|i| [m[0][i], m[1][i]]).collect();
        let bytes: Arc<[u8]> = filmcraft_engine::previews::write_wav_f32(&inter, SR).into();
        let item = filmcraft_engine::commands::import_bytes(&mut s, "/music.wav", bytes, None).unwrap();
        let placed = s.execute("timeline.place", serde_json::json!({"item": item.0, "audioTrack": "A1", "seconds": 0.0})).unwrap();
        let clip = ClipId(placed["clips"][0].as_u64().unwrap());
        let mut app = FilmcraftApp::new(s, &egui::Context::default());
        let music = app.session.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let applied = app.session.execute("sequence.applyAudioTransition", serde_json::json!({"clip": music.id.0, "edge": "out", "frames": 12})).unwrap();
        let id = TransitionId(applied["transition"].as_u64().unwrap());
        let fade = |app: &FilmcraftApp| {
            let seq = app.session.active_sequence().unwrap();
            seq.all_tracks().find_map(|t| t.transitions.iter().find(|x| x.id == id).map(|x| (x.range(), x.from, x.to))).unwrap()
        };
        let (was, from, to) = fade(&app);
        assert_eq!((from, to), (Some(music.id), None), "fixture: a fade out of the music");
        let delta = Tick(-8 * TICKS_PER_SECOND);
        let p = update(&app, ClipEdit::Trim { clip: fw_clip(music.id), edge: ClipEdge::Out, kind: TrimKind::Remix, delta, linked: false });
        assert!(p.span(music.id).is_some(), "fixture: the remix drag runs");
        app.session.execute("clip.remix", serde_json::json!({"clip": music.id.0, "duration": (music.duration + delta).0})).unwrap();
        assert_eq!(fade(&app).0, was, "fixture: the release leaves the fade where it was");
        assert_eq!(p.transition(id), None, "the preview leaves the fade where the release leaves it");
    }

    /// A track's line reads its own lane: the volume lane in dB, as a clip's volume line does, and the pan lane its
    /// value on the lane's scale.
    #[test]
    fn a_track_lines_tip_reads_its_own_lanes_value() {
        let (mut app, seq) = demo();
        let track = seq.audio_tracks[0].id;
        let owner = LineOwner::Track(craft::timeline::TrackId(track.0));
        let volume = line_tip(&app, owner, 0.8).expect("a volume tip");
        assert!(volume.contains("dB"), "the volume lane reads in dB: {volume}");
        assert_eq!(Some(volume), line_tip(&app, LineOwner::Clip(fw_clip(seq.audio_tracks[0].items[0].id)), 0.8), "as a clip's volume line");

        app.ui.timeline.track_lanes.insert(track.0, filmcraft_project::mixer::LANE_PAN.to_owned());
        let pan = line_tip(&app, owner, 0.75).expect("a pan tip");
        assert!(!pan.contains("dB"), "the pan lane is no level: {pan}");
        let read: f64 = pan.parse().unwrap_or_else(|_| panic!("the pan tip is the lane's value: {pan}"));
        let tr = app.session.active_sequence().unwrap().track(track).unwrap();
        assert!((read - timeline_automation::denorm(tr, filmcraft_project::mixer::LANE_PAN, 0.75)).abs() < 0.01, "the value at the position: {pan}");
    }

    #[test]
    fn a_committed_or_cancelled_gesture_leaves_no_preview() {
        let (app, seq) = demo();
        let music = music(&seq);
        let edit = ClipEdit::Trim { clip: fw_clip(music.id), edge: ClipEdge::Out, kind: TrimKind::Trim, delta: Tick(-TICKS_PER_SECOND), linked: false };
        let running = update(&app, edit.clone());
        assert!(running.is_running() && running.span(music.id).is_some());
        let id = GestureId::new(1);
        let commit = TimelineEdit::Clip(EditEvent::commit(id, Mixed::from(edit.clone()), edit.clone()));
        let ended = running.next(&app, &[commit]);
        assert!(!ended.is_running() && ended.span(music.id).is_none() && ended.item(music.id).is_none() && ended.tip().is_none());
        let cancel = TimelineEdit::Clip(EditEvent::cancel(id, craft::behavior::CancelReason::Escape, Some(Mixed::from(edit))));
        let ended = running.next(&app, &[cancel]);
        assert!(!ended.is_running() && ended.span(music.id).is_none());
    }
}
